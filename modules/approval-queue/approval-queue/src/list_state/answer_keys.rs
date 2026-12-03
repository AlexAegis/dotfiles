use std::time::{Duration, Instant};

use super::ListState;
use crate::{action::Action, button_press::PressEnd, key::Key};

pub const SAME_KEY_WINDOW: Duration = Duration::from_millis(700);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum KeyReleases {
    #[default]
    NotReported,
    Expected,
    Arrived,
}

impl ListState {
    pub fn expect_key_releases(&mut self) {
        if self.key_releases == KeyReleases::NotReported {
            self.key_releases = KeyReleases::Expected;
        }
    }

    #[must_use]
    pub fn wants_key_release_flags(&self) -> bool {
        self.key_releases != KeyReleases::NotReported && !self.takes_text()
    }

    pub fn repeat(&mut self, key: Key, now: Instant) -> Option<Action> {
        if self.takes_text() || !is_answer_key(&key) {
            return self.press(key, now);
        }
        None
    }

    pub fn release(&mut self, key: &Key, now: Instant) {
        if self.wants_key_release_flags() {
            self.key_releases = KeyReleases::Arrived;
        }
        self.buttons.release(Some(key), now);
    }

    pub fn lose_focus(&mut self, now: Instant) {
        self.buttons.release(None, now);
    }

    pub(super) fn takes_text(&self) -> bool {
        self.draft.is_some() || self.question_text().is_some()
    }

    pub(super) fn note_popped_key_release_flags(&mut self) {
        if self.takes_text() && self.key_releases == KeyReleases::Arrived {
            self.key_releases = KeyReleases::Expected;
        }
    }

    pub fn note_keys_queued_since(&mut self, since: Instant) {
        self.keys_queued_since = Some(since);
    }

    pub(super) fn is_same_answer_key_again(&mut self, key: &Key, now: Instant) -> bool {
        if self.key_releases == KeyReleases::Arrived || !is_answer_key(key) {
            return false;
        }
        let earliest = self.keys_queued_since.map_or(now, |since| since.min(now));
        let is_again = self.last_answer_key.as_ref().is_some_and(|(last, at)| {
            last == key && earliest.saturating_duration_since(*at) < SAME_KEY_WINDOW
        });
        self.last_answer_key = Some((key.clone(), now));
        is_again
    }

    pub(super) fn press_end(&self) -> PressEnd {
        if self.key_releases == KeyReleases::Arrived {
            PressEnd::AtKeyRelease
        } else {
            PressEnd::AfterPressedLook
        }
    }
}

fn is_answer_key(key: &Key) -> bool {
    matches!(key, Key::Character('a' | 'd') | Key::Enter)
}
