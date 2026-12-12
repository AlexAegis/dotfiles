use crate::{
    runtime_state::StatusMode,
    systemd_units::UnitActiveState,
    tray::{
        jobs::job_entry,
        launch::{ChildCommand, SHOW_LOGS_LABEL},
        look::LOADED,
        observation::RunnerObservation,
    },
};

/// A call on the supervisor unit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnitCommand {
    Start,
    RestartNow,
    Drain,
    StopNow,
}

impl UnitCommand {
    pub const ALL: [Self; 4] = [Self::Start, Self::RestartNow, Self::Drain, Self::StopNow];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Start => "Start",
            Self::RestartNow => "Restart now",
            Self::Drain => "Stop after the running jobs",
            Self::StopNow => "Stop now",
        }
    }
}

/// A click in the menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    Unit(UnitCommand),
    ShowLogs,
    OpenSlot(usize),
}

impl TrayCommand {
    #[must_use]
    pub fn label(self) -> String {
        match self {
            Self::Unit(command) => command.label().to_owned(),
            Self::ShowLogs => SHOW_LOGS_LABEL.to_owned(),
            Self::OpenSlot(slot) => format!("Open the job page of slot {slot}"),
        }
    }
}

/// What the loop does for a click.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Planned {
    Refused,
    Unit(UnitCommand),
    Child(ChildCommand),
}

/// Whether the command applies to the observed state: the flag of its menu
/// item, and the check of each click.
#[must_use]
pub fn command_enabled(command: TrayCommand, observation: &RunnerObservation) -> bool {
    match command {
        TrayCommand::Unit(command) => unit_command_enabled(command, observation),
        TrayCommand::ShowLogs => true,
        TrayCommand::OpenSlot(slot) => {
            job_entry(observation, slot).is_some_and(|entry| entry.url.is_some())
        }
    }
}

fn unit_command_enabled(command: UnitCommand, observation: &RunnerObservation) -> bool {
    let Ok(unit) = &observation.unit else {
        return false;
    };
    let state = unit.as_ref().map(|reading| &reading.status.active_state);
    let has_pending_job = unit
        .as_ref()
        .is_some_and(|reading| reading.status.has_pending_job);
    let is_running = matches!(
        state,
        Some(UnitActiveState::Active | UnitActiveState::Activating)
    );
    match command {
        UnitCommand::Start => unit.as_ref().is_none_or(|reading| {
            reading.status.active_state.is_exited()
                && !reading.status.has_pending_job
                && reading.load_state == LOADED
        }),
        UnitCommand::RestartNow => is_running,
        UnitCommand::StopNow => is_running || has_pending_job,
        UnitCommand::Drain => observation.snapshot().is_some_and(|snapshot| {
            snapshot.mode == StatusMode::Active && snapshot.drain_only_signal
        }),
    }
}

/// The action for a click on the observation of the current menu. A command
/// that does not apply is refused, because ksni runs the handler of a
/// disabled item too.
#[must_use]
pub fn plan(command: TrayCommand, observation: &RunnerObservation) -> Planned {
    if !command_enabled(command, observation) {
        return Planned::Refused;
    }
    match command {
        TrayCommand::Unit(command) => Planned::Unit(command),
        TrayCommand::ShowLogs => Planned::Child(ChildCommand::ShowLogs),
        TrayCommand::OpenSlot(slot) => job_entry(observation, slot)
            .and_then(|entry| entry.url)
            .map_or(Planned::Refused, |url| {
                Planned::Child(ChildCommand::OpenPage(url))
            }),
    }
}
