use std::sync::Arc;

use crate::{
    display_text::user_text,
    question::Question,
    review::{DeclineDeadline, Judgment},
};

/// A prompt revision issued by one window. Clone the target from the displayed
/// prompt when a gesture starts. An ID alone can refer to a later revision.
///
/// Equality compares the ID and revision bytes. A revision can change and then
/// revert between updates. Use [`Target::same_issue`] to check continuity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Target {
    id: String,
    revision: Arc<[u8]>,
}

impl Target {
    #[must_use]
    pub fn new(id: String, revision: Vec<u8>) -> Self {
        Self {
            id,
            revision: revision.into(),
        }
    }

    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// True for clones of the same issued target. A fresh issue after an
    /// interruption or an observed revision change has a new allocation,
    /// even if the bytes match. Reconstructing the target loses this identity.
    #[must_use]
    pub fn same_issue(&self, other: &Self) -> bool {
        self.id == other.id && Arc::ptr_eq(&self.revision, &other.revision)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadStatus {
    Initial,
    Published,
    Degraded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Actions {
    pub approve_from: Option<u64>,
    pub decline: bool,
    pub deadline: Option<DeclineDeadline>,
}

impl Actions {
    #[must_use]
    pub fn can_approve(self, now_millis: u64) -> bool {
        self.approve_from.is_some_and(|at| now_millis >= at)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prompt {
    pub target: Target,
    pub details: PromptDetails,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    Permission,
    Question,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PromptDetails {
    pub received: u64,
    pub received_millis: u64,
    pub kind: EntryKind,
    pub user: String,
    pub user_is_verified: bool,
    pub host: String,
    pub session: String,
    pub folder: String,
    pub mode: String,
    pub tool: String,
    pub title: Option<String>,
    pub title_pending: bool,
    pub summary: String,
    pub fields: Vec<Field>,
    pub questions: Option<Vec<Question>>,
    pub reason: Option<String>,
    pub list_only: bool,
    pub judge: Option<Judgment>,
    pub read_status: ReadStatus,
    pub actions: Actions,
}

impl PromptDetails {
    #[must_use]
    pub fn user_text(&self) -> String {
        user_text(&self.user, self.user_is_verified)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    pub value: FieldValue,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FieldValue {
    Text(String),
    Command(String),
    File { path: String, content: String },
    Edit { before: String, after: String },
    Structured(String),
}
