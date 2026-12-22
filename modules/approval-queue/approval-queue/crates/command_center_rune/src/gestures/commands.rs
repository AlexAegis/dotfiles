use super::{ConnectionState, Control, Effect, Gestures, UNAVAILABLE};
use crate::{Board, Item, Page};
use command_center_api::{Command, Decision, Outcome, SubmitError, Update};
use std::collections::{BTreeMap, HashSet};

pub(crate) const CAPACITY: usize = 32;
pub(crate) const UNKNOWN_OUTCOME: &str = "Command outcome unknown";
const FULL: &str = "Command queue full";

#[derive(Clone, PartialEq, Eq, Hash)]
enum Recipient {
    Prompt(String),
    Notification(String, u64),
}

impl Recipient {
    fn of(item: Item<'_>) -> Self {
        match item {
            Item::Prompt(p) => Self::Prompt(p.target.id().into()),
            Item::Notification(n) => {
                Self::Notification(n.key.clone(), n.notification.incident_sent_at)
            }
        }
    }
}

pub(crate) struct Pending {
    recipient: Option<Recipient>,
    control: Control,
}

pub(crate) struct Submission {
    pub command: Command,
    pub pending: Pending,
}

#[derive(Default)]
pub(super) struct Commands {
    pending: BTreeMap<u64, Pending>,
    recorded: HashSet<Recipient>,
    failures: Vec<String>,
    presented: usize,
}

impl Commands {
    pub(super) fn answered(&self, page: &Page) -> bool {
        let Some(recipient) = page.selected().map(Recipient::of) else {
            return false;
        };
        self.recorded.contains(&recipient)
            || self
                .pending
                .values()
                .any(|p| p.recipient.as_ref() == Some(&recipient))
    }

    pub(super) fn acknowledge(&mut self) {
        self.failures.drain(..std::mem::take(&mut self.presented));
    }

    pub(super) fn receive(&mut self, update: &Update, page: Option<&Page>) {
        for result in &update.results {
            let Some(pending) = self.pending.remove(&result.sequence) else {
                continue;
            };
            match &result.outcome {
                Outcome::Recorded => {
                    if let Some(recipient) = pending.recipient {
                        self.recorded.insert(recipient);
                    }
                }
                Outcome::Refused(reason) => self.failures.push(reason.clone()),
                Outcome::Indeterminate => self.failures.push(UNKNOWN_OUTCOME.into()),
            }
        }
        if let Some(snapshot) = update
            .snapshot
            .as_ref()
            .or_else(|| page.map(|p| p.snapshot.as_ref()))
        {
            self.recorded.retain(|recipient| match recipient {
                Recipient::Prompt(id) => snapshot.prompts.iter().any(|p| p.target.id() == id),
                Recipient::Notification(key, sent) => snapshot
                    .notifications
                    .iter()
                    .any(|n| n.key == *key && n.notification.incident_sent_at == *sent),
            });
        }
    }
}

impl Gestures {
    pub fn presented(&mut self, page: Option<&Page>) {
        self.drawn_availability = self.availability(page);
        self.commands.presented = self.commands.failures.len();
    }

    pub fn failures(&self) -> &[String] {
        &self.commands.failures
    }

    #[cfg(any(test, feature = "desktop"))]
    pub fn pending(&self) -> Vec<u64> {
        self.commands.pending.keys().copied().collect()
    }

    pub fn submitted(&mut self, pending: Pending, result: Result<u64, SubmitError>) {
        match result {
            Ok(sequence) => {
                if pending.recipient.is_some() {
                    self.cancel();
                }
                self.commands.pending.insert(sequence, pending);
            }
            Err(SubmitError::Full) => self.status = Some(FULL.into()),
            Err(SubmitError::Unavailable) => {
                self.cancel();
                self.state = ConnectionState::Waiting;
                self.status = Some(UNAVAILABLE.into());
            }
        }
    }

    pub fn held(&self, control: Control) -> bool {
        self.held
            .as_ref()
            .is_some_and(|(_, press)| press.control == control)
    }

    pub fn sending(&self, page: &Page, control: Control) -> bool {
        self.commands.pending.values().any(|pending| {
            pending.control == control
                && (control.global() || pending.recipient == page.selected().map(Recipient::of))
        })
    }
}

impl Board {
    pub(super) fn submit(&mut self, command: Command) -> Effect {
        if self.gestures.state != ConnectionState::Available || self.newest.is_none() {
            self.gestures.status = Some(UNAVAILABLE.into());
            return Effect::None;
        }
        if self.gestures.commands.pending.len() >= CAPACITY {
            self.gestures.status = Some(FULL.into());
            return Effect::None;
        }
        let control = match &command {
            Command::Mute(duration) => Control::Mute(*duration),
            Command::Unmute => Control::Unmute,
            Command::Dismiss { .. } => Control::Dismiss,
            Command::Decide { decision, .. } => match decision {
                Decision::Decline => Control::Decline,
                Decision::ApproveOnce => Control::Approve,
                Decision::Respond(_) => Control::Respond,
            },
            Command::Sound(_) => return Effect::None,
        };
        let recipient = if control.global() {
            None
        } else {
            self.newest().and_then(Page::selected).map(Recipient::of)
        };
        Effect::Submit(Submission {
            command,
            pending: Pending { recipient, control },
        })
    }
}
