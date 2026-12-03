use std::time::{Duration, Instant};

use crate::button_effects::MOVING_BORDER_STEP_MILLIS;

pub const FOLDER_READ_INTERVAL: Duration = Duration::from_millis(250);
pub const ANIMATION_FRAME: Duration = Duration::from_millis(30);
pub const MOVING_BORDER_FRAME: Duration = Duration::from_millis(MOVING_BORDER_STEP_MILLIS);

#[derive(Debug, Default)]
pub struct ListClock {
    last_read: Option<Instant>,
    effects_origin: Option<Instant>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrawClocks {
    pub wall_millis: u64,
    pub effects_millis: u64,
}

impl ListClock {
    pub fn effects_millis(&mut self, now: Instant) -> u64 {
        let origin = *self.effects_origin.get_or_insert(now);
        u64::try_from(now.saturating_duration_since(origin).as_millis()).unwrap_or(u64::MAX)
    }

    #[must_use]
    pub fn is_read_due(&self, now: Instant) -> bool {
        self.last_read
            .is_none_or(|last| now.saturating_duration_since(last) >= FOLDER_READ_INTERVAL)
    }

    pub fn note_read(&mut self, now: Instant) {
        self.last_read = Some(now);
    }

    #[must_use]
    pub fn wait(&self, now: Instant, frame: Option<Duration>) -> Duration {
        let until_read = self.last_read.map_or(Duration::ZERO, |last| {
            FOLDER_READ_INTERVAL.saturating_sub(now.saturating_duration_since(last))
        });
        frame.map_or(until_read, |frame| until_read.min(frame))
    }
}
