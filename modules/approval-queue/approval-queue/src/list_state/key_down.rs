use std::time::{Duration, Instant};

use crate::key::Key;

pub const SAME_KEY_WINDOW: Duration = Duration::from_millis(700);

/// The answer keys that are down outside an open text, by the presses so
/// far. A press of a key that is down is a repeat.
#[derive(Debug, Default)]
pub(super) struct KeysDown {
    keys: Vec<KeyDown>,
}

#[derive(Debug)]
struct KeyDown {
    key: Key,
    last_press: Instant,
}

impl KeysDown {
    /// True when `key` is down. While no release is proven, a key is down
    /// until 0.7 s after its last press, counted from the earliest time at
    /// which the press can have arrived.
    pub(super) fn holds(&self, key: &Key, earliest: Instant, releases_are_proven: bool) -> bool {
        self.keys.iter().any(|down| {
            down.key == *key && (releases_are_proven || down.is_down_without_proof(earliest))
        })
    }

    /// Drops the records of the keys that count as up while no release is
    /// proven, so that the first proof does not take a key with a lost
    /// release as down again.
    pub(super) fn drop_expired_without_proof(&mut self, earliest: Instant) {
        self.keys
            .retain(|down| down.is_down_without_proof(earliest));
    }

    pub(super) fn press(&mut self, key: &Key, now: Instant) {
        match self.keys.iter_mut().find(|down| down.key == *key) {
            Some(down) => down.last_press = now,
            None => self.keys.push(KeyDown {
                key: key.clone(),
                last_press: now,
            }),
        }
    }

    /// Ends the record of the released key. True when it had one.
    pub(super) fn release(&mut self, released: &Key) -> bool {
        let count = self.keys.len();
        self.keys.retain(|down| !down.key.is_released_by(released));
        self.keys.len() != count
    }

    pub(super) fn clear(&mut self) {
        self.keys.clear();
    }
}

impl KeyDown {
    fn is_down_without_proof(&self, earliest: Instant) -> bool {
        earliest.saturating_duration_since(self.last_press) < SAME_KEY_WINDOW
    }
}
