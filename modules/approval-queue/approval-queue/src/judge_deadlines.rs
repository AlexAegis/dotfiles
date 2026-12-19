use std::time::SystemTime;

use crate::{
    answer::Answer,
    judge_lines::Verdict,
    judge_state::{JudgeState, Judgment},
};

pub const DANGEROUS_DECLINE_MILLIS: u64 = 12_500;
pub const SUSPICIOUS_DECLINE_MILLIS: u64 = 65_000;
pub const SUSPICIOUS_FILL_FROM_MILLIS: u64 = 60_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TimedDecline {
    Never,
    Dangerous,
    DangerousOrSuspicious,
}

pub use command_center_api::review::DeclineDeadline;
pub trait DeadlinePolicy: Sized {
    fn of(judgment: &Judgment, policy: TimedDecline) -> Option<Self>;
}
impl DeadlinePolicy for DeclineDeadline {
    fn of(judgment: &Judgment, policy: TimedDecline) -> Option<Self> {
        if policy == TimedDecline::Never {
            return None;
        }
        let JudgeState::Judged(given) = &judgment.state else {
            return None;
        };
        let (fill_from, at) = match given.verdict {
            Verdict::Dangerous => (0, DANGEROUS_DECLINE_MILLIS),
            Verdict::Suspicious if policy == TimedDecline::DangerousOrSuspicious => {
                (SUSPICIOUS_FILL_FROM_MILLIS, SUSPICIOUS_DECLINE_MILLIS)
            }
            Verdict::Suspicious | Verdict::Capped | Verdict::Safe => return None,
        };
        Some(Self {
            fill_from: judgment.at.saturating_add(fill_from),
            at: judgment.at.saturating_add(at),
        })
    }
}

#[must_use]
pub fn judge_decline(reason: &str) -> Answer {
    let message = if reason.is_empty() {
        "The judge declined".to_owned()
    } else {
        format!("The judge declined: {reason}")
    };
    Answer::Deny {
        message: Some(message),
    }
}

pub use command_center_api::review::millis_of;
#[must_use]
pub fn system_millis() -> u64 {
    millis_of(SystemTime::now())
}
