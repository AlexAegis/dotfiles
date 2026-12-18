use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::{
    display_text::user_text,
    judge_state::Judgment,
    request::{AnswerFormat, Request},
};

/// One waiting prompt, as the service stores it for the list.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    /// Seconds since the Unix epoch at which the service got the request.
    pub received: u64,
    pub user: String,
    /// True when the service compared the name with the sender of the
    /// request, which it can only for the owner of the queue.
    pub user_is_verified: bool,
    pub host: String,
    pub session: String,
    pub folder: String,
    pub mode: String,
    pub tool: String,
    /// The title that the request had.
    #[serde(default)]
    pub title: Option<String>,
    #[serde(skip)]
    pub title_pending: bool,
    pub input: Map<String, Value>,
    #[serde(default, skip_serializing_if = "AnswerFormat::is_joined")]
    pub answer_format: AnswerFormat,
    pub reason: Option<String>,
    pub list_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judge: Option<Judgment>,
}

impl Entry {
    pub(crate) fn review_is_advisory(&self) -> bool {
        self.host == "opencode"
    }

    #[must_use]
    pub fn of(request: Request, received: u64, user_is_verified: bool) -> Self {
        Self {
            received,
            user: request.user,
            user_is_verified,
            host: request.host,
            session: request.session,
            folder: request.folder,
            mode: request.mode,
            tool: request.tool,
            title: request.title,
            title_pending: false,
            input: request.input,
            answer_format: request.answer_format,
            reason: request.reason,
            list_only: request.list_only,
            judge: None,
        }
    }

    /// The name of the user on one line, after `?` when the service could not
    /// compare it with the sender of the request. The mark is first, so a
    /// short column keeps it.
    #[must_use]
    pub fn user_text(&self) -> String {
        user_text(&self.user, self.user_is_verified)
    }
}
