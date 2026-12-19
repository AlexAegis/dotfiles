#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnswerButton {
    Approve,
    Decline,
}

impl AnswerButton {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::Approve => "Approve",
            Self::Decline => "Decline",
        }
    }
}

/// Every interactive button shown in the command-center detail pane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaneButton {
    Approve,
    Decline,
    Dismiss,
}

impl From<AnswerButton> for PaneButton {
    fn from(button: AnswerButton) -> Self {
        match button {
            AnswerButton::Approve => Self::Approve,
            AnswerButton::Decline => Self::Decline,
        }
    }
}

impl PaneButton {
    #[must_use]
    pub fn as_answer(self) -> Option<AnswerButton> {
        match self {
            Self::Approve => Some(AnswerButton::Approve),
            Self::Decline => Some(AnswerButton::Decline),
            Self::Dismiss => None,
        }
    }
}
