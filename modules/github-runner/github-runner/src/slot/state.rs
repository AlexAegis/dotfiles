use std::time::{Duration, Instant};

use crate::config::RepoKey;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SupervisorMode {
    Active,
    Draining,
    ShuttingDown,
}

impl SupervisorMode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Draining => "draining",
            Self::ShuttingDown => "shutting_down",
        }
    }

    #[must_use]
    pub const fn on_drain_requested(self) -> Self {
        match self {
            Self::Active => Self::Draining,
            Self::Draining | Self::ShuttingDown => Self::ShuttingDown,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunnerRef {
    pub repo: RepoKey,
    pub runner_id: u64,
    pub runner_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteOutcome {
    Deleted,
    NotFound,
    Busy422,
    RateLimited(Duration),
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotDeadlines {
    pub start: Duration,
    pub pickup: Duration,
    pub delete: Duration,
    pub run: Duration,
    pub stop: Duration,
    pub kill: Duration,
    pub quarantine_base: Duration,
    pub quarantine_max: Duration,
}

impl Default for SlotDeadlines {
    fn default() -> Self {
        Self {
            start: Duration::from_secs(60),
            pickup: Duration::from_secs(90),
            delete: Duration::from_secs(10),
            run: Duration::from_mins(365),
            stop: Duration::from_secs(20),
            kill: Duration::from_secs(10),
            quarantine_base: Duration::from_secs(10),
            quarantine_max: Duration::from_secs(300),
        }
    }
}

impl SlotDeadlines {
    #[must_use]
    pub fn quarantine_backoff(&self, attempts: u32) -> Duration {
        let shift = attempts.saturating_sub(1).min(10);
        let factor = 1_u32.checked_shl(shift).unwrap_or(u32::MAX);
        self.quarantine_base
            .saturating_mul(factor)
            .min(self.quarantine_max)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlotState {
    Idle,
    Starting {
        repo: RepoKey,
        runner: Option<RunnerRef>,
        deadline: Instant,
    },
    WaitingForPickup {
        runner: RunnerRef,
        deadline: Instant,
    },
    DeletingRunner {
        runner: RunnerRef,
        deadline: Instant,
    },
    Running {
        runner: RunnerRef,
        busy_since: Instant,
        observed_in_jobs: bool,
        deadline: Instant,
    },
    Stopping {
        runner: Option<RunnerRef>,
        queue_reaper_on_exit: bool,
        deadline: Instant,
    },
    ForceKilling {
        runner: Option<RunnerRef>,
        queue_reaper_on_exit: bool,
        deadline: Instant,
        attempts: u32,
    },
    Cleaning {
        attempts: u32,
    },
    QuarantinedUnit {
        runner: Option<RunnerRef>,
        queue_reaper_on_exit: bool,
        retry_at: Instant,
        attempts: u32,
    },
    QuarantinedClean {
        retry_at: Instant,
        attempts: u32,
    },
    ShutdownStuckUnit {
        runner: Option<RunnerRef>,
    },
}

impl SlotState {
    #[must_use]
    pub const fn name(&self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Starting { .. } => "starting",
            Self::WaitingForPickup { .. } => "waiting_for_pickup",
            Self::DeletingRunner { .. } => "deleting_runner",
            Self::Running { .. } => "running",
            Self::Stopping { .. } => "stopping",
            Self::ForceKilling { .. } => "force_killing",
            Self::Cleaning { .. } => "cleaning",
            Self::QuarantinedUnit { .. } => "quarantined_unit",
            Self::QuarantinedClean { .. } => "quarantined_clean",
            Self::ShutdownStuckUnit { .. } => "shutdown_stuck_unit",
        }
    }

    #[must_use]
    pub const fn is_exit_ready(&self, mode: SupervisorMode) -> bool {
        match mode {
            SupervisorMode::Active => false,
            SupervisorMode::Draining => {
                matches!(self, Self::Idle | Self::QuarantinedClean { .. })
            }
            SupervisorMode::ShuttingDown => matches!(
                self,
                Self::Idle | Self::QuarantinedClean { .. } | Self::ShutdownStuckUnit { .. }
            ),
        }
    }

    #[must_use]
    pub const fn requires_sleep_inhibit(&self) -> bool {
        !matches!(
            self,
            Self::Idle | Self::QuarantinedClean { .. } | Self::ShutdownStuckUnit { .. }
        )
    }

    #[must_use]
    pub fn runner(&self) -> Option<&RunnerRef> {
        match self {
            Self::Starting { runner, .. }
            | Self::Stopping { runner, .. }
            | Self::ForceKilling { runner, .. }
            | Self::QuarantinedUnit { runner, .. }
            | Self::ShutdownStuckUnit { runner } => runner.as_ref(),
            Self::WaitingForPickup { runner, .. }
            | Self::DeletingRunner { runner, .. }
            | Self::Running { runner, .. } => Some(runner),
            Self::Idle | Self::Cleaning { .. } | Self::QuarantinedClean { .. } => None,
        }
    }

    #[must_use]
    pub fn counts_against_queued_demand(
        &self,
        now: Instant,
        lag_grace: Duration,
    ) -> Option<&RepoKey> {
        match self {
            Self::Starting { repo, .. } => Some(repo),
            Self::WaitingForPickup { runner, .. } | Self::DeletingRunner { runner, .. } => {
                Some(&runner.repo)
            }
            Self::Running {
                runner,
                busy_since,
                observed_in_jobs: false,
                ..
            } if now < *busy_since + lag_grace => Some(&runner.repo),
            _ => None,
        }
    }

    pub fn mark_observed_in_jobs(&mut self, runner_name: &str) {
        if let Self::Running {
            runner,
            observed_in_jobs,
            ..
        } = self
            && runner.runner_name == runner_name
        {
            *observed_in_jobs = true;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlotEvent {
    AssignJob { repo: RepoKey },
    StartDispatched { runner: RunnerRef },
    StartFailed(Option<RunnerRef>),
    UnitActive,
    RunnerBusy,
    DeleteResult(DeleteOutcome),
    UnitExited,
    CleanDone,
    CleanFailed,
    Shutdown,
    Tick,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlotAction {
    ProvisionAndStart { repo: RepoKey },
    DeleteRunner(RunnerRef),
    QueueReaper { runner: RunnerRef, delay: Duration },
    StopUnit,
    KillUnit,
    CleanLocalFiles,
    ResetFailedUnit,
    LogStuckUnit,
}
