use std::time::{Duration, Instant};

pub const FOLDER_READ_INTERVAL: Duration = Duration::from_millis(250);
pub const ANIMATION_FRAME: Duration = Duration::from_millis(30);

#[derive(Debug, Default)]
pub struct ListClock {
    last_read: Option<Instant>,
}

impl ListClock {
    #[must_use]
    pub fn is_read_due(&self, now: Instant) -> bool {
        self.last_read
            .is_none_or(|last| now.saturating_duration_since(last) >= FOLDER_READ_INTERVAL)
    }

    pub fn note_read(&mut self, now: Instant) {
        self.last_read = Some(now);
    }

    #[must_use]
    pub fn wait(&self, now: Instant, animates: bool) -> Duration {
        let until_read = self.last_read.map_or(Duration::ZERO, |last| {
            FOLDER_READ_INTERVAL.saturating_sub(now.saturating_duration_since(last))
        });
        if animates {
            until_read.min(ANIMATION_FRAME)
        } else {
            until_read
        }
    }
}
