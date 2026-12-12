use std::time::Duration;

use crate::{
    runtime_state::{SlotStatusSummary, StatusMode},
    systemd_units::UnitActiveState,
    tray::{observation::RunnerObservation, slot_phase::SlotPhase},
};

/// A process of an automatic restart younger than this counts as a failure.
pub const RECENT_RESTART: Duration = Duration::from_mins(15);
/// A main process younger than this may still have no status file.
pub const START_GRACE: Duration = Duration::from_secs(30);
/// A status file older than this shows a supervisor that hangs.
pub const STALE_STATUS: Duration = Duration::from_secs(300);
pub const LOADED: &str = "loaded";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FailReason {
    UnitFailed,
    AutoRestart,
    RecentRestart,
    SlotStuck { slot: usize, state: String },
    SlotFailures { slot: usize, failures: u32 },
}

impl FailReason {
    /// A failure of the unit, which then has no process and runs no job.
    #[must_use]
    pub const fn is_unit_failure(&self) -> bool {
        matches!(self, Self::UnitFailed | Self::AutoRestart)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnknownReason {
    UnitUnreadable,
    UnknownActiveState,
    UnusableUnitFile,
    StaleStatus,
    NoTrustedStatus,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunnerLook {
    Stopped,
    Idle,
    Holding,
    Busy,
    Working,
    Draining,
    Failed(FailReason),
    Unknown(UnknownReason),
}

/// The first failure of the unit, of its main process or of a slot.
#[must_use]
pub fn failure(observation: &RunnerObservation) -> Option<FailReason> {
    if let Some(reading) = observation.reading() {
        if reading.status.active_state == UnitActiveState::Failed {
            return Some(FailReason::UnitFailed);
        }
        if matches!(
            reading.sub_state.as_str(),
            "auto-restart" | "auto-restart-queued"
        ) {
            return Some(FailReason::AutoRestart);
        }
        if reading.status.main_pid != 0
            && reading.n_restarts > 0
            && observation.main_age.is_some_and(|age| age < RECENT_RESTART)
        {
            return Some(FailReason::RecentRestart);
        }
    }
    observation.snapshot()?.slots.iter().find_map(slot_failure)
}

fn slot_failure(summary: &SlotStatusSummary) -> Option<FailReason> {
    if SlotPhase::of(&summary.state) == SlotPhase::Stuck {
        return Some(FailReason::SlotStuck {
            slot: summary.slot,
            state: summary.state.clone(),
        });
    }
    summary
        .failures
        .filter(|failures| *failures > 0)
        .map(|failures| FailReason::SlotFailures {
            slot: summary.slot,
            failures,
        })
}

/// The look of the icon: the first row of the look table that matches.
#[must_use]
pub fn look(observation: &RunnerObservation) -> RunnerLook {
    let reading = match &observation.unit {
        Err(_) => return RunnerLook::Unknown(UnknownReason::UnitUnreadable),
        Ok(None) => return RunnerLook::Stopped,
        Ok(Some(reading)) => reading,
    };
    let snapshot = observation.snapshot();
    let mode = snapshot.map(|snapshot| snapshot.mode);
    let has_slot = |phase: SlotPhase| {
        snapshot.is_some_and(|snapshot| {
            snapshot
                .slots
                .iter()
                .any(|slot| SlotPhase::of(&slot.state) == phase)
        })
    };
    let is_stale = observation.status_age.is_some_and(|age| age > STALE_STATUS);
    let is_young = observation.main_age.is_some_and(|age| age < START_GRACE);
    match (&reading.status.active_state, failure(observation)) {
        (UnitActiveState::Other(_), _) => RunnerLook::Unknown(UnknownReason::UnknownActiveState),
        (UnitActiveState::Inactive | UnitActiveState::Failed, _)
            if reading.load_state != LOADED =>
        {
            RunnerLook::Unknown(UnknownReason::UnusableUnitFile)
        }
        (UnitActiveState::Inactive, _) if reading.status.has_pending_job => RunnerLook::Busy,
        (UnitActiveState::Inactive, _) => RunnerLook::Stopped,
        (_, Some(reason)) if reason.is_unit_failure() => RunnerLook::Failed(reason),
        (UnitActiveState::Active, _) if is_stale => RunnerLook::Unknown(UnknownReason::StaleStatus),
        (UnitActiveState::Deactivating, _) => RunnerLook::Draining,
        _ if matches!(mode, Some(StatusMode::Draining | StatusMode::ShuttingDown)) => {
            RunnerLook::Draining
        }
        _ if has_slot(SlotPhase::Running) => RunnerLook::Working,
        (_, Some(reason)) => RunnerLook::Failed(reason),
        (UnitActiveState::Activating, _) => RunnerLook::Busy,
        _ if mode == Some(StatusMode::Starting) || (snapshot.is_none() && is_young) => {
            RunnerLook::Busy
        }
        _ if snapshot.is_none() => RunnerLook::Unknown(UnknownReason::NoTrustedStatus),
        _ if has_slot(SlotPhase::Pending) || has_slot(SlotPhase::Busy) => RunnerLook::Busy,
        _ if snapshot.is_some_and(|snapshot| snapshot.idle.waiting_jobs > 0) => RunnerLook::Holding,
        _ => RunnerLook::Idle,
    }
}
