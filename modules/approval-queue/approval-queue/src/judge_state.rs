use crate::judge_lines::{GivenVerdict, JudgeLine, ServiceLine, Verdict};

pub use command_center_api::review::{JudgeState, Judgment};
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

pub trait JudgeTransition {
    fn wants_title_call(&self) -> bool;
    fn next(&self, event: &JudgeEvent) -> Option<JudgeStep>;
}
impl JudgeTransition for JudgeState {
    fn wants_title_call(&self) -> bool {
        match self {
            Self::NotJudged => true,
            Self::Judged(given) => given.verdict != Verdict::Dangerous,
            _ => false,
        }
    }

    fn next(&self, event: &JudgeEvent) -> Option<JudgeStep> {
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
            (
                Self::InReview {
                    judging: true,
                    messages,
                },
                JudgeEvent::Line(JudgeLine::Message),
            ) => (
                Self::InReview {
                    judging: true,
                    messages: messages.saturating_add(1),
                },
                None,
            ),
            (Self::InReview { judging: true, .. }, JudgeEvent::ApprovalLinkWon(given))
                if given.verdict == Verdict::Safe =>
            {
                (Self::ApprovedByJudge(given.clone()), None)
            }
            (Self::InReview { judging: true, .. }, JudgeEvent::Line(JudgeLine::Verdict(given)))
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
