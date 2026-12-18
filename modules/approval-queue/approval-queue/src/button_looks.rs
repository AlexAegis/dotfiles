use crate::{
    buttons::AnswerButton,
    entry::Entry,
    judge_deadlines::DeclineDeadline,
    judge_lines::Verdict,
    judge_state::{JudgeState, Judgment},
};

pub const DANGEROUS_APPROVE_GREY_MILLIS: u64 = 10_000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ButtonLook {
    #[default]
    Active,
    Grey,
    Filling(u16),
}

impl ButtonLook {
    #[must_use]
    pub fn takes_press(self) -> bool {
        self != Self::Grey
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ButtonLooks {
    pub approve: ButtonLook,
    pub decline: ButtonLook,
}

impl ButtonLooks {
    pub(crate) const GREY: Self = Self {
        approve: ButtonLook::Grey,
        decline: ButtonLook::Grey,
    };

    #[must_use]
    pub fn of(entry: &Entry, now: u64) -> Self {
        let Some(judgment) = &entry.judge else {
            return Self::default();
        };
        match &judgment.state {
            JudgeState::NoJudge | JudgeState::NotJudged => Self::default(),
            JudgeState::DeclinedByJudge(_) | JudgeState::ApprovedByJudge(_) => Self::GREY,
            _ if entry.review_is_advisory() => Self::default(),
            JudgeState::Waiting => Self::GREY,
            JudgeState::InReview { .. } => Self {
                decline: if entry.list_only {
                    ButtonLook::Active
                } else {
                    ButtonLook::Grey
                },
                ..Self::GREY
            },
            JudgeState::Judged(given) => Self {
                approve: if given.verdict == Verdict::Dangerous
                    && now < judgment.at.saturating_add(DANGEROUS_APPROVE_GREY_MILLIS)
                {
                    ButtonLook::Grey
                } else {
                    ButtonLook::Active
                },
                decline: decline_look(judgment, &entry.mode, now),
            },
        }
    }

    #[must_use]
    pub fn of_button(self, button: AnswerButton) -> ButtonLook {
        match button {
            AnswerButton::Approve => self.approve,
            AnswerButton::Decline => self.decline,
        }
    }

    #[must_use]
    pub fn fills(self) -> bool {
        matches!(self.decline, ButtonLook::Filling(_))
    }
}

fn decline_look(judgment: &Judgment, mode: &str, now: u64) -> ButtonLook {
    DeclineDeadline::of(judgment, mode)
        .and_then(|deadline| deadline.filled_per_mille(now))
        .map_or(ButtonLook::Active, ButtonLook::Filling)
}
