use serde::{Deserialize, Serialize};

use std::time::{SystemTime, UNIX_EPOCH};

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum JudgeState {
    Waiting,
    #[serde(rename = "none")]
    NoJudge,
    InReview {
        judging: bool,
        messages: u32,
    },
    Judged(GivenVerdict),
    NotJudged,
    DeclinedByJudge(GivenVerdict),
    ApprovedByJudge(GivenVerdict),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Judgment {
    #[serde(flatten)]
    pub state: JudgeState,
    pub at: u64,
}

impl JudgeState {
    #[must_use]
    pub fn is_final(&self) -> bool {
        matches!(
            self,
            Self::NoJudge
                | Self::Judged(_)
                | Self::NotJudged
                | Self::DeclinedByJudge(_)
                | Self::ApprovedByJudge(_)
        )
    }
}

impl Judgment {
    #[must_use]
    pub fn state_of(judgment: Option<&Self>) -> &JudgeState {
        judgment.map_or(&JudgeState::NoJudge, |judgment| &judgment.state)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeclineDeadline {
    pub fill_from: u64,
    pub at: u64,
}

impl DeclineDeadline {
    #[must_use]
    pub fn filled_per_mille(self, now: u64) -> Option<u16> {
        if now < self.fill_from || now >= self.at {
            return None;
        }
        let filled = (now - self.fill_from) * 1000 / (self.at - self.fill_from);
        u16::try_from(filled).ok()
    }
}

#[must_use]
pub fn millis_of(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |since| {
        u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
    })
}
