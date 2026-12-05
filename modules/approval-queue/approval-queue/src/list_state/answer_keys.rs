use std::time::{Duration, Instant};

use super::ListState;
use crate::{action::Action, key::Key};

pub const SAME_KEY_WINDOW: Duration = Duration::from_millis(700);
const QUEUE_CHANGED: &str = "Queue changed: press again";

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

    pub(super) fn takes_text(&self) -> bool {
        self.draft.is_some() || self.question_text().is_some()
    }

    pub(super) fn releases_are_proven(&self) -> bool {
        self.key_releases == KeyReleases::Arrived
    }

    pub(super) fn note_popped_key_release_flags(&mut self) {
        if self.takes_text() {
            self.keys_down.clear();
            if self.key_releases == KeyReleases::Arrived {
                self.key_releases = KeyReleases::Expected;
            }
        }
    }

    pub fn note_keys_queued_since(&mut self, since: Instant) {
        self.keys_queued_since = Some(since);
    }

    /// The earliest time at which a key that the list takes now can have
    /// arrived: a key that waited in the input arrived after the list last
    /// found no waiting input.
    pub(super) fn earliest_arrival(&self, now: Instant) -> Instant {
        self.keys_queued_since.map_or(now, |since| since.min(now))
    }

    /// True for an answer key, or an option key of a question draft, that can
    /// have arrived before a refresh changed the entries or their order. Sets
    /// the notice.
    pub(super) fn refuses_press_before_queue_change(&mut self, key: &Key, now: Instant) -> bool {
        let earliest = self.earliest_arrival(now);
        let refuses = self
            .queue_changed_at
            .is_some_and(|changed| earliest < changed)
            && (is_answer_key(key) || self.is_option_key_of_question(key));
        if refuses {
            self.notice = Some(QUEUE_CHANGED.to_owned());
        }
        refuses
    }

    /// True for a number or `t` while the selected entry is a question
    /// without an answer, where the key marks an option or opens a text.
    fn is_option_key_of_question(&self, key: &Key) -> bool {
        matches!(key, Key::Character('1'..='9' | 't'))
            && self
                .selected()
                .is_some_and(|listed| !self.answered.contains_key(&listed.id))
            && self.question_draft().is_some()
    }

    pub(super) fn is_same_answer_key_again(&mut self, key: &Key, now: Instant) -> bool {
        if self.releases_are_proven() || !is_answer_key(key) {
            return false;
        }
        let earliest = self.earliest_arrival(now);
        let is_again = self.last_answer_key.as_ref().is_some_and(|(last, at)| {
            last == key && earliest.saturating_duration_since(*at) < SAME_KEY_WINDOW
        });
        self.last_answer_key = Some((key.clone(), now));
        is_again
    }

    fn note_proof_of_key_releases(&mut self, now: Instant) {
        if !self.wants_key_release_flags() {
            return;
        }
        if self.key_releases == KeyReleases::Expected {
            let earliest = self.earliest_arrival(now);
            self.keys_down.drop_expired_without_proof(earliest);
        }
        self.key_releases = KeyReleases::Arrived;
    }
}

pub(super) fn is_answer_key(key: &Key) -> bool {
    matches!(key, Key::Character('a' | 'd') | Key::Enter)
}
