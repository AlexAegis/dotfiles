use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

use ping_throttle::{Cadence, Notifier, Ping};

/// The cadence of the preset `Normal`. A prompt that arrives while no
/// prompt waits for a ping pings at once, when the last ping is 30 seconds
/// old. After a ping, no ping comes for 30 seconds. Then 4 prompts that wait
/// for a ping get one, or fewer when the oldest of them waited 2 minutes.
pub const CADENCE: Cadence = Cadence {
    quiet_time: Duration::from_secs(30),
    batch_size: 4,
    longest_wait: Duration::from_secs(120),
};

/// Follows the waiting prompts and pings its subscriber at a cadence, one
/// ping for all prompts that wait at that time.
#[derive(Debug)]
pub struct PingWatch {
    notifier: Notifier<String>,
    known: HashSet<String>,
}

impl PingWatch {
    #[must_use]
    pub fn new(cadence: Cadence, subscriber: impl FnMut(&Ping<String>) + Send + 'static) -> Self {
        let mut notifier = Notifier::new(cadence);
        notifier.subscribe(subscriber);
        Self {
            notifier,
            known: HashSet::new(),
        }
    }

    /// Replaces the cadence. The waiting prompts keep their wait and the
    /// quiet time after the last ping keeps its start.
    pub fn set_cadence(&mut self, cadence: Cadence) {
        self.notifier.set_cadence(cadence);
    }

    /// Takes the IDs of the prompts that wait at `now`, oldest first, then
    /// the keys of what else waits for a ping, and pings when the cadence
    /// allows it. A prompt that left the queue counts for no ping. While the
    /// pings are muted, no ping comes: the prompts keep their wait and ping
    /// when the mute ends.
    pub fn refresh(&mut self, waiting: Vec<String>, now: Instant, is_muted: bool) {
        let waiting_set: HashSet<&str> = waiting.iter().map(String::as_str).collect();
        self.known.retain(|id| {
            if waiting_set.contains(id.as_str()) {
                true
            } else {
                self.notifier.leave(id);
                false
            }
        });
        for id in waiting {
            if !self.known.contains(&id) {
                self.known.insert(id.clone());
                self.notifier.arrive(id, now);
            }
        }
        if !is_muted {
            self.notifier.poll(now);
        }
    }
}
