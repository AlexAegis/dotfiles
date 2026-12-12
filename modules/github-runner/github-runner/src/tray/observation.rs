use std::time::Duration;

use crate::{
    clock::{self, Clock, SystemClock},
    runtime_state::{StatusFile, StatusSnapshot, Untrusted, trusted_snapshot},
    systemd_units::ServiceReading,
};

/// The two clocks of one read: the wall clock for the age of the status
/// file and the monotonic clock for the age of the main process.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrayClock {
    pub wall_unix_secs: u64,
    pub monotonic: Duration,
}

impl TrayClock {
    #[must_use]
    pub fn read() -> Self {
        Self {
            wall_unix_secs: SystemClock.wall_unix_secs(),
            monotonic: clock::monotonic(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatusReading {
    Trusted(StatusSnapshot),
    Untrusted(Untrusted),
    Unreadable(String),
}

/// One read of the supervisor unit and its status file. `unit` is `Ok(None)`
/// for a unit that systemd has not loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerObservation {
    pub unit: Result<Option<ServiceReading>, String>,
    pub status: StatusReading,
    pub status_age: Option<Duration>,
    pub main_age: Option<Duration>,
}

impl RunnerObservation {
    /// The observation before the first read.
    #[must_use]
    pub fn connecting() -> Self {
        Self {
            unit: Err("connecting".to_owned()),
            status: StatusReading::Untrusted(Untrusted::NoMainProcess),
            status_age: None,
            main_age: None,
        }
    }

    #[must_use]
    pub fn reading(&self) -> Option<&ServiceReading> {
        self.unit.as_ref().ok().and_then(Option::as_ref)
    }

    #[must_use]
    pub fn snapshot(&self) -> Option<&StatusSnapshot> {
        match &self.status {
            StatusReading::Trusted(snapshot) => Some(snapshot),
            StatusReading::Untrusted(_) | StatusReading::Unreadable(_) => None,
        }
    }
}

/// The observation of a unit read and the status file read right after it.
#[must_use]
pub fn observe(
    unit: Result<Option<ServiceReading>, String>,
    status_file: Result<StatusFile, String>,
    clock: TrayClock,
) -> RunnerObservation {
    let reading = unit.as_ref().ok().and_then(Option::as_ref);
    let main_pid = reading.map_or(0, |reading| reading.status.main_pid);
    let status = match status_file {
        Ok(file) => match trusted_snapshot(&file, main_pid) {
            Ok(snapshot) => StatusReading::Trusted(snapshot.clone()),
            Err(untrusted) => StatusReading::Untrusted(untrusted),
        },
        Err(error) => StatusReading::Unreadable(error),
    };
    let status_age = match &status {
        StatusReading::Trusted(snapshot) => Some(Duration::from_secs(
            clock
                .wall_unix_secs
                .saturating_sub(snapshot.updated_unix_secs),
        )),
        StatusReading::Untrusted(_) | StatusReading::Unreadable(_) => None,
    };
    let main_age = reading
        .map(|reading| reading.main_start_monotonic_micros)
        .filter(|micros| *micros != 0)
        .and_then(|micros| clock.monotonic.checked_sub(Duration::from_micros(micros)));
    RunnerObservation {
        unit,
        status,
        status_age,
        main_age,
    }
}
