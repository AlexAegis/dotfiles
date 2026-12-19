use std::time::{Duration, Instant};

use super::{ListState, SAME_KEY_WINDOW, answer_keys::is_answer_key};
use crate::{
    action::Action,
    action::Response,
    button_press::ButtonPress,
    buttons::{AnswerButton, PaneButton},
    key::Key,
    queue_item::ItemId,
};

pub const KEY_RELEASE_GRACE: Duration = Duration::from_millis(50);
const ANSWER_CANCELLED: &str = "Answer cancelled";
const DISMISSAL_CANCELLED: &str = "Dismissal cancelled";
const SAME_KEY_DOWN: &str = "Same key within 0.7 s: release it first";
const ENTRY_LEFT: &str = "No answer: the prompt left the queue";
const SELECTION_MOVED: &str = "No answer: another prompt has the selection";
const ANSWERED_ELSEWHERE: &str = "No answer: the prompt has its answer";
const NOTIFICATION_LEFT: &str = "No dismissal: the notification left the queue";
const NOTIFICATION_SELECTION_MOVED: &str = "No dismissal: another item has the selection";
const NOTIFICATION_CHANGED: &str = "No dismissal: a newer notification replaced it";
const NOTIFICATION_DISMISSED_ELSEWHERE: &str =
    "No dismissal: the notification is already dismissed";

#[derive(Debug)]
enum PendingAction {
    Answer {
        target: command_center_api::Target,
        answer: Response,
        button: Option<AnswerButton>,
    },
    DismissNotification {
        key: String,
        incident_sent_at: u64,
    },
}

/// An answer or dismissal that a key took and that fires at the release of the key.
#[derive(Debug)]
pub(super) struct HeldAnswer {
    pending: PendingAction,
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
    Changed,
    Grey(AnswerButton),
    NotificationLeft,
    NotificationSelectionMoved,
    NotificationChanged,
    NotificationAlreadyDismissed,
}

impl HeldAnswer {
    fn due_at(&self, releases_are_proven: bool) -> Option<Instant> {
        match self.released_at {
            Some(released) => Some(released + KEY_RELEASE_GRACE),
            None if releases_are_proven => None,
            None => Some(self.last_press + SAME_KEY_WINDOW),
        }
    }

    fn cancel_notice(&self) -> &'static str {
        match self.pending {
            PendingAction::Answer { .. } => ANSWER_CANCELLED,
            PendingAction::DismissNotification { .. } => DISMISSAL_CANCELLED,
        }
    }
}

impl ListState {
    /// The held action when its due time came. Call it only after a wait for
    /// input that ended without input, so that the keys that wait are taken
    /// first.
    pub fn due_answer(&mut self, now: Instant) -> Option<Action> {
        let due = self.held_answer_due_at()?;
        if now < due {
            return None;
        }
        self.fire_held_answer(now)
    }

    /// The time until the held action is due.
    #[must_use]
    pub fn until_due_answer(&self, now: Instant) -> Option<Duration> {
        self.held_answer_due_at()
            .map(|due| due.saturating_duration_since(now))
    }

    /// The action that a press fired before it acted. Carry it out before
    /// the action of the press.
    pub fn take_fired_answer(&mut self) -> Option<Action> {
        self.fired_answer.take()
    }

    pub(super) fn hold(
        &mut self,
        id: String,
        answer: Response,
        button: Option<AnswerButton>,
        key: Key,
        now: Instant,
    ) {
        let Some(target) = self.selected().map(|prompt| prompt.target.clone()) else {
            return;
        };
        if button != Some(AnswerButton::Decline)
            && self
                .approve_active_since
                .is_some_and(|active| self.earliest_arrival(now) < active)
        {
            self.report("Approve became available: press again");
            return;
        }
        if self.stale
            || target.id() != id
            || (button.is_none()
                && !self
                    .looks_of(&id)
                    .of_button(AnswerButton::Approve)
                    .takes_press())
        {
            self.report("Action unavailable");
            return;
        }
        if let Some(button) = button
            && self.buttons_drawn
        {
            self.buttons.press(
                ButtonPress::taken(ItemId::Prompt(id), button.into(), now),
                now,
            );
        }
        self.held_answer = Some(HeldAnswer {
            pending: PendingAction::Answer {
                target,
                answer,
                button,
            },
            key,
            last_press: now,
            released_at: None,
        });
    }

