use std::{fs::File, io::Read};

use anyhow::{Context, Result};

use crate::{
    answer::Answer,
    clock_reading::ClockReading,
    entry::Entry,
    judge_deadlines::{DeclineDeadline, judge_decline},
    judge_lines::{GivenVerdict, JudgeLine, ServiceLine, Verdict},
    judge_slots::JudgeSlot,
    judge_state::{JudgeEvent, JudgeState, Judgment},
    log_text,
    queue_folder::{AnswerExists, QueueFolder},
};

pub const WINDOW_MILLIS: u64 = 2_000;
pub const SLOT_WAIT_MILLIS: u64 = 30_000;
pub const REVIEW_LIMIT_MILLIS: u64 = 125_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkedAnswer {
    OfJudge(Answer),
    OfOwner(Answer),
}

#[derive(Debug)]
pub struct JudgeReview<'a> {
    queue: &'a QueueFolder,
    id: String,
    decline_mode: Option<String>,
    judgment: Option<Judgment>,
    is_judgment_stored: bool,
    added_at: u64,
    accepted_at: u64,
    go_at: u64,
    slot: Option<JudgeSlot>,
    safe_approval: Option<u128>,
    is_title_call_wanted: bool,
}

impl<'a> JudgeReview<'a> {
    #[must_use]
    pub fn of(queue: &'a QueueFolder, id: &str, entry: &Entry, added_steady_millis: u64) -> Self {
        Self {
            queue,
            id: id.to_owned(),
            decline_mode: (!entry.review_is_advisory()).then(|| entry.mode.clone()),
            judgment: entry.judge.clone(),
            is_judgment_stored: true,
            added_at: added_steady_millis,
            accepted_at: added_steady_millis,
            go_at: added_steady_millis,
            slot: None,
            safe_approval: approval_token(entry),
            is_title_call_wanted: false,
        }
    }

    #[must_use]
    pub fn holds_slot(&self) -> bool {
        self.slot.is_some()
    }

    pub fn take_line(&mut self, line: Option<JudgeLine>, now: ClockReading) -> Vec<ServiceLine> {
        let was_judging = self.holds_slot();
        let mut lines = self.tick(now);
        let event = match line {
            Some(JudgeLine::Safe { given, token }) => {
                if was_judging
                    && self.holds_slot()
                    && self.safe_approval == Some(token)
                    && given.verdict == Verdict::Safe
                {
                    let Some(event) = self.try_approval(given) else {
                        return lines;
                    };
                    event
                } else {
                    JudgeEvent::RefusedLine
                }
            }
            Some(line) => JudgeEvent::Line(line),
            None => JudgeEvent::RefusedLine,
        };
        self.apply(&event, now, &mut lines);
        lines
    }

    fn try_approval(&self, mut given: GivenVerdict) -> Option<JudgeEvent> {
        match self.queue.answer(&self.id, &Answer::ALLOW) {
            Ok(()) => Some(JudgeEvent::ApprovalLinkWon(given)),
            Err(error) if error.is::<AnswerExists>() => None,
            Err(error) => {
                eprintln!("{}", log_text::failed(&error));
                given.verdict = Verdict::Capped;
                Some(JudgeEvent::Line(JudgeLine::Verdict(given)))
            }
        }
    }

    #[must_use]
    pub fn approved(&self) -> bool {
        matches!(
            Judgment::state_of(self.judgment.as_ref()),
            JudgeState::ApprovedByJudge(_)
        )
    }

    pub fn tick(&mut self, now: ClockReading) -> Vec<ServiceLine> {
        let _ = self.store_judgment();
        let mut lines = Vec::new();
        let steady = now.steady_millis;
        let Some(state) = self
            .judgment
            .as_ref()
            .map(|judgment| judgment.state.clone())
        else {
            return lines;
        };
        match state {
            JudgeState::Waiting if steady >= self.added_at.saturating_add(WINDOW_MILLIS) => {
                self.apply(&JudgeEvent::WindowPassed, now, &mut lines);
            }
            JudgeState::InReview { judging: false, .. } => {
                if let Some(slot) = self.queue.take_judge_slot() {
                    self.slot = Some(slot);
                    self.apply(&JudgeEvent::Slot, now, &mut lines);
                } else if steady >= self.accepted_at.saturating_add(SLOT_WAIT_MILLIS) {
                    self.apply(&JudgeEvent::SlotWaitPassed, now, &mut lines);
                }
            }
            JudgeState::InReview { judging: true, .. }
                if steady >= self.go_at.saturating_add(REVIEW_LIMIT_MILLIS) =>
            {
                self.apply(&JudgeEvent::ReviewLimitPassed, now, &mut lines);
            }
            _ => {}
        }
        lines
    }

