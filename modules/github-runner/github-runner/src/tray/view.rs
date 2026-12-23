use crate::{
    runtime_state::{IdleStatus, Untrusted},
    systemd_units::UnitActiveState,
    tray::{
        commands::{TrayCommand, UnitCommand, command_enabled},
        jobs::{job_count, job_entry, running_jobs},
        look::{FailReason, LOADED, RunnerLook, UnknownReason, failure, look},
        markup::rich_text,
        observation::{RunnerObservation, StatusReading},
    },
};

/// One menu entry for each slot index up to the largest
/// `max_concurrent_vms`, so that the menu keeps its structure.
pub const JOB_SLOTS: usize = 64;
/// The frames of an animated look, each turned by 45 degrees.
pub const FRAMES: u8 = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobItem {
    pub label: String,
    pub visible: bool,
}

/// What the tray shows for one observation: the icon, the texts and the
/// flags of the menu items.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrayView {
    look: RunnerLook,
    frame: u8,
    summary: String,
    job_items: Vec<JobItem>,
    job_count: usize,
    running_jobs: usize,
    enabled: Vec<(TrayCommand, bool)>,
}

impl TrayView {
    /// The view of the observation. `frame` counts only for an animated look.
    #[must_use]
    pub fn new(observation: &RunnerObservation, frame: u8) -> Self {
        let look = look(observation);
        let frame = if is_animated(&look) {
            frame % FRAMES
        } else {
            0
        };
        let job_items = (0..JOB_SLOTS)
            .map(|slot| {
                job_entry(observation, slot).map_or(
                    JobItem {
                        label: String::new(),
                        visible: false,
                    },
                    |entry| JobItem {
                        label: menu_label(&entry.label),
                        visible: true,
                    },
                )
            })
            .collect();
        Self {
            summary: summary(observation, &look),
            look,
            frame,
            job_items,
            job_count: job_count(observation),
            running_jobs: running_jobs(observation),
            enabled: menu_commands()
                .map(|command| (command, command_enabled(command, observation)))
                .collect(),
        }
    }

    #[must_use]
    pub const fn look(&self) -> &RunnerLook {
        &self.look
    }

    #[must_use]
    pub fn icon_name(&self) -> String {
        icon_name(&self.look, self.frame)
    }

    #[must_use]
    pub const fn is_animated(&self) -> bool {
        is_animated(&self.look)
    }

    #[must_use]
    pub const fn needs_attention(&self) -> bool {
        matches!(self.look, RunnerLook::Failed(_))
    }

    /// The first item of the menu.
    #[must_use]
    pub fn header(&self) -> String {
        menu_label(&format!("Aegis runner: {}", self.summary))
    }

    /// The state as plain text, such as `running, 2 jobs`.
    #[must_use]
    pub fn summary(&self) -> &str {
        &self.summary
    }

    /// The description of the tooltip: the summary as rich text, because the
    /// specification of the `StatusNotifierItem` lets a host read it as HTML.
    #[must_use]
    pub fn tooltip(&self) -> String {
        rich_text(&self.summary)
    }

    #[must_use]
    pub fn job_items(&self) -> &[JobItem] {
        &self.job_items
    }

    #[must_use]
    pub const fn job_count(&self) -> usize {
        self.job_count
    }

    #[must_use]
    pub fn jobs_label(&self) -> String {
        format!("Active jobs ({})", self.job_count)
    }

    /// The menu label of a unit command or of the log item.
    #[must_use]
    pub fn label(&self, command: TrayCommand) -> String {
        let text = command.label();
        match command {
            TrayCommand::Unit(UnitCommand::RestartNow | UnitCommand::StopNow)
                if self.running_jobs > 0 =>
            {
                menu_label(&format!(
                    "{text} (cancels {})",
                    counted(self.running_jobs, "job", "jobs")
                ))
            }
            _ => menu_label(&text),
        }
    }

    /// The flag of the menu item of the command, from `command_enabled`.
    /// `false` for a command without a menu item.
    #[must_use]
    pub fn enabled(&self, command: TrayCommand) -> bool {
        self.enabled
            .iter()
            .any(|(known, enabled)| *known == command && *enabled)
    }
}

/// The command of each menu item.
fn menu_commands() -> impl Iterator<Item = TrayCommand> {
    UnitCommand::ALL
        .into_iter()
        .map(TrayCommand::Unit)
        .chain([TrayCommand::ShowLogs])
        .chain((0..JOB_SLOTS).map(TrayCommand::OpenSlot))
}

#[must_use]
pub fn icon_name(look: &RunnerLook, frame: u8) -> String {
    let name = match look {
        RunnerLook::Stopped => "stopped",
        RunnerLook::Idle => "idle",
        RunnerLook::Holding => "holding",
        RunnerLook::Busy => "busy",
        RunnerLook::Failed(_) => "failed",
        RunnerLook::Unknown(_) => "unknown",
        RunnerLook::Working => return format!("aegis-runner-working-{}", angle(frame)),
        RunnerLook::Draining => return format!("aegis-runner-draining-{}", angle(frame)),
    };
    format!("aegis-runner-{name}")
}

fn angle(frame: u8) -> u16 {
    45 * u16::from(frame % FRAMES)
}

const fn is_animated(look: &RunnerLook) -> bool {
    matches!(look, RunnerLook::Working | RunnerLook::Draining)
}

/// The text of a menu label: each `_` doubled, because the menu protocol
/// reads a single one as the mark of the access key.
#[must_use]
pub fn menu_label(text: &str) -> String {
    text.replace('_', "__")
}

