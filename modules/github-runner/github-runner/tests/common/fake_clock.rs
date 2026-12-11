use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use github_runner::clock::Clock;

const BOOT_BASE: Duration = Duration::from_hours(1);

#[derive(Clone)]
pub struct FakeClock {
    now: Arc<Mutex<Instant>>,
    since_boot: Arc<Mutex<Duration>>,
    wall: Arc<Mutex<u64>>,
}

impl FakeClock {
    pub fn with_wall(wall_unix_secs: u64) -> Self {
        Self {
            now: Arc::new(Mutex::new(Instant::now())),
            since_boot: Arc::new(Mutex::new(BOOT_BASE)),
            wall: Arc::new(Mutex::new(wall_unix_secs)),
        }
    }

    pub fn advance(&self, delta: Duration) {
        *self.now.lock().unwrap() += delta;
        *self.since_boot.lock().unwrap() += delta;
        *self.wall.lock().unwrap() += delta.as_secs();
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Instant {
        *self.now.lock().unwrap()
    }
    fn wall_unix_secs(&self) -> u64 {
        *self.wall.lock().unwrap()
    }
    fn sleep(&self, duration: Duration) {
        self.advance(duration);
    }
    fn since_boot(&self) -> Duration {
        *self.since_boot.lock().unwrap()
    }
}
