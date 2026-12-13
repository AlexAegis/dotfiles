//! Keyed, remotely-dismissible and locally-dismissible notifications.

use anyhow::Result;
use serde::{Deserialize, Serialize};

use crate::{
    display_text::user_text,
    request::VERSION,
    session_state::{MAX_SECONDS_AHEAD, latest_sent_at},
};

mod parse;
pub(crate) mod store;
pub(crate) mod view;

pub const MAX_BODY_BYTES: usize = 8_192;
pub const TOMBSTONE_TTL_SECS: u64 = 60;
pub const LOCAL_DISMISS_TTL_SECS: u64 = 86_400;
pub const MAX_TTL_SECS: u64 = 86_400;

/// Content shown for an active notification.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NotificationContent {
    pub host: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
}

/// How an active notification report specifies its lifetime.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportedLifetime {
    Process(u32),
    TtlSecs(u64),
}

/// What a notification report asks the service to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotificationAction {
    Active {
        content: NotificationContent,
        lifetime: ReportedLifetime,
    },
    Dismissed {
        pid: Option<u32>,
    },
}

/// One validated notification line from a hook, harness or script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationReport {
    pub user: String,
    pub id: String,
    pub sent_at: u64,
    pub action: NotificationAction,
}

impl NotificationReport {
    /// Parses one notification report line without its newline.
    pub fn parse(line: &str) -> Result<Self> {
        parse::parse_report(line)
    }

    #[must_use]
    pub fn pid(&self) -> Option<u32> {
        match self.action {
            NotificationAction::Active {
                lifetime: ReportedLifetime::Process(pid),
                ..
            } => Some(pid),
            NotificationAction::Active {
                lifetime: ReportedLifetime::TtlSecs(_),
                ..
            } => None,
            NotificationAction::Dismissed { pid } => pid,
        }
    }
}

/// How an active or locally-dismissed notification bounds its lifetime.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum NotificationLifetime {
    Process { pid: u32 },
    Until { set_at: u64, expires_at: u64 },
}

impl NotificationLifetime {
    #[must_use]
    pub fn from_reported(lifetime: ReportedLifetime, now: u64) -> Self {
        match lifetime {
            ReportedLifetime::Process(pid) => Self::Process { pid },
            ReportedLifetime::TtlSecs(ttl_secs) => Self::Until {
                set_at: now,
                expires_at: now.saturating_add(ttl_secs),
            },
        }
    }

    #[must_use]
    pub fn is_expired(self, now: u64, pid_alive: impl FnOnce(u32) -> bool) -> bool {
        match self {
            Self::Process { pid } => !pid_alive(pid),
            Self::Until { set_at, expires_at } => {
                now >= expires_at || set_at > now.saturating_add(MAX_SECONDS_AHEAD)
            }
        }
    }
}

/// Stored lifecycle state of one notification key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum NotificationStatus {
    Active {
        created_at: u64,
        created_at_millis: u64,
        incident_sent_at: u64,
        lifetime: NotificationLifetime,
        content: NotificationContent,
    },
    DismissedLocally {
        dismissed_at: u64,
        lifetime: NotificationLifetime,
    },
    DismissedRemotely {
        dismissed_at: u64,
    },
}

/// Persistent notification record stored in `notifications/<key>.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredNotification {
    pub version: u32,
    pub user: String,
    pub user_is_verified: bool,
    pub last_sent_at: u64,
    pub status: NotificationStatus,
}

/// Result of applying a remote report to an optional stored notification.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotificationChange {
    Store(Box<StoredNotification>),
    Keep,
}

/// Why a local dismissal of an active notification was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalDismissRefusal {
    IncidentChanged,
}

/// Journal-ready summary of what a notification report did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotificationOutcome {
    Active {
        user: String,
        user_is_verified: bool,
        host: String,
    },
    Dismissed {
        user: String,
        user_is_verified: bool,
    },
    Kept,
}

impl NotificationOutcome {
    #[must_use]
    pub fn of(stored: &StoredNotification) -> Self {
        match &stored.status {
            NotificationStatus::Active { content, .. } => Self::Active {
                user: stored.user.clone(),
                user_is_verified: stored.user_is_verified,
                host: content.host.clone(),
            },
            NotificationStatus::DismissedRemotely { .. } => Self::Dismissed {
                user: stored.user.clone(),
                user_is_verified: stored.user_is_verified,
            },
            NotificationStatus::DismissedLocally { .. } => Self::Kept,
        }
    }
}

/// Active notification fields exposed to the command center and tray.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveNotification {
    pub user: String,
    pub user_is_verified: bool,
    pub created_at: u64,
    pub created_at_millis: u64,
    pub incident_sent_at: u64,
    pub content: NotificationContent,
}

impl ActiveNotification {
    /// The name of the user on one line, after `?` when unverified.
    #[must_use]
    pub fn user_text(&self) -> String {
        user_text(&self.user, self.user_is_verified)
    }
}

/// Active notification paired with its storage key and sender-chosen ID.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedNotification {
    pub key: String,
    pub id: String,
    pub notification: ActiveNotification,
}

impl StoredNotification {
    #[must_use]
    pub fn is_active(&self) -> bool {
        matches!(self.status, NotificationStatus::Active { .. })
    }

