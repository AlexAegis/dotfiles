use std::time::{Duration, Instant};

use super::{ListState, NOT_QUIET, contains};
use crate::{
    action::Action,
    answer::Answer,
    button_press::ButtonPress,
    buttons::AnswerButton,
    key::Key,
    message_draft::MessageDraft,
    question_draft::{QuestionDraft, Step},
};

const SCROLL_STEP: u16 = 10;
const SHORT_MUTE: Duration = Duration::from_mins(10);
const LONG_MUTE: Duration = Duration::from_hours(1);
const QUESTION_KEYS: &str =
    "A question takes an answer: a number marks an option, t opens a text, Enter goes on.";
const NO_SUCH_OPTION: &str = "The question has no option with this number";

impl ListState {
    pub fn press(&mut self, key: Key, now: Instant) -> Option<Action> {
        let action = self.route_press(key, now);
        self.note_popped_key_release_flags();
        action
    }

    fn route_press(&mut self, key: Key, now: Instant) -> Option<Action> {
        if key == Key::Interrupt {
            return Some(Action::Quit);
        }
        self.notice = None;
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
        if let QuestionKey::Taken(action) = self.press_for_question(&key, is_again) {
            return action;
        }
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
                return self.press_button(AnswerButton::Approve, key, is_again, now);
            }
            Key::Character('d') => {
                return self.press_button(AnswerButton::Decline, key, is_again, now);
            }
            Key::Enter => match self.buttons.focused() {
                Some(button) if self.buttons_drawn => {
                    return self.press_button(button, key, is_again, now);
                }
                _ => self.name_unused_key("Enter"),
            },
            Key::Left if self.buttons_drawn => self.buttons.focus_button(AnswerButton::Approve),
            Key::Right if self.buttons_drawn => self.buttons.focus_button(AnswerButton::Decline),
            Key::Tab if self.buttons_drawn => self.buttons.focus_next_area(),
            Key::BackTab if self.buttons_drawn => self.buttons.focus_previous_area(),
            Key::Character('m') => {
                self.draft = self.unanswered().map(|id| MessageDraft {
                    text: self.messages.get(&id).cloned().unwrap_or_default(),
                    id,
                });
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

    fn press_button(
        &mut self,
        button: AnswerButton,
        key: Key,
        is_again: bool,
        now: Instant,
    ) -> Option<Action> {
        let id = self.target(is_again)?;
        if !self.looks_of(&id).of_button(button).takes_press() {
            self.notice = Some(format!("{} is grey and takes no press", button.name()));
            if self.buttons_drawn {
                self.buttons
                    .press(ButtonPress::refused(&id, button, key, now), now);
            }
            return None;
        }
        let message = self.messages.get(&id).cloned();
        let answer = match button {
            AnswerButton::Approve => Answer::Allow {
                answers: None,
                message,
            },
            AnswerButton::Decline => Answer::Deny { message },
        };
        if self.buttons_drawn {
            let press = ButtonPress::taken(&id, button, key, now, self.press_end());
            self.buttons.press(press, now);
        }
        Some(self.record(id, answer))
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

    fn press_for_question(&mut self, key: &Key, is_again: bool) -> QuestionKey {
        let Some(mut draft) = self.question_draft() else {
            return QuestionKey::NotOne;
        };
        let position = draft.position();
        match key {
            Key::Character('a') => {
                self.notice = Some(QUESTION_KEYS.to_owned());
                return QuestionKey::Taken(None);
            }
            Key::Character(character @ '1'..='9') => {
                if self.unanswered().is_none() {
                    return QuestionKey::Taken(None);
                }
                let number = character.to_digit(10).unwrap_or(0) as usize;
                if !draft.pick(number) {
                    self.notice = Some(NO_SUCH_OPTION.to_owned());
                    return QuestionKey::Taken(None);
                }
            }
            Key::Character('t') => {
                if self.unanswered().is_none() {
                    return QuestionKey::Taken(None);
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
                    return QuestionKey::Taken(None);
                };
                match draft.go_on() {
                    Step::Refused(reason) => {
                        self.notice = Some(reason.to_owned());
                        return QuestionKey::Taken(None);
                    }
                    Step::Next => {}
                    Step::Finished(answers) => {
                        let answer = Answer::Allow {
                            answers: Some(answers),
                            message: self.messages.get(&id).cloned(),
                        };
                        return QuestionKey::Taken(Some(self.record(id, answer)));
                    }
                }
            }
            _ => return QuestionKey::NotOne,
        }
        self.keep(draft, position);
        QuestionKey::Taken(None)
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
            Key::Escape | Key::Enter if entry_left => {
                self.start_quiet_time(now);
                return None;
            }
            Key::Escape => {
                draft.close_text();
                self.start_quiet_time(now);
            }
            Key::Enter => {
                draft.keep_text();
                self.start_quiet_time(now);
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
            (index + 1).min(self.entries.len() - 1)
        } else {
            index.saturating_sub(1)
        };
        if neighbor != index {
            self.selected = Some(self.entries[neighbor].id.clone());
            self.buttons.focus_button(AnswerButton::Approve);
        }
        self.scroll = 0;
    }
}

enum QuestionKey {
    NotOne,
    Taken(Option<Action>),
}
