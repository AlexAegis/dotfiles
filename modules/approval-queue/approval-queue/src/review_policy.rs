use command_center_api::Actions;

use crate::{
    judge_deadlines::{DeadlinePolicy, DeclineDeadline, TimedDecline},
    judge_lines::{ServiceLine, Verdict},
    judge_state::{JudgeState, Judgment},
};

const APPROVAL_DELAY_MILLIS: u64 = 10_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ApprovalScope {
    Manual,
    ManualWhenListOpen,
    Once,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ReviewPolicy {
    pub approval: ApprovalScope,
    pub decline: TimedDecline,
    pub batch_rejection: bool,
    pub legacy_controls: bool,
}

impl ReviewPolicy {
    pub const MANUAL: Self = Self {
        approval: ApprovalScope::Manual,
        decline: TimedDecline::Never,
        batch_rejection: false,
        legacy_controls: false,
    };

    pub fn requires_open_list_to_judge(self) -> bool {
        self.approval == ApprovalScope::ManualWhenListOpen
    }

    pub fn go(self, token: Option<u128>) -> ServiceLine {
        if self.batch_rejection {
            ServiceLine::GoManualDecline(token)
        } else {
            token.map_or(ServiceLine::Go, ServiceLine::GoWithApproval)
        }
    }

    pub fn deadline(self, judgment: &Judgment) -> Option<DeclineDeadline> {
        if self.batch_rejection {
            return None;
        }
        DeclineDeadline::of(judgment, self.decline)
    }

    pub fn actions(self, judgment: Option<&Judgment>, list_only: bool) -> Actions {
        let (approve_from, decline) = match Judgment::state_of(judgment) {
            JudgeState::ApprovedByJudge(_) | JudgeState::DeclinedByJudge(_) => (None, false),
            _ if self.legacy_controls => (Some(0), true),
            JudgeState::Waiting => (None, false),
            JudgeState::InReview { .. } => (None, list_only),
            JudgeState::Judged(given) if given.verdict == Verdict::Dangerous => (
                judgment.map(|j| j.at.saturating_add(APPROVAL_DELAY_MILLIS)),
                true,
            ),
            JudgeState::NoJudge | JudgeState::NotJudged | JudgeState::Judged(_) => (Some(0), true),
        };
        Actions {
            approve_from,
            decline,
            deadline: judgment.and_then(|j| self.deadline(j)),
        }
    }
}
