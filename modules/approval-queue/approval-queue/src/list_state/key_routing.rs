use std::time::{Duration, Instant};

use super::{
    KeyReleases, ListState, NOT_QUIET,
    answer_keys::is_answer_key,
    contains,
    held_answer::{PressOfHeldKeys, grey_notice},
};
use crate::{
    action::Action,
    action::Response,
    button_press::ButtonPress,
    buttons::{AnswerButton, PaneButton},
    key::Key,
    message_draft::MessageDraft,
    question_draft::{QuestionDraft, Step},
    queue_item::ItemId,
};

const SCROLL_STEP: u16 = 10;
const SHORT_MUTE: Duration = Duration::from_mins(10);
const LONG_MUTE: Duration = Duration::from_hours(1);
const QUESTION_KEYS: &str =
    "A question takes an answer: a number marks an option, t opens a text, Enter goes on.";
const NO_SUCH_OPTION: &str = "The question has no option with this number";
const NOTIFICATION_NO_APPROVE: &str = "A notification cannot be approved. Press d to dismiss.";
const NOTIFICATION_NO_MESSAGE: &str = "A notification takes no message";
const NOTIFICATION_DISMISSED: &str = "The notification is already dismissed";
const DISMISS_SAME_KEY_AGAIN: &str = "No dismissal: the same key came again within 0.7 seconds";

impl ListState {
    pub fn repeat(&mut self, key: Key, now: Instant) -> Option<Action> {
        self.note_proof_of_key_releases(now);
        if self.takes_text() || !is_answer_key(&key) {
            return self.press(key, now);
        }
        self.note_repeat_of_held_key(&key, now);
        None
    }

    pub fn release(&mut self, key: &Key, now: Instant) {
        self.note_proof_of_key_releases(now);
        self.note_release_of_held_key(key, now);
    }

    pub fn lose_focus(&mut self, now: Instant) {
        self.keys_down.clear();
        if self.key_releases != KeyReleases::NotReported {
            self.cancel_held_answer(now);
        }
    }

    pub fn press(&mut self, key: Key, now: Instant) -> Option<Action> {
        let held_cancel_notice = self
            .is_held_key_down()
            .then(|| self.held_cancel_notice())
            .flatten();
        let action = self.route_press(key, now);
        self.note_popped_key_release_flags();
        if let Some(notice) = held_cancel_notice
            && self.held_answer.is_none()
        {
            self.notice = Some(notice.to_owned());
        }
        action
    }

    fn route_press(&mut self, key: Key, now: Instant) -> Option<Action> {
        if key == Key::Interrupt {
            self.end_held_answer_at_quit(now);
            return Some(Action::Quit);
        }
        let notice_before_press = self.notice.take();
        let is_again = self.is_same_answer_key_again(&key, now);
        if self.draft.is_some() {
            if self.refuses_after_new_focus(now) {
                return None;
            }
            return self.press_in_message(&key, now);
        }
        if self.question_text().is_some() {
            if self.refuses_after_new_focus(now) {
                return None;
            }
            return self.press_in_question_text(&key, now);
        }
        let is_quiet = self.is_quiet(now);
        self.start_quiet_time(now);
        match self.take_press_of_held_keys(&key, now) {
            PressOfHeldKeys::Repeat => {
                self.notice = notice_before_press;
                return None;
            }
            PressOfHeldKeys::Taken => return None,
            PressOfHeldKeys::GoesOn => {}
        }
        if self.refuses_press_before_queue_change(&key, now) {
            return None;
        }
        if self.press_for_question(&key, is_again, now) == QuestionKey::Taken {
            return None;
        }
        self.route_list_key(key, is_again, is_quiet, now)
    }

