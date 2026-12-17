use std::time::{SystemTime, UNIX_EPOCH};

use crate::{
    answer::Answer,
    judge_lines::Verdict,
    judge_state::{JudgeState, Judgment},
};

pub const DANGEROUS_DECLINE_MILLIS: u64 = 12_500;
pub const SUSPICIOUS_DECLINE_MILLIS: u64 = 65_000;
pub const SUSPICIOUS_FILL_FROM_MILLIS: u64 = 60_000;
pub const AUTO_MODES: [&str; 2] = ["auto", "bypassPermissions"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeclineDeadline {
    pub fill_from: u64,
    pub at: u64,
}

impl DeclineDeadline {
    #[must_use]
    pub fn of(judgment: &Judgment, mode: &str) -> Option<Self> {
        let JudgeState::Judged(given) = &judgment.state else {
            return None;
        };
        let (fill_from, at) = match given.verdict {
            Verdict::Dangerous => (0, DANGEROUS_DECLINE_MILLIS),
            Verdict::Suspicious if AUTO_MODES.contains(&mode) => {
                (SUSPICIOUS_FILL_FROM_MILLIS, SUSPICIOUS_DECLINE_MILLIS)
            }
            Verdict::Suspicious | Verdict::Capped | Verdict::Safe => return None,
        };
        Some(Self {
            fill_from: judgment.at.saturating_add(fill_from),
            at: judgment.at.saturating_add(at),
        })
    }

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

#[must_use]
pub fn millis_of(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |since| {
        u64::try_from(since.as_millis()).unwrap_or(u64::MAX)
    })
}

#[must_use]
pub fn system_millis() -> u64 {
    millis_of(SystemTime::now())
}
