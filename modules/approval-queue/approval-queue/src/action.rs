use std::time::Duration;

use command_center_api::{Command, Decision, Selection, Target};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Response {
    Allow {
        answers: Option<Vec<Selection>>,
        message: Option<String>,
    },
    Deny {
        message: Option<String>,
    },
}

impl Response {
    pub const ALLOW: Self = Self::Allow {
        answers: None,
        message: None,
    };

    #[must_use]
    pub fn command(self, target: Target) -> Command {
        let (decision, message) = match self {
            Self::Allow { answers, message } => (
                answers.map_or(Decision::ApproveOnce, Decision::Respond),
                message,
            ),
            Self::Deny { message } => (Decision::Decline, message),
        };
        Command::Decide {
            target,
            decision,
            message,
        }
    }
}

/// What the list does after a key press.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Answer {
        target: Target,
        answer: Response,
    },
    DismissNotification {
        key: String,
        incident_sent_at: u64,
    },
    /// No ping comes for this long.
    MutePings(Duration),
    UnmutePings,
    Quit,
}
