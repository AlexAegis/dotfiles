use crate::{
    clock_reading::ClockReading,
    judge_deadlines::DeclineDeadline,
    judge_lines::{GivenVerdict, JudgeLine, ServiceLine, Verdict},
    judge_state::{JudgeEvent, JudgeState, JudgeTransition, Judgment},
    review_policy::{ApprovalScope, ReviewPolicy},
};

const WINDOW_MILLIS: u64 = 2_000;
const SLOT_WAIT_MILLIS: u64 = 30_000;
const REVIEW_LIMIT_MILLIS: u64 = 125_000;

pub(crate) enum ReviewEffect {
    Advance(JudgeEvent),
    RequestSlot {
        offer_token: bool,
        require_open_list: bool,
    },
    Approve(GivenVerdict),
}

#[derive(Debug)]
pub(crate) struct ReviewEngine {
    policy: ReviewPolicy,
    pub judgment: Option<Judgment>,
    phase_started: u64,
    safe_approval: Option<u128>,
    title_requested: bool,
    decline_attempted: bool,
}

impl ReviewEngine {
    pub fn new(policy: ReviewPolicy, judgment: Option<Judgment>, added: u64) -> Self {
        Self {
            policy,
            judgment,
            phase_started: added,
            safe_approval: None,
            title_requested: false,
            decline_attempted: false,
        }
    }

    fn state(&self) -> &JudgeState {
        Judgment::state_of(self.judgment.as_ref())
    }

    pub fn approved(&self) -> bool {
        matches!(self.state(), JudgeState::ApprovedByJudge(_))
    }

    pub fn active(&self) -> bool {
        matches!(self.state(), JudgeState::InReview { judging: true, .. })
    }

    pub fn tick(&self, now: ClockReading) -> Option<ReviewEffect> {
        let elapsed = now.steady_millis.saturating_sub(self.phase_started);
        let event = match self.state() {
            JudgeState::Waiting if elapsed >= WINDOW_MILLIS => JudgeEvent::WindowPassed,
            JudgeState::InReview { judging: false, .. } if elapsed >= SLOT_WAIT_MILLIS => {
                JudgeEvent::SlotWaitPassed
            }
            JudgeState::InReview { judging: false, .. } => {
                return Some(ReviewEffect::RequestSlot {
                    offer_token: self.policy.approval == ApprovalScope::Once,
                    require_open_list: self.policy.requires_open_list_to_judge(),
                });
            }
            JudgeState::InReview { judging: true, .. } if elapsed >= REVIEW_LIMIT_MILLIS => {
                JudgeEvent::ReviewLimitPassed
            }
            _ => return None,
        };
        Some(ReviewEffect::Advance(event))
    }

    pub fn line(&self, line: Option<JudgeLine>, was_active: bool) -> ReviewEffect {
        let event = match line {
            Some(JudgeLine::Safe { given, token })
                if was_active
                    && self.active()
                    && self.safe_approval == Some(token)
                    && given.verdict == Verdict::Safe =>
            {
                return ReviewEffect::Approve(given);
            }
            Some(JudgeLine::Safe { .. }) | None => JudgeEvent::RefusedLine,
            Some(JudgeLine::Verdict(_) | JudgeLine::Message) if !was_active => {
                JudgeEvent::RefusedLine
            }
            Some(line) => JudgeEvent::Line(line),
        };
        ReviewEffect::Advance(event)
    }

    pub fn deadline(&self) -> Option<DeclineDeadline> {
        self.policy
            .deadline(self.judgment.as_ref()?)
            .filter(|_| !self.decline_attempted)
    }

    pub fn take_decline(&mut self, now: ClockReading) -> Option<(DeclineDeadline, &str)> {
        let deadline = self.deadline().filter(|d| now.wall_millis >= d.at)?;
        let JudgeState::Judged(given) = &self.judgment.as_ref()?.state else {
            return None;
        };
        self.decline_attempted = true;
        Some((deadline, &given.reason))
    }

    pub fn holds_back_no_list_grace(&self) -> bool {
        if self.policy.requires_open_list_to_judge() {
            return self.deadline().is_some();
        }
        !self.state().is_final() || self.deadline().is_some()
    }

    pub fn advance(
        &mut self,
        event: &JudgeEvent,
        now: ClockReading,
        token: Option<u128>,
        lines: &mut Vec<ServiceLine>,
    ) -> bool {
        let Some(step) = self.state().next(event) else {
            return false;
        };
        match step.line {
            Some(ServiceLine::Go) => {
                self.phase_started = now.steady_millis;
                self.safe_approval = token;
                lines.push(self.policy.go(token));
            }
            line => {
                if line == Some(ServiceLine::Accepted) {
                    self.phase_started = now.steady_millis;
                }
                lines.extend(line);
            }
        }
        if step.state.is_final() {
            self.safe_approval = None;
        }
        if !self.title_requested && step.state.wants_title_call() {
            self.title_requested = true;
            lines.push(ServiceLine::TitleCallWanted);
        }
        self.judgment = Some(Judgment {
            state: step.state,
            at: now.wall_millis,
        });
        true
    }
}
