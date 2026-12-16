use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Deserializer};
use serde_json::{Map, Value};

pub use crate::question_input::AnswerFormat;
use crate::question_input::array_questions;

/// Longest request line, the newline included.
pub const MAX_REQUEST_BYTES: usize = 65_536;
pub const VERSION: u32 = 1;
/// Longest title of a request, in characters.
pub const MAX_TITLE_CHARACTERS: usize = 144;

/// One permission prompt of a harness session, as the hook of the harness
/// sends it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Request {
    pub version: u32,
    /// The harness, such as `claude-code`.
    pub host: String,
    /// The user that the hook runs as. The service compares it with the sender.
    pub user: String,
    pub session: String,
    /// The working folder of the session.
    pub folder: String,
    /// The permission mode of the session.
    pub mode: String,
    pub tool: String,
    /// What the call is for, in one line that the sender wrote. A request
    /// may leave it out.
    #[serde(default)]
    pub title: Option<String>,
    pub input: Map<String, Value>,
    #[serde(default)]
    pub answer_format: AnswerFormat,
    /// Why a guard hook asked, or `null`.
    #[serde(deserialize_with = "required_or_null")]
    pub reason: Option<String>,
    /// True when the terminal of the session shows the prompt only after the
    /// hook ends, so only the list can answer it while it waits here.
    pub list_only: bool,
}

/// A field with its own reader has no default, so a request without the key
/// is refused.
fn required_or_null<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    Option::deserialize(deserializer)
}

impl Request {
    /// Parses one request line without its newline.
    pub fn parse(line: &str) -> Result<Self> {
        ensure!(
            line.trim_start().starts_with('{'),
            "Request has another form"
        );
        let request: Self = serde_json::from_str(line).context("Request has another form")?;
        ensure!(
            request.version == VERSION,
            "Request version {} is not {VERSION}",
            request.version
        );
        for (name, value, limit) in [
            ("host", &request.host, 32),
            ("user", &request.user, 64),
            ("session", &request.session, 128),
            ("folder", &request.folder, 4096),
            ("mode", &request.mode, 32),
            ("tool", &request.tool, 256),
        ] {
            ensure!(!value.is_empty(), "Request field {name} is empty");
            ensure!(
                value.len() <= limit,
                "Request field {name} is longer than {limit} bytes"
            );
        }
        if let Some(title) = &request.title {
            check_title(title)?;
        }
        ensure!(
            is_account_name(&request.user),
            "Request field user is no account name"
        );
        if request.answer_format == AnswerFormat::Arrays {
            ensure!(
                array_questions(line, &request.tool, &request.input).is_some(),
                "Array answers require valid questions"
            );
        }
        Ok(request)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TitleUpdate {
    pub title: String,
    #[serde(default, rename = "risk")]
    _risk_of_older_hook: Option<Value>,
}

impl TitleUpdate {
    /// Parses one update line without its newline.
    pub fn parse(line: &str) -> Result<Self> {
        let update: Self = serde_json::from_str(line).context("Update has another form")?;
        check_title(&update.title)?;
        Ok(update)
    }
}

/// Refuses a title that is no line of text of at most
/// `MAX_TITLE_CHARACTERS` characters.
pub fn check_title(title: &str) -> Result<()> {
    ensure!(!title.is_empty(), "Request field title is empty");
    ensure!(
        title.chars().count() <= MAX_TITLE_CHARACTERS,
        "Request field title is longer than {MAX_TITLE_CHARACTERS} characters"
    );
    ensure!(
        !title.chars().any(char::is_control),
        "Request field title has a control character"
    );
    Ok(())
}

/// The form of a Linux account name. A name in this form cannot only look
/// like another name through spaces or characters of other scripts.
pub(crate) fn is_account_name(text: &str) -> bool {
    let mut bytes = text.bytes();
    bytes
        .next()
        .is_some_and(|first| first.is_ascii_lowercase() || first == b'_')
        && bytes.all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || byte == b'_' || byte == b'-'
        })
}
