use std::time::{Duration, Instant};

const MAX_SHIFT: u32 = 10;

#[must_use]
pub fn exponential_backoff(base: Duration, max: Duration, attempts: u32) -> Duration {
    let shift = attempts.saturating_sub(1).min(MAX_SHIFT);
    base.saturating_mul(1 << shift).min(max)
}

pub trait TimePoint: Copy + Ord {
    #[must_use]
    fn plus(self, duration: Duration) -> Self;

    #[must_use]
    fn saturating_since(self, earlier: Self) -> Duration;
}

impl TimePoint for Instant {
    fn plus(self, duration: Duration) -> Self {
        self + duration
    }

    fn saturating_since(self, earlier: Self) -> Duration {
        self.saturating_duration_since(earlier)
    }
}

impl TimePoint for Duration {
    fn plus(self, duration: Duration) -> Self {
        self.saturating_add(duration)
    }

    fn saturating_since(self, earlier: Self) -> Duration {
        self.saturating_sub(earlier)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Backoff<T> {
    attempts: u32,
    end: Option<T>,
}

impl<T> Default for Backoff<T> {
    fn default() -> Self {
        Self {
            attempts: 0,
            end: None,
        }
    }
}

impl<T: TimePoint> Backoff<T> {
    pub fn record_failure(&mut self, now: T, base: Duration, max: Duration) -> T {
        self.attempts = self.attempts.saturating_add(1);
        let next_end = now.plus(exponential_backoff(base, max, self.attempts));
        let end = self.end.map_or(next_end, |end| end.max(next_end));
        self.end = Some(end);
        end
    }

    pub fn record_success(&mut self) {
        *self = Self::default();
    }

    #[must_use]
    pub fn is_waiting(&self, now: T) -> bool {
        self.end.is_some_and(|end| now < end)
    }

    #[must_use]
    pub fn time_left(&self, now: T) -> Duration {
        self.end
            .map_or(Duration::ZERO, |end| end.saturating_since(now))
    }
}
