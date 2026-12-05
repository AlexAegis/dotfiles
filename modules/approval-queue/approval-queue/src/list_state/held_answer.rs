use std::time::{Duration, Instant};

use super::{
    ListState,
    answer_keys::{SAME_KEY_WINDOW, is_answer_key},
    contains,
};
use crate::{
    action::Action, answer::Answer, button_press::ButtonPress, buttons::AnswerButton, key::Key,
};

pub const KEY_RELEASE_GRACE: Duration = Duration::from_millis(50);
pub(super) const ANSWER_CANCELLED: &str = "Answer cancelled";
const SAME_KEY_DOWN: &str = "Same key within 0.7 s: release it first";
const ENTRY_LEFT: &str = "No answer: the prompt left the queue";
const SELECTION_MOVED: &str = "No answer: another prompt has the selection";
const ANSWERED_ELSEWHERE: &str = "No answer: the prompt has its answer";

/// An answer that a key took and that fires at the release of the key.
#[derive(Debug)]
pub(super) struct HeldAnswer {
    id: String,
    answer: Answer,
    button: Option<AnswerButton>,
    key: Key,
    last_press: Instant,
    released_at: Option<Instant>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PressOfHeldKeys {
    Repeat,
    Taken,
    GoesOn,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FireRefusal {
    EntryLeft,
    SelectionMoved,
    AnsweredElsewhere,
    Grey(AnswerButton),
}

impl HeldAnswer {
    fn due_at(&self, releases_are_proven: bool) -> Option<Instant> {
        match self.released_at {
            Some(released) => Some(released + KEY_RELEASE_GRACE),
            None if releases_are_proven => None,
            None => Some(self.last_press + SAME_KEY_WINDOW),
        }
    }
}

impl ListState {
    /// The held answer when its due time came. Call it only after a wait for
    /// input that ended without input, so that the keys that wait are taken
    /// first.
    pub fn due_answer(&mut self, now: Instant) -> Option<Action> {
        let due = self.held_answer_due_at()?;
        if now < due {
            return None;
        }
        self.fire_held_answer(now)
    }

    /// The time until the held answer is due.
    #[must_use]
    pub fn until_due_answer(&self, now: Instant) -> Option<Duration> {
        self.held_answer_due_at()
            .map(|due| due.saturating_duration_since(now))
    }

    /// The answer that a press fired before it acted. Carry it out before
    /// the action of the press.
    pub fn take_fired_answer(&mut self) -> Option<Action> {
        self.fired_answer.take()
    }

    pub(super) fn hold(
        &mut self,
        id: String,
        answer: Answer,
        button: Option<AnswerButton>,
        key: Key,
        now: Instant,
    ) {
        if let Some(button) = button
            && self.buttons_drawn
        {
            self.buttons
                .press(ButtonPress::taken(&id, button, now), now);
        }
        self.held_answer = Some(HeldAnswer {
            id,
            answer,
            button,
            key,
            last_press: now,
            released_at: None,
        });
    }

    /// Applies the key-down record and the held answer to a press outside
    /// an open text. A repeat changes nothing, except the notice of a repeat
    /// while no release is proven and no answer is held. A cancel by an
    /// answer key or Esc takes the press. Another press fires a released or
    /// unproven answer first.
    pub(super) fn take_press_of_held_keys(&mut self, key: &Key, now: Instant) -> PressOfHeldKeys {
        let is_down_key = is_answer_key(key);
        let proven = self.releases_are_proven();
        let is_repeat = is_down_key
            && self
                .keys_down
                .holds(key, self.earliest_arrival(now), proven);
        if is_down_key {
            self.keys_down.press(key, now);
        }
        let taken_if_repeat = if is_repeat {
            PressOfHeldKeys::Taken
        } else {
            PressOfHeldKeys::GoesOn
        };
        let Some(held) = &mut self.held_answer else {
            if is_repeat && proven {
                return PressOfHeldKeys::Repeat;
            }
            if is_repeat {
                self.notice = Some(SAME_KEY_DOWN.to_owned());
            }
            return taken_if_repeat;
        };
        if is_repeat && held.key == *key {
            held.last_press = now;
            return PressOfHeldKeys::Repeat;
        }
        if self.is_held_key_down() {
            self.cancel_held_answer(now);
            if is_down_key || *key == Key::Escape {
                return PressOfHeldKeys::Taken;
            }
            return PressOfHeldKeys::GoesOn;
        }
        self.fired_answer = self.fire_held_answer(now);
        taken_if_repeat
    }

    pub(super) fn end_held_answer_at_quit(&mut self, now: Instant) {
        if self.is_held_key_down() {
            self.cancel_held_answer(now);
        } else {
            self.fired_answer = self.fire_held_answer(now);
        }
    }

    pub(super) fn note_repeat_of_held_key(&mut self, key: &Key, now: Instant) {
        self.keys_down.press(key, now);
        self.start_quiet_time(now);
    }

    pub(super) fn note_release_of_held_key(&mut self, key: &Key, now: Instant) {
        let mut was_down = self.keys_down.release(key);
        if let Some(held) = &mut self.held_answer
            && held.released_at.is_none()
            && held.key.is_released_by(key)
        {
            held.released_at = Some(now);
            was_down = true;
        }
        if was_down {
            self.start_quiet_time(now);
        }
    }

    pub(super) fn cancel_held_answer(&mut self, now: Instant) {
        if self.held_answer.take().is_some() {
            self.buttons.cancel_held_press();
            self.update_pressed_look(now);
            self.notice = Some(ANSWER_CANCELLED.to_owned());
        }
    }

    pub(super) fn is_held_key_down(&self) -> bool {
        self.releases_are_proven()
            && self
                .held_answer
                .as_ref()
                .is_some_and(|held| held.released_at.is_none())
    }

    fn held_answer_due_at(&self) -> Option<Instant> {
        self.held_answer
            .as_ref()?
            .due_at(self.releases_are_proven())
    }

    fn fire_held_answer(&mut self, now: Instant) -> Option<Action> {
        let held = self.held_answer.take()?;
        self.start_quiet_time(now);
        let Some(refusal) = self.fire_refusal(&held) else {
            self.buttons.fire_held_press(now);
            self.update_pressed_look(now);
            return Some(self.record(held.id, held.answer));
        };
        self.buttons.cancel_held_press();
        self.notice = Some(match refusal {
            FireRefusal::EntryLeft => ENTRY_LEFT.to_owned(),
            FireRefusal::SelectionMoved => SELECTION_MOVED.to_owned(),
            FireRefusal::AnsweredElsewhere => ANSWERED_ELSEWHERE.to_owned(),
            FireRefusal::Grey(button) => {
                if self.buttons_drawn {
                    self.buttons
                        .press(ButtonPress::refused(&held.id, button, now), now);
                }
                grey_notice(button)
            }
        });
        self.update_pressed_look(now);
        None
    }

    fn fire_refusal(&self, held: &HeldAnswer) -> Option<FireRefusal> {
        if !contains(&self.entries, &held.id) {
            return Some(FireRefusal::EntryLeft);
        }
        if self.selected.as_deref() != Some(held.id.as_str()) {
            return Some(FireRefusal::SelectionMoved);
        }
        if self.answered.contains_key(&held.id) {
            return Some(FireRefusal::AnsweredElsewhere);
        }
        held.button
            .filter(|button| !self.looks_of(&held.id).of_button(*button).takes_press())
            .map(FireRefusal::Grey)
    }
}

pub(super) fn grey_notice(button: AnswerButton) -> String {
    format!("{} is grey and takes no press", button.name())
}
