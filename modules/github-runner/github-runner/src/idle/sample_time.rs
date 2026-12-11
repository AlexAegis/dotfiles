use std::time::Duration;

use crate::clock::{boottime, monotonic};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SampleTime {
    pub awake: Duration,
    pub since_boot: Duration,
}

impl SampleTime {
    #[must_use]
    pub fn now() -> Self {
        Self {
            awake: monotonic(),
            since_boot: boottime(),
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
