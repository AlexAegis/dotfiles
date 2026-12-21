use std::{cell::Cell, fs::File, io::Read};

use anyhow::{Context, Result, bail, ensure};

use super::review_engine::{ReviewEffect, ReviewEngine};
use crate::{
    answer::Answer,
    clock_reading::ClockReading,
    entry::Entry,
    judge_deadlines::judge_decline,
    judge_lines::{GivenVerdict, JudgeLine, ServiceLine, Verdict},
    judge_slots::JudgeSlot,
    judge_state::JudgeEvent,
    log_text,
    queue_folder::{AnswerExists, QueueFolder},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LinkedAnswer {
    OfJudge(Answer),
    OfOwner(Answer),
}

#[derive(Debug)]
pub struct JudgeReview<'a> {
    queue: &'a QueueFolder,
    request: &'a Entry,
    id: String,
    engine: ReviewEngine,
    is_judgment_stored: bool,
    slot: Option<JudgeSlot>,
}

impl<'a> JudgeReview<'a> {
    #[must_use]
    pub fn of(
        queue: &'a QueueFolder,
        id: &str,
        entry: &'a Entry,
        added_steady_millis: u64,
    ) -> Self {
        Self {
            queue,
            request: entry,
            id: id.to_owned(),
            engine: ReviewEngine::new(
                entry.review_policy(),
                entry.judge.clone(),
                added_steady_millis,
            ),
            is_judgment_stored: true,
            slot: None,
        }
    }

    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn holds_slot(&self) -> bool {
        self.slot.is_some()
    }

    pub fn take_line(&mut self, line: Option<JudgeLine>, now: ClockReading) -> Vec<ServiceLine> {
        self.take_line_until(line, now, &|| Some(now))
    }

    pub fn take_line_until(
        &mut self,
        line: Option<JudgeLine>,
        now: ClockReading,
        current: &dyn Fn() -> Option<ClockReading>,
    ) -> Vec<ServiceLine> {
        let was_judging = self.engine.active();
        let mut lines = self.tick(now);
        let effect = self.engine.line(line, was_judging);
        self.apply(effect, now, current, &mut lines);
        lines
    }

    fn matches_review(&self, entry: &Entry) -> bool {
        let mut published = entry.clone();
        let status = self.queue.read_review(&self.id, &mut published);
        entry == self.request
            && status == command_center_api::ReadStatus::Published
            && published.judge == self.engine.judgment
    }

    fn try_approval(
        &self,
        mut given: GivenVerdict,
        current: &dyn Fn() -> Option<ClockReading>,
    ) -> Option<JudgeEvent> {
        #[derive(Clone, Copy)]
        enum Stop {
            RequestExpired,
            ReviewExpired,
        }

        let stop = Cell::new(None);
        let linked = self.queue.decide(
            &self.id,
            |_| Ok(Answer::ALLOW),
            |entry| {
                let Some(now) = current() else {
                    stop.set(Some(Stop::RequestExpired));
                    bail!("Request expired");
                };
                if self.engine.tick(now).is_some() {
                    stop.set(Some(Stop::ReviewExpired));
                    bail!("Review limit passed");
                }
                ensure!(self.matches_review(entry), "Approval no longer available");
                Ok(())
            },
        );
        match linked {
            Ok(()) => Some(JudgeEvent::ApprovalLinkWon(given)),
            Err(error) if error.is::<AnswerExists>() => None,
            Err(_) if matches!(stop.get(), Some(Stop::RequestExpired)) => None,
            Err(_) if matches!(stop.get(), Some(Stop::ReviewExpired)) => {
                Some(JudgeEvent::ReviewLimitPassed)
            }
            Err(error) => {
                eprintln!("{}", log_text::failed(&error));
                given.verdict = Verdict::Capped;
                Some(JudgeEvent::Line(JudgeLine::Verdict(given)))
            }
        }
    }

    #[must_use]
    pub fn approved(&self) -> bool {
        self.engine.approved()
    }

    pub fn tick(&mut self, now: ClockReading) -> Vec<ServiceLine> {
        let _ = self.store_judgment();
        let mut lines = Vec::new();
        if let Some(effect) = self.engine.tick(now) {
            self.apply(effect, now, &|| Some(now), &mut lines);
        }
        lines
    }