    #[must_use]
    pub fn is_expired(&self, now: u64, pid_alive: impl FnOnce(u32) -> bool) -> bool {
        let future = now.saturating_add(MAX_SECONDS_AHEAD);
        match &self.status {
            NotificationStatus::Active { lifetime, .. } => lifetime.is_expired(now, pid_alive),
            NotificationStatus::DismissedLocally {
                dismissed_at,
                lifetime,
            } => {
                lifetime.is_expired(now, pid_alive)
                    || now >= dismissed_at.saturating_add(LOCAL_DISMISS_TTL_SECS)
                    || *dismissed_at > future
            }
            NotificationStatus::DismissedRemotely { dismissed_at } => {
                now >= dismissed_at.saturating_add(TOMBSTONE_TTL_SECS) || *dismissed_at > future
            }
        }
    }

    #[must_use]
    pub fn to_active(&self) -> Option<ActiveNotification> {
        let NotificationStatus::Active {
            created_at,
            created_at_millis,
            incident_sent_at,
            content,
            ..
        } = &self.status
        else {
            return None;
        };
        Some(ActiveNotification {
            user: self.user.clone(),
            user_is_verified: self.user_is_verified,
            created_at: *created_at,
            created_at_millis: *created_at_millis,
            incident_sent_at: *incident_sent_at,
            content: content.clone(),
        })
    }

    /// Computes the next stored state for a validated report whose `sent_at`
    /// is at or before `latest_sent_at(now)` and whose `before` is live.
    #[must_use]
    pub fn after_report(
        before: Option<&Self>,
        report: &NotificationReport,
        now_millis: u64,
        user_is_verified: bool,
    ) -> NotificationChange {
        let now = now_millis / 1000;
        let clock_stepped_back = |stored: &Self| stored.last_sent_at > latest_sent_at(now);
        if let Some(before) = before
            && report.sent_at < before.last_sent_at
            && !clock_stepped_back(before)
        {
            return NotificationChange::Keep;
        }
        let next_status = match (before, &report.action) {
            (None, NotificationAction::Active { content, lifetime }) => {
                NotificationStatus::Active {
                    created_at: now,
                    created_at_millis: now_millis,
                    incident_sent_at: report.sent_at,
                    lifetime: NotificationLifetime::from_reported(*lifetime, now),
                    content: content.clone(),
                }
            }
            (None, NotificationAction::Dismissed { .. }) => {
                NotificationStatus::DismissedRemotely { dismissed_at: now }
            }
            (Some(before), NotificationAction::Active { content, lifetime }) => {
                match &before.status {
                    NotificationStatus::Active {
                        created_at,
                        created_at_millis,
                        incident_sent_at,
                        ..
                    } => NotificationStatus::Active {
                        created_at: *created_at,
                        created_at_millis: *created_at_millis,
                        incident_sent_at: *incident_sent_at,
                        lifetime: NotificationLifetime::from_reported(*lifetime, now),
                        content: content.clone(),
                    },
                    NotificationStatus::DismissedLocally {
                        dismissed_at,
                        lifetime,
                    } => NotificationStatus::DismissedLocally {
                        dismissed_at: *dismissed_at,
                        lifetime: *lifetime,
                    },
                    NotificationStatus::DismissedRemotely { .. } => {
                        if report.sent_at <= before.last_sent_at && !clock_stepped_back(before) {
                            return NotificationChange::Keep;
                        }
                        NotificationStatus::Active {
                            created_at: now,
                            created_at_millis: now_millis,
                            incident_sent_at: report.sent_at,
                            lifetime: NotificationLifetime::from_reported(*lifetime, now),
                            content: content.clone(),
                        }
                    }
                }
            }
            (Some(before), NotificationAction::Dismissed { .. }) => match &before.status {
                NotificationStatus::Active { .. } | NotificationStatus::DismissedLocally { .. } => {
                    NotificationStatus::DismissedRemotely { dismissed_at: now }
                }
                NotificationStatus::DismissedRemotely { .. } => {
                    if report.sent_at <= before.last_sent_at && !clock_stepped_back(before) {
                        return NotificationChange::Keep;
                    }
                    NotificationStatus::DismissedRemotely { dismissed_at: now }
                }
            },
        };
        NotificationChange::Store(Box::new(Self {
            version: VERSION,
            user: report.user.clone(),
            user_is_verified,
            last_sent_at: report.sent_at,
            status: next_status,
        }))
    }

    /// Transitions an active record to locally dismissed only when
    /// `expected_incident_sent_at` matches the stored incident.
    pub fn after_local_dismiss(
        &self,
        expected_incident_sent_at: u64,
        now: u64,
    ) -> Result<Option<Self>, LocalDismissRefusal> {
        match &self.status {
            NotificationStatus::Active {
                incident_sent_at,
                lifetime,
                ..
            } if *incident_sent_at == expected_incident_sent_at => Ok(Some(Self {
                status: NotificationStatus::DismissedLocally {
                    dismissed_at: now,
                    lifetime: *lifetime,
                },
                ..self.clone()
            })),
            NotificationStatus::Active { .. } => Err(LocalDismissRefusal::IncidentChanged),
            NotificationStatus::DismissedLocally { .. }
            | NotificationStatus::DismissedRemotely { .. } => Ok(None),
        }
    }
}
