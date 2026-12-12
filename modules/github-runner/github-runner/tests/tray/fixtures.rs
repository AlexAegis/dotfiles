use std::{
    process,
    time::{Duration, Instant},
};

use github_runner::{
    config::RepoKey,
    runtime_state::{IdleStatus, StatusFile, StatusMode, StatusSnapshot},
    slot::state::{RunnerRef, RunningJob, SlotState},
    systemd_units::{ServiceReading, ServiceStatus, UnitActiveState},
    tray::observation::{RunnerObservation, TrayClock, observe},
};

pub const WALL: u64 = 1_800_000_000;
pub const MONOTONIC: Duration = Duration::from_secs(100_000);

pub fn repo() -> RepoKey {
    RepoKey::parse("example-owner/example-repo").unwrap()
}

pub fn runner() -> RunnerRef {
    RunnerRef {
        repo: repo(),
        runner_id: 42,
        runner_name: "aegis-vm-box-s0-1-1".to_owned(),
    }
}

pub fn job(name: &str, run_id: Option<u64>) -> RunningJob {
    RunningJob {
        job_id: 222,
        run_id,
        name: name.to_owned(),
    }
}

pub fn running(job: Option<RunningJob>) -> SlotState {
    SlotState::Running {
        runner: runner(),
        busy_since: Instant::now(),
        job,
        deadline: Instant::now(),
    }
}

/// One value of each slot state, in the order of the enum.
pub fn each_slot_state() -> Vec<SlotState> {
    let now = Instant::now();
    let runner = Some(runner());
    vec![
        SlotState::Idle,
        SlotState::Starting {
            repo: repo(),
            runner: None,
            deadline: now,
        },
        SlotState::WaitingForPickup {
            runner: runner.clone().unwrap(),
            deadline: now,
        },
        SlotState::DeletingRunner {
            runner: runner.clone().unwrap(),
            deadline: now,
        },
        running(Some(job("Check", Some(111)))),
        SlotState::Stopping {
            runner: runner.clone(),
            queue_reaper_on_exit: false,
            deadline: now,
        },
        SlotState::ForceKilling {
            runner: runner.clone(),
            queue_reaper_on_exit: false,
            deadline: now,
            attempts: 1,
        },
        SlotState::Cleaning { attempts: 0 },
        SlotState::QuarantinedUnit {
            runner: runner.clone(),
            queue_reaper_on_exit: false,
            retry_at: now,
            attempts: 1,
        },
        SlotState::QuarantinedClean {
            retry_at: now,
            attempts: 1,
        },
        SlotState::ShutdownStuckUnit { runner },
    ]
}

pub fn reading(active_state: &str) -> ServiceReading {
    let active_state = UnitActiveState::parse(active_state);
    let is_exited = active_state.is_exited();
    ServiceReading {
        status: ServiceStatus {
            active_state,
            main_pid: if is_exited { 0 } else { process::id() },
            has_pending_job: false,
        },
        load_state: "loaded".to_owned(),
        sub_state: "running".to_owned(),
        n_restarts: 0,
        main_start_monotonic_micros: 0,
    }
}

/// The input of one read, turned into an observation by `observe`.
pub struct Scene {
    pub unit: Result<Option<ServiceReading>, String>,
    pub file: Result<StatusFile, String>,
    pub status_age_secs: u64,
}

impl Scene {
    /// An `active` unit whose main process started 10 minutes ago, with a
    /// trusted status file of these slots, written 1 s ago.
    pub fn active(mode: StatusMode, slots: &[SlotState]) -> Self {
        Self::unit("active")
            .with_main_age(Some(Duration::from_mins(10)))
            .with_file(mode, slots)
    }

    /// A unit in this state, without a status file.
    pub fn unit(active_state: &str) -> Self {
        Self {
            unit: Ok(Some(reading(active_state))),
            file: Ok(StatusFile::Missing),
            status_age_secs: 1,
        }
    }

    pub fn not_loaded() -> Self {
        Self {
            unit: Ok(None),
            file: Ok(StatusFile::Missing),
            status_age_secs: 1,
        }
    }

    pub fn with_file(mut self, mode: StatusMode, slots: &[SlotState]) -> Self {
        self.file = Ok(StatusFile::Valid(StatusSnapshot::from_supervisor(
            mode,
            slots,
            WALL,
            false,
            IdleStatus::default(),
        )));
        self
    }

    pub fn with_reading(mut self, change: impl FnOnce(&mut ServiceReading)) -> Self {
        if let Ok(Some(reading)) = &mut self.unit {
            change(reading);
        }
        self
    }

    pub fn with_snapshot(mut self, change: impl FnOnce(&mut StatusSnapshot)) -> Self {
        if let Ok(StatusFile::Valid(snapshot)) = &mut self.file {
            change(snapshot);
        }
        self
    }

    pub fn with_main_age(self, age: Option<Duration>) -> Self {
        let micros = age.map_or(0, |age| {
            u64::try_from(MONOTONIC.checked_sub(age).unwrap().as_micros()).unwrap()
        });
        self.with_reading(|reading| reading.main_start_monotonic_micros = micros)
    }

    pub fn with_status_age(mut self, secs: u64) -> Self {
        self.status_age_secs = secs;
        self
    }

    pub fn observe(self) -> RunnerObservation {
        observe(
            self.unit,
            self.file,
            TrayClock {
                wall_unix_secs: WALL + self.status_age_secs,
                monotonic: MONOTONIC,
            },
        )
    }
}
