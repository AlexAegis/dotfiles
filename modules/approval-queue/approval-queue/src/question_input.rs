//! The questions of a prompt that asks the owner, as the `AskUserQuestion`
//! tool of Claude Code sends them.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize, Serialize)]
#[serde(try_from = "String", rename_all = "lowercase")]
pub enum AnswerFormat {
    #[default]
    #[serde(skip)]
    Joined,
    Arrays,
}

impl TryFrom<String> for AnswerFormat {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        match value.as_str() {
            "arrays" => Ok(Self::Arrays),
            _ => Err("Unknown answer format"),
        }
    }
}

impl AnswerFormat {
    #[expect(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde passes the field by reference"
    )]
    pub(crate) fn is_joined(&self) -> bool {
        *self == Self::Joined
    }
}

pub use command_center_api::question::{MAX_MESSAGE_CHARS, MAX_OPTIONS, MAX_QUESTIONS, Question};

pub const QUESTION_TOOL: &str = "AskUserQuestion";

fn named_fields(question: &Value) -> bool {
    question.is_object()
        && question.get("options").is_none_or(|options| {
            options
                .as_array()
                .is_some_and(|choices| choices.iter().all(Value::is_object))
        })
}

fn named_questions<'a>(tool: &str, input: &'a Map<String, Value>) -> Option<&'a Value> {
    if tool != QUESTION_TOOL {
        return None;
    }
    let raw = input.get("questions")?;
    let fields = raw.as_array()?;
    if !(1..=MAX_QUESTIONS).contains(&fields.len()) || !fields.iter().all(named_fields) {
        return None;
    }
    Some(raw)
}

/// Read the original line to detect duplicate fields before a JSON map discards them.
pub(crate) fn array_questions(
    line: &str,
    tool: &str,
    input: &Map<String, Value>,
) -> Option<Vec<Question>> {
    #[derive(Deserialize)]
    struct QuestionRequest {
        input: QuestionInput,
    }
    #[derive(Deserialize)]
    struct QuestionInput {
        questions: Vec<Question>,
    }
    named_questions(tool, input)?;
    let request: QuestionRequest = serde_json::from_str(line).ok()?;
    validated(request.input.questions, AnswerFormat::Arrays)
}

pub(crate) fn questions_in(
    tool: &str,
    input: &Map<String, Value>,
    format: AnswerFormat,
) -> Option<Vec<Question>> {
    let raw = named_questions(tool, input)?;
    validated(Vec::deserialize(raw).ok()?, format)
}

fn validated(questions: Vec<Question>, format: AnswerFormat) -> Option<Vec<Question>> {
    let is_answerable = questions.iter().enumerate().all(|(index, question)| {
        !question.question.is_empty()
            && question.options.len() <= MAX_OPTIONS
            && (format == AnswerFormat::Joined || !question.question.chars().any(char::is_control))
            && question.options.iter().enumerate().all(|(i, option)| {
                !option.label.is_empty()
                    && !option.label.chars().any(char::is_control)
                    && (format == AnswerFormat::Joined
                        || question.options[..i]
                            .iter()
                            .all(|other| other.label != option.label))
            })
            && joined_length(question) <= MAX_MESSAGE_CHARS
            && questions[..index]
                .iter()
                .all(|earlier| earlier.question != question.question)
    });
    is_answerable.then_some(questions)
}

/// The length of the longest answer from the options of the question: one
/// label, or each label with a comma and a blank between two.
fn joined_length(question: &Question) -> usize {
    let lengths = question
        .options
        .iter()
        .map(|option| option.label.chars().count());
    if question.multi_select {
        lengths.sum::<usize>() + 2 * question.options.len().saturating_sub(1)
    } else {
        lengths.max().unwrap_or(0)
    }
}