    fn route_list_key(
        &mut self,
        key: Key,
        is_again: bool,
        is_quiet: bool,
        now: Instant,
    ) -> Option<Action> {
        match key {
            Key::Up | Key::Character('k') => self.select_neighbor(false),
            Key::Down | Key::Character('j') => self.select_neighbor(true),
            Key::PageUp => self.scroll = self.scroll.saturating_sub(SCROLL_STEP),
            Key::PageDown => {
                self.scroll = self
                    .scroll
                    .saturating_add(SCROLL_STEP)
                    .min(self.scroll_limit);
            }
            Key::Character('a') => {
                if self.selected_notification().is_some() {
                    self.notice = Some(NOTIFICATION_NO_APPROVE.to_owned());
                } else {
                    self.press_button(AnswerButton::Approve, key, is_again, now);
                }
            }
            Key::Character('d') => {
                if self.selected_notification().is_some() {
                    self.press_dismiss(key, is_again, now);
                } else {
                    self.press_button(AnswerButton::Decline, key, is_again, now);
                }
            }
            Key::Enter => match self.buttons.focused_pane() {
                Some(PaneButton::Approve) if self.buttons_drawn => {
                    self.press_button(AnswerButton::Approve, key, is_again, now);
                }
                Some(PaneButton::Decline) if self.buttons_drawn => {
                    self.press_button(AnswerButton::Decline, key, is_again, now);
                }
                Some(PaneButton::Dismiss) if self.buttons_drawn => {
                    self.press_dismiss(key, is_again, now);
                }
                _ => self.name_unused_key("Enter"),
            },
            Key::Left if self.buttons_drawn && self.selected().is_some() => {
                self.buttons.focus_button(AnswerButton::Approve);
            }
            Key::Right if self.buttons_drawn && self.selected().is_some() => {
                self.buttons.focus_button(AnswerButton::Decline);
            }
            Key::Tab if self.buttons_drawn => self.buttons.focus_next_area(),
            Key::BackTab if self.buttons_drawn => self.buttons.focus_previous_area(),
            Key::Character('m') => {
                if self.selected_notification().is_some() {
                    self.notice = Some(NOTIFICATION_NO_MESSAGE.to_owned());
                } else {
                    self.draft = self.unanswered().map(|id| MessageDraft {
                        text: self.messages.get(&id).cloned().unwrap_or_default(),
                        id,
                    });
                }
            }
            Key::Character('q') => {
                if is_quiet {
                    return Some(Action::Quit);
                }
                self.notice = Some(NOT_QUIET.to_owned());
            }
            Key::Character(character @ ('s' | 'S' | 'u')) => {
                if is_quiet {
                    return Some(match character {
                        's' => Action::MutePings(SHORT_MUTE),
                        'S' => Action::MutePings(LONG_MUTE),
                        _ => Action::UnmutePings,
                    });
                }
                self.notice = Some(NOT_QUIET.to_owned());
            }
            Key::Character(' ') => self.name_unused_key("space"),
            Key::Character(character) => self.name_unused_key(&character.to_string()),
            key @ (Key::Left | Key::Right | Key::Tab | Key::BackTab) => {
                self.name_unused_key(&format!("{key:?}"));
            }
            Key::Escape => self.name_unused_key("Esc"),
            Key::Backspace => self.name_unused_key("Backspace"),
            Key::Other(name) => self.name_unused_key(&name),
            Key::Interrupt => {}
        }
        None
    }

    fn press_button(&mut self, button: AnswerButton, key: Key, is_again: bool, now: Instant) {
        let Some(id) = self.target(is_again) else {
            return;
        };
        if !self.looks_of(&id).of_button(button).takes_press() {
            self.notice = Some(grey_notice(button));
            if self.buttons_drawn {
                self.buttons.press(
                    ButtonPress::refused(ItemId::Prompt(id.clone()), button.into(), now),
                    now,
                );
            }
            return;
        }
        let message = self.messages.get(&id).cloned();
        let answer = match button {
            AnswerButton::Approve => Response::Allow {
                answers: None,
                message,
            },
            AnswerButton::Decline => Response::Deny { message },
        };
        self.hold(id, answer, Some(button), key, now);
    }

    fn press_dismiss(&mut self, key: Key, is_again: bool, now: Instant) {
        let Some(listed) = self.selected_notification() else {
            return;
        };
        let key_id = listed.key.clone();
        let incident_sent_at = listed.notification.incident_sent_at;
        if self.dismissed_pending.contains_key(&key_id) {
            self.notice = Some(NOTIFICATION_DISMISSED.to_owned());
            return;
        }
        if is_again {
            self.notice = Some(DISMISS_SAME_KEY_AGAIN.to_owned());
            return;
        }
        self.hold_dismiss(key_id, incident_sent_at, key, now);
    }

