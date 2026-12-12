/// What the state of a slot in the status file means for the tray.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotPhase {
    Idle,
    Pending,
    Running,
    Busy,
    Stuck,
}

impl SlotPhase {
    /// The phase of a state name of the status file. A name that the tray
    /// does not know counts as `Idle`.
    #[must_use]
    pub fn of(state: &str) -> Self {
        match state {
            "starting" | "waiting_for_pickup" => Self::Pending,
            "running" => Self::Running,
            "deleting_runner" | "stopping" | "force_killing" | "cleaning" => Self::Busy,
            "quarantined_unit" | "quarantined_clean" | "shutdown_stuck_unit" => Self::Stuck,
            _ => Self::Idle,
        }
    }

    /// A slot that waits for a job or runs one gets an entry in the menu.
    #[must_use]
    pub const fn has_job_entry(self) -> bool {
        matches!(self, Self::Pending | Self::Running)
    }
}
