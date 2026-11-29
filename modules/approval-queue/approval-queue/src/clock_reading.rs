use std::time::Instant;

use crate::judge_deadlines::system_millis;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockReading {
    pub wall_millis: u64,
    pub steady_millis: u64,
}

impl ClockReading {
    #[must_use]
    pub fn since(origin: Instant) -> Self {
        Self {
            wall_millis: system_millis(),
            steady_millis: u64::try_from(origin.elapsed().as_millis()).unwrap_or(u64::MAX),
        }
    }
}