fn counted(count: usize, singular: &str, plural: &str) -> String {
    if count == 1 {
        format!("1 {singular}")
    } else {
        format!("{count} {plural}")
    }
}

/// The summary: the look with its automatic restarts and its detail, such as
/// `running (3 restarts), 2 jobs`, then a failure that the look does not
/// show and an unusable unit file.
fn summary(observation: &RunnerObservation, look: &RunnerLook) -> String {
    let reading = observation.reading();
    let (state, detail) = look_text(observation, look);
    let restarts = match reading.map_or(0, |reading| reading.n_restarts) {
        0 => String::new(),
        count => format!(" ({})", counted(count as usize, "restart", "restarts")),
    };
    let head = match detail {
        Some(detail) => format!("{state}{restarts}, {detail}"),
        None => format!("{state}{restarts}"),
    };
    let mut parts = vec![head];
    let reason = failure(observation);
    if let Some(reason) =
        reason.filter(|reason| !matches!(look, RunnerLook::Failed(shown) if shown == reason))
    {
        parts.push(format!("failed, {}", reason_text(&reason)));
    }
    if let Some(reading) = reading.filter(|reading| {
        reading.load_state != LOADED
            && *look != RunnerLook::Unknown(UnknownReason::UnusableUnitFile)
    }) {
        parts.push(format!("unit file {}", reading.load_state));
    }
    parts.join("; ")
}

/// The state word of the look and its detail.
fn look_text(observation: &RunnerObservation, look: &RunnerLook) -> (&'static str, Option<String>) {
    match look {
        RunnerLook::Stopped => ("stopped", None),
        RunnerLook::Idle => ("idle", None),
        RunnerLook::Busy => ("busy", None),
        RunnerLook::Holding => {
            let idle = observation.snapshot().map(|snapshot| &snapshot.idle);
            let waiting = idle.map_or(0, |idle| idle.waiting_jobs);
            let context = idle.map_or_else(String::new, holding_context);
            (
                "holding",
                Some(format!(
                    "{} for an idle host{context}",
                    counted(waiting, "job waits", "jobs wait")
                )),
            )
        }
        RunnerLook::Working => (
            "running",
            Some(counted(running_jobs(observation), "job", "jobs")),
        ),
        RunnerLook::Draining => (
            "draining",
            Some(counted(running_jobs(observation), "job", "jobs")),
        ),
        RunnerLook::Failed(reason) => ("failed", Some(reason_text(reason))),
        RunnerLook::Unknown(reason) => ("unknown", Some(unknown_text(observation, *reason))),
    }
}

fn host_state_label(state: &str) -> Option<String> {
    match state.trim_matches(|c: char| c.is_whitespace() || c == '_') {
        "" => None,
        "cpu_peak" => Some("CPU peak".to_owned()),
        "first_vm_only" => Some("first VM only".to_owned()),
        other => Some(other.replace('_', " ")),
    }
}

fn holding_context(idle: &IdleStatus) -> String {
    let state = host_state_label(&idle.host_state);
    match (state.as_deref(), idle.host_busy_percent) {
        (Some("busy") | None, Some(percent)) => format!(" (busy {percent}%)"),
        (Some(label), Some(percent)) => format!(" ({label}, busy {percent}%)"),
        (Some(label), None) => format!(" ({label})"),
        (None, None) => String::new(),
    }
}

fn reason_text(reason: &FailReason) -> String {
    match reason {
        FailReason::UnitFailed => "the supervisor unit failed".to_owned(),
        FailReason::AutoRestart => "restarting after a failure".to_owned(),
        FailReason::RecentRestart => "restarted after a failure".to_owned(),
        FailReason::SlotStuck { slot, state } => format!("slot {slot} {}", state.replace('_', " ")),
        FailReason::SlotFailures { slot, failures } => {
            format!(
                "slot {slot}: {}",
                counted(*failures as usize, "failed try", "failed tries")
            )
        }
    }
}

fn unknown_text(observation: &RunnerObservation, reason: UnknownReason) -> String {
    let reading = observation.reading();
    match reason {
        UnknownReason::UnitUnreadable => {
            observation.unit.as_ref().err().cloned().unwrap_or_default()
        }
        UnknownReason::UnknownActiveState => {
            match reading.map(|reading| &reading.status.active_state) {
                Some(UnitActiveState::Other(state)) => format!("unit state {state}"),
                _ => "unit state unknown".to_owned(),
            }
        }
        UnknownReason::UnusableUnitFile => format!(
            "unit file {}",
            reading.map_or("unknown", |reading| reading.load_state.as_str())
        ),
        UnknownReason::StaleStatus => format!(
            "no status for {} s",
            observation.status_age.unwrap_or_default().as_secs()
        ),
        UnknownReason::NoTrustedStatus => status_problem(&observation.status),
    }
}

fn status_problem(status: &StatusReading) -> String {
    match status {
        StatusReading::Trusted(_) => "status file trusted".to_owned(),
        StatusReading::Untrusted(Untrusted::NoMainProcess) => "no main process".to_owned(),
        StatusReading::Untrusted(Untrusted::Missing) => "no status file".to_owned(),
        StatusReading::Untrusted(Untrusted::OtherPid(pid)) => {
            format!("status file of process {pid}")
        }
        StatusReading::Untrusted(Untrusted::Corrupt(reason)) => {
            format!("status file corrupt: {reason}")
        }
        StatusReading::Unreadable(error) => format!("status file unreadable: {error}"),
    }
}
