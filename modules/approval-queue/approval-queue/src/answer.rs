use std::{collections::BTreeMap, fmt, marker::PhantomData};

use anyhow::{Result, ensure};
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{self, MapAccess, Visitor},
};

pub use crate::question_input::{MAX_MESSAGE_CHARS, MAX_QUESTIONS};
use crate::{
    entry::Entry,
    question::{MAX_OPTIONS, questions_of},
    request::AnswerFormat,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Answers {
    Joined(#[serde(deserialize_with = "unique_answers")] BTreeMap<String, String>),
    Arrays(#[serde(deserialize_with = "unique_answers")] BTreeMap<String, Vec<String>>),
}

fn unique_answers<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<BTreeMap<String, T>, D::Error> {
    struct UniqueAnswers<T>(PhantomData<T>);
    impl<'de, T: Deserialize<'de>> Visitor<'de> for UniqueAnswers<T> {
        type Value = BTreeMap<String, T>;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("one answer per question")
        }

        fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
            let mut answers = BTreeMap::new();
            while let Some((question, answer)) = map.next_entry()? {
                if answers.insert(question, answer).is_some() {
                    return Err(de::Error::custom("Duplicate question"));
                }
            }
            Ok(answers)
        }
    }
    deserializer.deserialize_map(UniqueAnswers(PhantomData))
}

impl Answers {
    fn check(&self) -> Result<()> {
        let count = match self {
            Self::Joined(values) => values.len(),
            Self::Arrays(values) => values.len(),
        };
        ensure!(
            (1..=MAX_QUESTIONS).contains(&count),
            "Answers for {count} questions, not for 1 to {MAX_QUESTIONS}"
        );
        match self {
            Self::Joined(values) => values.values().try_for_each(|value| check_text(value)),
            Self::Arrays(values) => values.values().try_for_each(|parts| {
                ensure!(
                    parts.len() <= MAX_OPTIONS + 1 && parts.iter().all(|part| !part.is_empty()),
                    "Invalid selection"
                );
                check_text(&parts.join(", "))
            }),
        }
    }
}

fn check_text(answer: &str) -> Result<()> {
    ensure!(
        !answer.chars().any(char::is_control),
        "Answer contains a control character"
    );
    ensure!(
        (1..=MAX_MESSAGE_CHARS).contains(&answer.chars().count()),
        "Answer is empty or longer than {MAX_MESSAGE_CHARS} characters"
    );
    Ok(())
}

/// The owner's answer to one prompt. Its JSON form is the answer file of the
/// list and the reply line to the hook.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "behavior", rename_all = "lowercase", deny_unknown_fields)]
pub enum Answer {
    Allow {
        /// For a prompt that asks questions: the answer to each question, by
        /// the text of the question.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        answers: Option<Answers>,
        /// What the owner tells the agent with the approval.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
    Deny {
        /// What the agent reads as the result of the denied call.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        message: Option<String>,
    },
}

impl Answer {
    /// The answer that allows a call as it is.
    pub const ALLOW: Self = Self::Allow {
        answers: None,
        message: None,
    };

    /// Refuses a message or answers that do not fit one reply line.
    pub fn check(&self) -> Result<()> {
        let (Self::Allow { message, .. } | Self::Deny { message }) = self;
        if let Some(message) = message {
            ensure!(
                !message.chars().any(char::is_control),
                "Message contains a control character"
            );
            ensure!(
                message.chars().count() <= MAX_MESSAGE_CHARS,
                "Message longer than {MAX_MESSAGE_CHARS} characters"
            );
        }
        if let Self::Allow {
            answers: Some(answers),
            ..
        } = self
        {
            answers.check()?;
        }
        Ok(())
    }

    pub(crate) fn check_for(&self, entry: &Entry) -> Result<()> {
        let Self::Allow { answers, .. } = self else {
            return Ok(());
        };
        let questions = questions_of(entry);
        let valid = match (entry.answer_format, answers, questions) {
            (AnswerFormat::Arrays, Some(Answers::Arrays(values)), Some(questions)) => {
                values.len() == questions.len()
                    && questions.iter().all(|question| {
                        values
                            .get(&question.question)
                            .is_some_and(|parts| question_accepts(question, parts))
                    })
            }
            (AnswerFormat::Joined, Some(Answers::Joined(values)), Some(questions)) => {
                values.len() == questions.len()
                    && questions.iter().all(|q| values.contains_key(&q.question))
            }
            (AnswerFormat::Joined, None, None) => true,
            _ => false,
        };
        ensure!(valid, "Answers do not match the request");
        Ok(())
    }
}

fn question_accepts(question: &command_center_api::question::Question, values: &[String]) -> bool {
    let Some((_, marked)) = values.split_last() else {
        return false;
    };
    let mut options = question.options.iter();
    (question.multi_select || marked.is_empty())
        && marked
            .iter()
            .all(|label| options.any(|option| option.label == *label))
}
