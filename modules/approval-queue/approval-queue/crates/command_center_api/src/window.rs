use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::{Duration, SystemTime},
};

use crate::{
    Prompt, Target, float_in_sound::SoundRequest, notification::ListedNotification,
    review::Judgment, session::ListedSession,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Selection {
    pub choices: Vec<usize>,
    pub typed: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Decision {
    ApproveOnce,
    Decline,
    Respond(Vec<Selection>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    Decide {
        target: Target,
        decision: Decision,
        message: Option<String>,
    },
    Dismiss {
        key: String,
        incident_sent_at: u64,
    },
    Mute(Duration),
    Unmute,
    Sound(SoundRequest),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Recorded,
    Refused(String),
    Indeterminate,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandResult {
    pub sequence: u64,
    pub outcome: Outcome,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Snapshot {
    pub prompts: Vec<Prompt>,
    pub notifications: Vec<ListedNotification>,
    pub sessions: Vec<ListedSession>,
    pub muted_until: Option<SystemTime>,
    pub stopped: bool,
    pub stale: bool,
    pub errors: Vec<String>,
}

#[derive(Debug, Default)]
pub struct Update {
    pub snapshot: Option<Snapshot>,
    pub interrupted: bool,
    pub changed_prompts: BTreeSet<String>,
    pub notices: Vec<String>,
    pub departures: BTreeMap<String, Judgment>,
    pub results: Vec<CommandResult>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SubmitError {
    Full,
    Unavailable,
}

pub trait CommandSender: Send + Sync {
    fn submit(&self, command: Command) -> Result<u64, SubmitError>;
}

#[derive(Clone)]
pub struct CommandHandle(Arc<dyn CommandSender>);

impl CommandHandle {
    #[must_use]
    pub fn new(sender: Arc<dyn CommandSender>) -> Self {
        Self(sender)
    }

    pub fn submit(&self, command: Command) -> Result<u64, SubmitError> {
        self.0.submit(command)
    }
}

pub trait Subscription: Send + Sync {
    fn receive(&self, timeout: Duration) -> Option<Update>;
    fn submit(&self, command: Command) -> Result<u64, SubmitError>;
    fn commands(&self) -> CommandHandle;
    fn close(self: Box<Self>, timeout: Duration) -> Vec<CommandResult>;
}

pub type Window = Box<dyn Subscription>;

/// The command that starts the queue again after a stop. It names the
/// socket too, because the socket can stop while the tray program runs.
pub const START_COMMAND: &str =
    "systemctl --user start approval-queue.socket approval-queue-notify.service";

/// The minutes that a mute until `until` still lasts at `now`, a part of a
/// minute as a whole one. `None` when the mute is over.
#[must_use]
pub fn muted_minutes(until: SystemTime, now: SystemTime) -> Option<u64> {
    let left = until
        .duration_since(now)
        .ok()
        .filter(|left| !left.is_zero())?;
    Some(u64::try_from(left.as_millis().div_ceil(60_000)).unwrap_or(u64::MAX))
}
