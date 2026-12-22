use super::{Control, Effect, QUEUE_CHANGED, VIEW_CHANGED};
use crate::{Board, Item};
use std::time::Duration;

pub(crate) const SHORT_MUTE: Duration = Duration::from_mins(10);
pub(crate) const LONG_MUTE: Duration = Duration::from_hours(1);
pub(crate) const NOT_QUIET: &str = "Wait one second without typing";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum AnswerKey {
    Approve,
    Decline,
    Enter,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum KeyId {
    Physical(u32),
    Logical(AnswerKey),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Input {
    Answer(AnswerKey),
    Option(usize),
    Type,
    Message,
    Neighbor(bool),
    Focus(bool),
    Tab(bool),
    Page(bool),
    Escape,
    Mute(Duration),
    Unmute,
    Quit,
    Interrupt,
    Other,
}

impl Board {
    pub(crate) fn key_up(&mut self, id: KeyId, answer: Option<AnswerKey>, commits: u64) -> Effect {
        if self.gestures.closing() {
            return Effect::None;
        }
        let Some(index) = self
            .gestures
            .keys_down
            .iter()
            .position(|(down, _)| *down == id)
        else {
            return Effect::Pass;
        };
        let (_, original) = self.gestures.keys_down.swap_remove(index);
        self.gestures.activity(self.clock);
        if let Some((_, press)) = self.gestures.held.take_if(|(held, _)| *held == id)
            && answer == Some(original)
        {
            return self.fire(press, commits);
        }
        Effect::None
    }

    pub(crate) fn text_blocked(&self) -> bool {
        self.clock < self.gestures.text_at
    }

    pub(crate) fn text_input(&mut self) -> bool {
        self.gestures.commands.acknowledge();
        self.gestures.activity(self.clock);
        self.gestures.held = None;
        if self.draft.is_some() && self.text_blocked() {
            self.gestures.text_at = self.gestures.quiet_at;
            return false;
        }
        self.gestures.status = None;
        true
    }

    pub(crate) fn key_down(
        &mut self,
        input: Input,
        physical: Option<u32>,
        repeat: bool,
        text: &str,
        commits: u64,
    ) -> Effect {
        if self.gestures.closing() {
            return Effect::None;
        }
        let quiet = self.clock >= self.gestures.quiet_at;
        self.gestures.commands.acknowledge();
        self.gestures.activity(self.clock);
        if input == Input::Interrupt {
            self.gestures.close();
            return Effect::Quit;
        }
        let id = |key| physical.map_or(KeyId::Logical(key), KeyId::Physical);
        if self.draft.is_some() {
            if !self.text_input() {
                return Effect::None;
            }
            match input {
                Input::Answer(AnswerKey::Enter) if !repeat => {
                    self.track(id(AnswerKey::Enter), AnswerKey::Enter);
                    self.close_draft(text, true, commits);
                }
                Input::Escape => self.close_draft(text, false, commits),
                Input::Answer(AnswerKey::Enter) | Input::Tab(_) => {}
                _ => return Effect::Pass,
            }
            return Effect::None;
        }
        if let Input::Answer(key) = input
            && (self.track(id(key), key) || repeat)
        {
            self.gestures.held.take_if(|(held, _)| *held != id(key));
            return Effect::None;
        }
        self.gestures.status = None;
        if self.gestures.held.take().is_some() && matches!(input, Input::Answer(_) | Input::Escape)
        {
            return Effect::None;
        }
        match input {
            Input::Answer(key) => self.arm_key(id(key), key),
            Input::Message => {
                if self.enabled(Control::Message) {
                    return self
                        .open_draft(crate::board::DraftKind::Message, commits)
                        .map_or(Effect::None, Effect::Edit);
                }
            }
            Input::Option(_) | Input::Type => {
                let control = match input {
                    Input::Option(index) => Control::Option(index),
                    _ => Control::Type,
                };
                return self.activate(control, true, true, commits);
            }
            Input::Escape => self.move_question(false, commits),
            Input::Neighbor(later) => self.neighbor(later, commits),
            Input::Focus(right) => self.focus_action(right, commits),
            Input::Tab(back) => self.tab(back, commits),
            Input::Page(down) => return Effect::Scroll(if down { 200.0 } else { -200.0 }),
            Input::Quit | Input::Mute(_) | Input::Unmute if !quiet => {
                self.gestures.status = Some(NOT_QUIET.into());
            }
            Input::Quit => {
                self.gestures.close();
                return Effect::Quit;
            }
            Input::Mute(duration) => {
                return self.submit(command_center_api::Command::Mute(duration));
            }
            Input::Unmute => return self.submit(command_center_api::Command::Unmute),
            Input::Other => return Effect::Pass,
            Input::Interrupt => {}
        }
        Effect::None
    }

    fn track(&mut self, id: KeyId, key: AnswerKey) -> bool {
        if let Some((_, original)) = self.gestures.keys_down.iter().find(|(down, _)| *down == id) {
            if *original != key {
                self.gestures.held = None;
            }
            return true;
        }
        self.gestures.keys_down.push((id, key));
        false
    }

    fn arm_key(&mut self, id: KeyId, key: AnswerKey) {
        if self.view_changed {
            self.gestures.status = Some(VIEW_CHANGED.into());
            return;
        }
        let Some(page) = self.drawn() else {
            self.gestures.status = Some(QUEUE_CHANGED.into());
            return;
        };
        let control = match key {
            AnswerKey::Approve if page.question().is_some() => {
                self.gestures.status = Some(super::MISSING_ANSWER.into());
                return;
            }
            AnswerKey::Approve => Control::Approve,
            AnswerKey::Decline if matches!(page.selected(), Some(Item::Notification(_))) => {
                Control::Dismiss
            }
            AnswerKey::Decline => Control::Decline,
            AnswerKey::Enter => {
                let Some(focus) = page.focus else { return };
                focus
            }
        };
        self.gestures.held = self.arm(control).map(|p| (id, p));
    }

    fn neighbor(&mut self, later: bool, commits: u64) {
        let Some(page) = self.newest() else { return };
        let items = page.items();
        let Some(index) = items
            .iter()
            .position(|i| Some(&i.key()) == page.selection.as_ref())
        else {
            return;
        };
        let index = if later {
            index + 1
        } else {
            index.saturating_sub(1)
        };
        if let Some(item) = items.get(index) {
            self.select(item.key(), commits);
        }
    }

    fn focus_action(&mut self, right: bool, commits: u64) {
        if let Some(page) = &mut self.newest
            && page.prompt().is_some()
        {
            let focus = if right {
                Some(Control::Decline)
            } else {
                page.primary()
            };
            if focus != page.focus {
                page.focus = focus;
                self.changed(commits);
            }
        }
    }

    fn tab(&mut self, back: bool, commits: u64) {
        let Some(page) = &mut self.newest else { return };
        let Some(primary) = page.primary() else {
            return;
        };
        let decline = page.prompt().map(|_| Control::Decline);
        page.focus = match (page.focus, back) {
            (None, false) | (Some(Control::Decline), true) => Some(primary),
            (None, true) => decline.or(Some(primary)),
            (Some(action), false) if action == primary => decline,
            _ => None,
        };
        self.changed(commits);
    }
}