    #[cfg(feature = "test-support")]
    #[must_use]
    pub fn deadline(&self) -> Option<crate::judge_deadlines::DeclineDeadline> {
        self.engine.deadline()
    }

    #[must_use]
    pub fn holds_back_no_list_grace(&self) -> bool {
        self.engine.holds_back_no_list_grace()
    }

    #[cfg(feature = "test-support")]
    pub fn decline_at_deadline(&mut self, now: ClockReading) -> Result<Option<LinkedAnswer>> {
        self.decline_until(now, &|| Some(now))
    }

    pub(crate) fn decline_until(
        &mut self,
        now: ClockReading,
        current: &dyn Fn() -> Option<ClockReading>,
    ) -> Result<Option<LinkedAnswer>> {
        let Some((deadline, reason)) = self.engine.take_decline(now) else {
            return Ok(None);
        };
        let answer = judge_decline(reason);
        let linked = link_decline_if(self.queue, &self.id, answer, |entry| {
            self.matches_review(entry)
                && current().is_some_and(|reading| reading.wall_millis >= deadline.at)
        })?;
        if matches!(linked, LinkedAnswer::OfJudge(_)) {
            self.apply(
                ReviewEffect::Advance(JudgeEvent::DeadlineLinkWon),
                now,
                current,
                &mut Vec::new(),
            );
        }
        Ok(Some(linked))
    }

    #[must_use]
    pub fn is_judgment_stored_after_retry(&mut self) -> bool {
        let _ = self.store_judgment();
        self.is_judgment_stored
    }

    fn store_judgment(&mut self) -> Result<()> {
        if let (false, Some(judgment)) = (self.is_judgment_stored, &self.engine.judgment) {
            self.queue.set_judgment(&self.id, judgment)?;
            self.is_judgment_stored = true;
        }
        Ok(())
    }

    fn apply(
        &mut self,
        effect: ReviewEffect,
        now: ClockReading,
        current: &dyn Fn() -> Option<ClockReading>,
        lines: &mut Vec<ServiceLine>,
    ) {
        let (event, token) = match effect {
            ReviewEffect::RequestSlot {
                offer_token,
                require_open_list,
            } => {
                if require_open_list
                    && self.request.list_only
                    && !self.queue.has_open_list().unwrap_or(false)
                {
                    return;
                }
                let Some(slot) = self.queue.take_judge_slot() else {
                    return;
                };
                self.slot = Some(slot);
                (JudgeEvent::Slot, offer_token.then(approval_token).flatten())
            }
            ReviewEffect::Approve(given) => {
                let Some(event) = self.try_approval(given, current) else {
                    return;
                };
                (event, None)
            }
            ReviewEffect::Advance(event) => (event, None),
        };
        if !self.engine.advance(&event, now, token, lines) {
            return;
        }
        if !self.engine.active() {
            self.slot = None;
        }
        self.is_judgment_stored = false;
        if let Err(error) = self.store_judgment() {
            eprintln!("{}", log_text::failed(&error));
        }
    }
}

fn approval_token() -> Option<u128> {
    let mut bytes = [0; 16];
    File::open("/dev/urandom")
        .ok()?
        .read_exact(&mut bytes)
        .ok()?;
    Some(u128::from_be_bytes(bytes))
}

#[cfg(feature = "test-support")]
pub fn link_decline(queue: &QueueFolder, id: &str, reason: &str) -> Result<LinkedAnswer> {
    link_decline_if(queue, id, judge_decline(reason), |_| true)
}

fn link_decline_if(
    queue: &QueueFolder,
    id: &str,
    decline: Answer,
    due: impl FnOnce(&Entry) -> bool,
) -> Result<LinkedAnswer> {
    match queue.decide(
        id,
        |_| Ok(decline.clone()),
        |entry| {
            ensure!(due(entry), "Decline no longer due");
            Ok(())
        },
    ) {
        Ok(()) => Ok(LinkedAnswer::OfJudge(decline)),
        Err(error) if error.downcast_ref::<AnswerExists>().is_some() => queue
            .answer_for(id)?
            .map(LinkedAnswer::OfOwner)
            .context("Answer of the owner left before the service read it"),
        Err(error) => Err(error),
    }
}
