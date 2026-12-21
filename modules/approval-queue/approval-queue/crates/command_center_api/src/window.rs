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
    /// The worker lost the result or the close deadline expired. The command
    /// may still take effect. Do not retry it automatically.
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

/// Changes since the previous receive. Only the latest snapshot survives
/// coalescing. A result can arrive before its effects appear in a snapshot.
#[derive(Debug, Default)]
pub struct Update {
    pub snapshot: Option<Snapshot>,
    /// The snapshot became stale or the worker failed, even if a fresh
    /// snapshot followed. Cancel gestures that started before the interruption.
    pub interrupted: bool,
    /// IDs that changed revision or left the queue, including changes that
    /// reverted before delivery.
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

/// Submission half of a [`Subscription`]. Clones share its queue and sequence
/// numbers. They do not keep the window open or receive results.
#[derive(Clone)]
pub struct CommandHandle(Arc<dyn CommandSender>);

impl CommandHandle {
    #[must_use]
    pub fn new(sender: Arc<dyn CommandSender>) -> Self {
        Self(sender)
    }

    /// See [`Subscription::submit`]. A handle outliving its window returns
    /// [`SubmitError::Unavailable`].
    pub fn submit(&self, command: Command) -> Result<u64, SubmitError> {
        self.0.submit(command)
    }
}

/// One window's update stream and command queue. Use a single receiver.
/// Keep receiving while commands are pending. Dropping the window requests
/// shutdown without waiting for results.
pub trait Subscription: Send + Sync {
    /// Take all pending changes, waiting up to `timeout` for the first.
    /// `None` means no update was available. A fresh snapshot enables
    /// submission and issues the targets for this window. A stale snapshot
    /// disables submission until a fresh one arrives.
    fn receive(&self, timeout: Duration) -> Option<Update>;
    /// Enqueue without waiting for execution. Success returns a sequence
    /// number, even when the worker will refuse a stale target. Submit the
    /// original [`Target`] from this window. Errors enqueue nothing.
    ///
    /// Each accepted command has one result, in submission order, delivered
    /// by [`Self::receive`] or [`Self::close`]. Unread results count towards
    /// the queue limit.
    fn submit(&self, command: Command) -> Result<u64, SubmitError>;
    /// Share submission with another thread while the receiver waits.
    fn commands(&self) -> CommandHandle;
    /// Stop accepting commands and wait up to `timeout` for queued work.
    /// Return all unread results, marking outstanding commands
    /// [`Outcome::Indeterminate`] on timeout. A command in progress can
    /// finish after this call returns.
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
