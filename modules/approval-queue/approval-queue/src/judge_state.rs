use serde::{Deserialize, Serialize};

use crate::judge_lines::{GivenVerdict, JudgeLine, ServiceLine, Verdict};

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JudgeEvent {
    Line(JudgeLine),
    RefusedLine,
    WindowPassed,
    Slot,
    SlotWaitPassed,
    ReviewLimitPassed,
    DeadlineLinkWon,
    ApprovalLinkWon(GivenVerdict),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JudgeStep {
    pub state: JudgeState,
    pub line: Option<ServiceLine>,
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

    #[must_use]
    pub fn wants_title_call(&self) -> bool {
        match self {
            Self::NotJudged => true,
            Self::Judged(given) => given.verdict != Verdict::Dangerous,
            _ => false,
        }
    }

    #[must_use]
    pub fn next(&self, event: &JudgeEvent) -> Option<JudgeStep> {
        let (state, line) = match (self, event) {
            (Self::Waiting, JudgeEvent::Line(JudgeLine::Started)) => (
                Self::InReview {
                    judging: false,
                    messages: 0,
                },
                Some(ServiceLine::Accepted),
            ),
            (Self::Waiting, JudgeEvent::WindowPassed) => (Self::NoJudge, None),
            (
                Self::InReview {
                    judging: false,
                    messages,
                },
                JudgeEvent::Slot,
            ) => (
                Self::InReview {
                    judging: true,
                    messages: *messages,
                },
                Some(ServiceLine::Go),
            ),
            (Self::InReview { judging: false, .. }, JudgeEvent::SlotWaitPassed) => {
                (Self::NotJudged, Some(ServiceLine::Skip))
            }
            (Self::InReview { judging, messages }, JudgeEvent::Line(JudgeLine::Message)) => (
                Self::InReview {
                    judging: *judging,
                    messages: messages.saturating_add(1),
                },
                None,
            ),
            (Self::InReview { judging: true, .. }, JudgeEvent::ApprovalLinkWon(given))
                if given.verdict == Verdict::Safe =>
            {
                (Self::ApprovedByJudge(given.clone()), None)
            }
            (Self::InReview { .. }, JudgeEvent::Line(JudgeLine::Verdict(given)))
                if given.verdict != Verdict::Safe =>
            {
                (Self::Judged(given.clone()), None)
            }
            (
                Self::InReview { .. },
                JudgeEvent::Line(JudgeLine::Failed) | JudgeEvent::RefusedLine,
            )
            | (Self::InReview { judging: true, .. }, JudgeEvent::ReviewLimitPassed) => {
                (Self::NotJudged, None)
            }
            (Self::Judged(given), JudgeEvent::DeadlineLinkWon) => {
                (Self::DeclinedByJudge(given.clone()), None)
            }
            _ => return None,
        };
        Some(JudgeStep { state, line })
    }
}

impl Judgment {
    #[must_use]
    pub fn state_of(judgment: Option<&Self>) -> &JudgeState {
        judgment.map_or(&JudgeState::NoJudge, |judgment| &judgment.state)
    }
}
