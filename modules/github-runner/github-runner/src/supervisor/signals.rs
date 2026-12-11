use std::{
    io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use signal_hook::{
    consts::signal::{SIGUSR1, SIGUSR2},
    flag,
};

use crate::slot::state::SupervisorMode;

/// The drain flags that the signal handlers set: `drain_or_stop` for
/// `SIGUSR1`, which stops the running jobs when the supervisor already
/// drains, and `drain_only` for `SIGUSR2`, which never stops them.
#[derive(Debug, Default)]
pub struct DrainSignals {
    pub drain_or_stop: Arc<AtomicBool>,
    pub drain_only: Arc<AtomicBool>,
}

impl DrainSignals {
    /// Registers `SIGUSR1` on `drain_or_stop` and `SIGUSR2` on `drain_only`.
    pub fn register() -> io::Result<Self> {
        let signals = Self::default();
        flag::register(SIGUSR1, Arc::clone(&signals.drain_or_stop))?;
        flag::register(SIGUSR2, Arc::clone(&signals.drain_only))?;
        Ok(signals)
    }

    /// Returns the mode after the flags set since the last call, and clears
    /// the flags. `drain_or_stop` comes first, so a `SIGUSR2` in the same step
    /// never turns a first `SIGUSR1` into a second.
    #[must_use]
    pub fn apply(&self, mode: SupervisorMode) -> SupervisorMode {
        let mode = if self.drain_or_stop.swap(false, Ordering::AcqRel) {
            mode.on_drain_requested()
        } else {
            mode
        };
        if self.drain_only.swap(false, Ordering::AcqRel) {
            mode.on_drain_only_requested()
        } else {
            mode
        }
    }
}
