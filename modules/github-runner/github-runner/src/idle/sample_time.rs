use std::time::Duration;

use rustix::time::{ClockId, clock_gettime};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SampleTime {
    pub awake: Duration,
    pub since_boot: Duration,
}

impl SampleTime {
    #[must_use]
    pub fn now() -> Self {
        Self {
            awake: read_clock(ClockId::Monotonic),
            since_boot: read_clock(ClockId::Boottime),
        }
    }

    #[must_use]
    pub fn awake_since(self, earlier: Self) -> Duration {
        self.awake.saturating_sub(earlier.awake)
    }

    #[must_use]
    pub fn suspended_since(self, earlier: Self) -> Duration {
        self.since_boot
            .saturating_sub(earlier.since_boot)
            .saturating_sub(self.awake_since(earlier))
    }
}

fn read_clock(id: ClockId) -> Duration {
    Duration::try_from(clock_gettime(id)).unwrap_or_default()
}
