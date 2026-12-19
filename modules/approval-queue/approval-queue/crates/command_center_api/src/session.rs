use serde::{Deserialize, Deserializer, Serialize};

use crate::display_text::user_text;

/// What a session does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Activity {
    /// A turn runs.
    Active,
    /// No turn runs, and something that the session started still runs,
    /// such as a build or a wait for a CI run.
    Waiting,
    /// The turn ended with nothing in flight: the session needs its user.
    Idle,
    /// The session is open but its activity is unknown.
    Open,
}

impl Activity {
    /// The name of the activity, as a report writes it.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Active => "active",
            Self::Waiting => "waiting",
            Self::Idle => "idle",
            Self::Open => "open",
        }
    }
}

/// The state of one session, as the service stores it for the list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SessionState {
    pub user: String,
    /// True when the service compared the name with the sender of the
    /// report, which it can only for the owner of the queue.
    pub user_is_verified: bool,
    pub host: String,
    pub folder: String,
    pub pid: u32,
    pub activity: Activity,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "activity_id"
    )]
    pub activity_id: Option<String>,
    /// Seconds since the Unix epoch at which the session got the activity.
    pub since: u64,
    pub waits_for: Vec<String>,
    /// The `sent_at` of the report that gave the state.
    pub sent_at: u64,
}

impl SessionState {
    /// The name of the user on one line, after `?` when the service could
    /// not compare it with the sender of the report.
    #[must_use]
    pub fn user_text(&self) -> String {
        user_text(&self.user, self.user_is_verified)
    }
}

/// The state of a session with the ID of the session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedSession {
    pub session: String,
    pub state: SessionState,
}

pub fn activity_id<'de, D: Deserializer<'de>>(input: D) -> Result<Option<String>, D::Error> {
    let id = String::deserialize(input)?;
    if !is_hex_id(&id) {
        return Err(serde::de::Error::custom("Invalid activity ID"));
    }
    Ok(Some(id))
}

#[must_use]
pub fn is_hex_id(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}
