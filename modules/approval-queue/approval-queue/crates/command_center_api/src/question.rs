use serde::Deserialize;

/// Longest message of an answer and longest answer to one question, in
/// characters.
pub const MAX_MESSAGE_CHARS: usize = 500;
/// The most questions that one prompt asks.
pub const MAX_QUESTIONS: usize = 4;

/// The most options of one question that a key of the list can pick.
pub const MAX_OPTIONS: usize = 9;

/// One question of a prompt.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Question {
    /// The text of the question, which also names its answer.
    pub question: String,
    #[serde(default)]
    pub header: String,
    #[serde(default)]
    pub options: Vec<Choice>,
    /// True when the answer can have more than one option.
    #[serde(default, rename = "multiSelect")]
    pub multi_select: bool,
}

/// One option of a question.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Choice {
    pub label: String,
    #[serde(default)]
    pub description: String,
}
