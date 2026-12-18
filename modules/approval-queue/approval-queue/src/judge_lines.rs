use std::{collections::HashMap, sync::LazyLock};

use anyhow::{Context, Result, ensure};
use regex_automata::meta::Regex;
use serde::{Deserialize, Serialize, de::IgnoredAny};
use serde_json::{Value, json};

pub const MAX_REASON_CHARS: usize = 200;
pub const MAX_SUMMARY_CHARS: usize = 400;

static FORMAT_OR_CONTROL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"[\p{Cc}\p{Cf}]").expect("the class of two general categories compiles")
});

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    Safe,
    Capped,
    Suspicious,
    Dangerous,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GivenVerdict {
    pub verdict: Verdict,
    pub reason: String,
    pub summary: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JudgeLine {
    Started,
    Message,
    Verdict(GivenVerdict),
    Safe { given: GivenVerdict, token: u128 },
    Failed,
}

#[derive(Deserialize)]
#[serde(tag = "judge", rename_all = "snake_case", deny_unknown_fields)]
enum JudgeLineForm {
    Started {},
    Message {},
    Verdict {
        verdict: Verdict,
        reason: String,
        summary: String,
        #[serde(default)]
        safe_approval: Option<String>,
    },
    Failed {},
}

impl JudgeLine {
    pub fn parse(line: &str) -> Result<Self> {
        let form: JudgeLineForm =
            serde_json::from_str(line).context("Judge line has another form")?;
        Ok(match form {
            JudgeLineForm::Started {} => Self::Started,
            JudgeLineForm::Message {} => Self::Message,
            JudgeLineForm::Failed {} => Self::Failed,
            JudgeLineForm::Verdict {
                verdict,
                reason,
                summary,
                safe_approval,
            } => {
                check_text("reason", &reason, MAX_REASON_CHARS)?;
                check_text("summary", &summary, MAX_SUMMARY_CHARS)?;
                let given = GivenVerdict {
                    verdict,
                    reason,
                    summary,
                };
                if verdict == Verdict::Safe {
                    let text = safe_approval.context("Missing approval token")?;
                    ensure!(
                        text.len() == 32
                            && text
                                .bytes()
                                .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase()),
                        "Invalid approval token"
                    );
                    Self::Safe {
                        given,
                        token: u128::from_str_radix(&text, 16)?,
                    }
                } else {
                    ensure!(safe_approval.is_none(), "Unexpected approval token");
                    Self::Verdict(given)
                }
            }
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(tag = "title_call", rename_all = "snake_case", deny_unknown_fields)]
pub enum TitleCall {
    Pending {},
    Failed {},
}

impl TitleCall {
    pub fn parse(line: &str) -> Result<Self> {
        serde_json::from_str(line).context("Title call line has another form")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HookLine {
    Judge(Option<JudgeLine>),
    TitleCall(TitleCall),
    Other,
}

impl HookLine {
    #[must_use]
    #[expect(
        clippy::zero_sized_map_values,
        reason = "only the keys of the line tell its kind"
    )]
    pub fn of(line: &str) -> Self {
        let Ok(object) = serde_json::from_str::<HashMap<String, IgnoredAny>>(line) else {
            return Self::Other;
        };
        if object.contains_key("judge") {
            return Self::Judge(JudgeLine::parse(line).ok());
        }
        match TitleCall::parse(line) {
            Ok(call) if object.contains_key("title_call") => Self::TitleCall(call),
            _ => Self::Other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceLine {
    Accepted,
    Go,
    GoAdvisory,
    GoWithApproval(u128),
    Approved,
    Skip,
    AutoAnswer,
    TitleCallWanted,
}

impl ServiceLine {
    #[must_use]
    pub fn json(self) -> Value {
        match self {
            Self::Accepted => json!({ "judge": "accepted" }),
            Self::Go => json!({ "judge": "go" }),
            Self::GoAdvisory => json!({ "judge": "go", "manual_decline": true }),
            Self::GoWithApproval(token) => {
                json!({ "judge": "go", "safe_approval":format!("{token:032x}") })
            }
            Self::Approved => json!({ "judge":"approved" }),
            Self::Skip => json!({ "judge": "skip" }),
            Self::AutoAnswer => json!({ "judge": "auto_answer" }),
            Self::TitleCallWanted => json!({ "title_call": "wanted" }),
        }
    }
}

#[must_use]
pub fn has_format_or_control_character(text: &str) -> bool {
    FORMAT_OR_CONTROL.is_match(text)
}

fn check_text(name: &str, text: &str, limit: usize) -> Result<()> {
    ensure!(
        !has_format_or_control_character(text),
        "Judge field {name} has a control or format character"
    );
    ensure!(
        text.chars().count() <= limit,
        "Judge field {name} is longer than {limit} characters"
    );
    Ok(())
}
