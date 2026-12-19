use command_center_api::EntryKind;

pub use crate::question_input::{MAX_OPTIONS, QUESTION_TOOL, Question};
use crate::{entry::Entry, question_input::questions_in};

#[must_use]
pub fn kind_of(tool: &str) -> EntryKind {
    if tool == QUESTION_TOOL {
        EntryKind::Question
    } else {
        EntryKind::Permission
    }
}

/// The questions the list can answer. Other tools and unreadable legacy
/// questions appear as ordinary prompts. Array requests require valid
/// questions before they enter the queue.
#[must_use]
pub fn questions_of(entry: &Entry) -> Option<Vec<Question>> {
    questions_in(&entry.tool, &entry.input, entry.answer_format)
}
