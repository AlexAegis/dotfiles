use std::{
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use rustix::time::{ClockId, clock_gettime};

pub trait Clock {
    fn now(&self) -> Instant;
    fn wall_unix_secs(&self) -> u64;
    fn sleep(&self, duration: Duration);

    /// Time since boot, suspends included (`CLOCK_BOOTTIME`).
    ///
    /// # Panics
    ///
    /// The default implementation panics, so a clock without an override
    /// fails at its first read of the boot time.
    fn since_boot(&self) -> Duration {
        panic!("clock without since_boot")
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> Instant {
        Instant::now()
    }

    fn wall_unix_secs(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |duration| duration.as_secs())
    }

    fn sleep(&self, duration: Duration) {
        thread::sleep(duration);
    }

    fn since_boot(&self) -> Duration {
        boottime()
    }
}

#[must_use]
pub fn monotonic() -> Duration {
    read_clock(ClockId::Monotonic)
}

#[must_use]
pub fn boottime() -> Duration {
    read_clock(ClockId::Boottime)
}

fn read_clock(id: ClockId) -> Duration {
    Duration::try_from(clock_gettime(id)).unwrap_or_default()
}
