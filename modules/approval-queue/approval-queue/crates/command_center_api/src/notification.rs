use serde::{Deserialize, Serialize};

use crate::display_text::user_text;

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