    pub(super) fn hold_dismiss(
        &mut self,
        key_id: String,
        incident_sent_at: u64,
        key: Key,
        now: Instant,
    ) {
        if self.stale {
            self.report("Queue unavailable");
            return;
        }
        if self.buttons_drawn {
            self.buttons.press(
                ButtonPress::taken(
                    ItemId::Notification(key_id.clone()),
                    PaneButton::Dismiss,
                    now,
                ),
                now,
            );
        }
        self.held_answer = Some(HeldAnswer {
            pending: PendingAction::DismissNotification {
                key: key_id,
                incident_sent_at,
            },
            key,
            last_press: now,
            released_at: None,
        });
    }

    /// Applies the key-down record and the held action to a press outside
    /// an open text. A repeat changes nothing, except the notice of a repeat
    /// while no release is proven and no action is held. A cancel by an
    /// answer key or Esc takes the press. Another press fires a released or
    /// unproven action first.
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

    pub(crate) fn cancel_held_answer(&mut self, now: Instant) {
        if let Some(held) = self.held_answer.take() {
            self.buttons.cancel_held_press();
            self.update_pressed_look(now);
            self.notice = Some(held.cancel_notice().to_owned());
        }
    }

    pub(super) fn held_cancel_notice(&self) -> Option<&'static str> {
        self.held_answer.as_ref().map(HeldAnswer::cancel_notice)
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
            return Some(match held.pending {
                PendingAction::Answer { target, answer, .. } => self.record(target, answer),
                PendingAction::DismissNotification {
                    key,
                    incident_sent_at,
                } => {
                    self.dismissed_pending.insert(key.clone(), incident_sent_at);
                    Action::DismissNotification {
                        key,
                        incident_sent_at,
                    }
                }
            });
        };
        self.buttons.cancel_held_press();
        self.notice = Some(match refusal {
            FireRefusal::EntryLeft => ENTRY_LEFT.to_owned(),
            FireRefusal::SelectionMoved => SELECTION_MOVED.to_owned(),
            FireRefusal::AnsweredElsewhere => ANSWERED_ELSEWHERE.to_owned(),
            FireRefusal::Changed => "No answer: the prompt changed".to_owned(),
            FireRefusal::Grey(button) => {
                if self.buttons_drawn
                    && let PendingAction::Answer { target, .. } = &held.pending
                {
                    self.buttons.press(
                        ButtonPress::refused(
                            ItemId::Prompt(target.id().into()),
                            button.into(),
                            now,
                        ),
                        now,
                    );
                }
                grey_notice(button)
            }
            FireRefusal::NotificationLeft => NOTIFICATION_LEFT.to_owned(),
            FireRefusal::NotificationSelectionMoved => NOTIFICATION_SELECTION_MOVED.to_owned(),
            FireRefusal::NotificationChanged => NOTIFICATION_CHANGED.to_owned(),
            FireRefusal::NotificationAlreadyDismissed => {
                NOTIFICATION_DISMISSED_ELSEWHERE.to_owned()
            }
        });
        self.update_pressed_look(now);
        None
    }

    fn fire_refusal(&self, held: &HeldAnswer) -> Option<FireRefusal> {
        if self.stale {
            return Some(FireRefusal::Changed);
        }
        match &held.pending {
            PendingAction::Answer { target, button, .. } => {
                let id = target.id();
                let Some(prompt) = self.entries.iter().find(|p| p.target.id() == id) else {
                    return Some(FireRefusal::EntryLeft);
                };
                if self.selected.as_ref() != Some(&ItemId::Prompt(id.to_owned())) {
                    return Some(FireRefusal::SelectionMoved);
                }
                if self.answered.contains_key(id) {
                    return Some(FireRefusal::AnsweredElsewhere);
                }
                button
                    .filter(|button| !self.looks_of(id).of_button(*button).takes_press())
                    .map(FireRefusal::Grey)
                    .or_else(|| (&prompt.target != target).then_some(FireRefusal::Changed))
            }
            PendingAction::DismissNotification {
                key,
                incident_sent_at,
            } => {
                let Some(listed) = self.notification_of(key) else {
                    return Some(FireRefusal::NotificationLeft);
                };
                if self.selected.as_ref() != Some(&ItemId::Notification(key.clone())) {
                    return Some(FireRefusal::NotificationSelectionMoved);
                }
                if listed.notification.incident_sent_at != *incident_sent_at {
                    return Some(FireRefusal::NotificationChanged);
                }
                if self.dismissed_pending.contains_key(key) {
                    return Some(FireRefusal::NotificationAlreadyDismissed);
                }
                None
            }
        }
    }
}

pub(super) fn grey_notice(button: AnswerButton) -> String {
    format!("{} is grey and takes no press", button.name())
}