    fn name_unused_key(&mut self, name: &str) {
        self.notice = Some(format!("Key {name} has no function"));
    }

    fn press_in_message(&mut self, key: &Key, now: Instant) -> Option<Action> {
        match key {
            Key::Character(character) => self.draft.as_mut()?.push(*character),
            Key::Backspace => {
                self.draft.as_mut()?.text.pop();
            }
            Key::Escape | Key::Enter => {
                let draft = self.draft.take()?;
                self.start_quiet_time(now);
                if *key == Key::Enter {
                    self.keys_down.press(key, now);
                }
                let text = draft.text.trim();
                if text.is_empty() || !contains(&self.entries, &draft.id) {
                    self.messages.remove(&draft.id);
                } else {
                    self.messages.insert(draft.id, text.to_owned());
                }
            }
            _ => {}
        }
        None
    }

    fn press_for_question(&mut self, key: &Key, is_again: bool, now: Instant) -> QuestionKey {
        let Some(mut draft) = self.question_draft() else {
            return QuestionKey::NotOne;
        };
        let position = draft.position();
        match key {
            Key::Character('a') => {
                self.notice = Some(QUESTION_KEYS.to_owned());
                return QuestionKey::Taken;
            }
            Key::Character(character @ '1'..='9') => {
                if self.unanswered().is_none() {
                    return QuestionKey::Taken;
                }
                let number = character.to_digit(10).unwrap_or(0) as usize;
                if !draft.pick(number) {
                    self.notice = Some(NO_SUCH_OPTION.to_owned());
                    return QuestionKey::Taken;
                }
            }
            Key::Character('t') => {
                if self.unanswered().is_none() {
                    return QuestionKey::Taken;
                }
                draft.open_text();
            }
            Key::Escape => {
                if !draft.go_back() {
                    return QuestionKey::NotOne;
                }
            }
            Key::Enter => {
                let target = if draft.is_at_last() {
                    self.target(is_again)
                } else {
                    self.unanswered()
                };
                let Some(id) = target else {
                    return QuestionKey::Taken;
                };
                match draft.go_on() {
                    Step::Refused(reason) => {
                        self.notice = Some(reason.to_owned());
                        return QuestionKey::Taken;
                    }
                    Step::Next => {}
                    Step::Finished(answers) => {
                        let answer = Response::Allow {
                            answers: Some(answers),
                            message: self.messages.get(&id).cloned(),
                        };
                        self.hold(id, answer, None, Key::Enter, now);
                        return QuestionKey::Taken;
                    }
                }
            }
            _ => return QuestionKey::NotOne,
        }
        self.keep(draft, position);
        QuestionKey::Taken
    }

    fn press_in_question_text(&mut self, key: &Key, now: Instant) -> Option<Action> {
        let id = self
            .questions
            .values()
            .find(|draft| draft.text().is_some())?
            .id()
            .to_owned();
        let mut draft = self.questions.remove(&id)?;
        let position = draft.position();
        let entry_left = !contains(&self.entries, &id);
        match key {
            Key::Character(character) => draft.push(*character),
            Key::Backspace => draft.pop(),
            Key::Escape if entry_left => {
                self.start_quiet_time(now);
                return None;
            }
            Key::Enter if entry_left => {
                self.start_quiet_time(now);
                self.keys_down.press(key, now);
                return None;
            }
            Key::Escape => {
                draft.close_text();
                self.start_quiet_time(now);
            }
            Key::Enter => {
                draft.keep_text();
                self.start_quiet_time(now);
                self.keys_down.press(key, now);
            }
            _ => {}
        }
        self.keep(draft, position);
        None
    }

    fn keep(&mut self, draft: QuestionDraft, position: (usize, usize)) {
        if draft.position() != position {
            self.scroll = 0;
        }
        self.questions.insert(draft.id().to_owned(), draft);
    }

    fn select_neighbor(&mut self, later: bool) {
        let Some(index) = self.selected_index() else {
            return;
        };
        let neighbor = if later {
            (index + 1).min(self.order.len() - 1)
        } else {
            index.saturating_sub(1)
        };
        if neighbor != index {
            self.selected = Some(self.order[neighbor].clone());
            self.focus_selected_item_without_quiet();
        }
        self.scroll = 0;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum QuestionKey {
    NotOne,
    Taken,
}