    #[must_use]
    pub fn deadline(&self) -> Option<DeclineDeadline> {
        DeclineDeadline::of(self.judgment.as_ref()?, self.decline_mode.as_deref()?)
    }

    #[must_use]
    pub fn holds_back_no_list_grace(&self) -> bool {
        self.judgment
            .as_ref()
            .is_some_and(|judgment| !judgment.state.is_final())
            || self.deadline().is_some()
    }

    pub fn decline_at_deadline(&mut self, now: ClockReading) -> Result<Option<LinkedAnswer>> {
        if self
            .deadline()
            .is_none_or(|deadline| now.wall_millis < deadline.at)
        {
            return Ok(None);
        }
        let Some(JudgeState::Judged(given)) =
            self.judgment.as_ref().map(|judgment| &judgment.state)
        else {
            return Ok(None);
        };
        let linked = link_decline(self.queue, &self.id, &given.reason)?;
        if matches!(linked, LinkedAnswer::OfJudge(_)) {
            self.apply(&JudgeEvent::DeadlineLinkWon, now, &mut Vec::new());
        }
        Ok(Some(linked))
    }

    #[must_use]
    pub fn is_judgment_stored_after_retry(&mut self) -> bool {
        let _ = self.store_judgment();
        self.is_judgment_stored
    }

    fn store_judgment(&mut self) -> Result<()> {
        if let (false, Some(judgment)) = (self.is_judgment_stored, &self.judgment) {
            self.queue.set_judgment(&self.id, judgment)?;
            self.is_judgment_stored = true;
        }
        Ok(())
    }

    fn apply(&mut self, event: &JudgeEvent, now: ClockReading, lines: &mut Vec<ServiceLine>) {
        let Some(step) = self
            .judgment
            .as_ref()
            .and_then(|judgment| judgment.state.next(event))
        else {
            return;
        };
        let mut line = step.line;
        match line {
            Some(ServiceLine::Accepted) => self.accepted_at = now.steady_millis,
            Some(ServiceLine::Go) => {
                self.go_at = now.steady_millis;
                if self.decline_mode.is_none() {
                    line = Some(ServiceLine::GoAdvisory);
                } else if let Some(token) = self.safe_approval {
                    line = Some(ServiceLine::GoWithApproval(token));
                }
            }
            _ => {}
        }
        if step.state.is_final() {
            self.slot = None;
            self.safe_approval = None;
        }
        lines.extend(line);
        if !self.is_title_call_wanted && step.state.wants_title_call() {
            self.is_title_call_wanted = true;
            lines.push(ServiceLine::TitleCallWanted);
        }
        self.judgment = Some(Judgment {
            state: step.state,
            at: now.wall_millis,
        });
        self.is_judgment_stored = false;
        if let Err(error) = self.store_judgment() {
            eprintln!("{}", log_text::failed(&error));
        }
    }
}

fn approval_token(entry: &Entry) -> Option<u128> {
    if entry.host != "claude-code"
        || entry.tool != "Bash"
        || entry.mode != "auto"
        || entry.input.get("command")?.as_str()?.trim().is_empty()
    {
        return None;
    }
    let mut bytes = [0; 16];
    File::open("/dev/urandom")
        .ok()?
        .read_exact(&mut bytes)
        .ok()?;
    Some(u128::from_be_bytes(bytes))
}

pub fn link_decline(queue: &QueueFolder, id: &str, reason: &str) -> Result<LinkedAnswer> {
    let decline = judge_decline(reason);
    match queue.answer(id, &decline) {
        Ok(()) => Ok(LinkedAnswer::OfJudge(decline)),
        Err(error) if error.downcast_ref::<AnswerExists>().is_some() => queue
            .answer_for(id)?
            .map(LinkedAnswer::OfOwner)
            .context("Answer of the owner left before the service read it"),
        Err(error) => Err(error),
    }
}
