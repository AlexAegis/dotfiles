use std::{collections::HashMap, mem};

use crate::{
    Prompt,
    action::Response,
    effects::{FLASH_MILLIS, TITLE_WAVE_MILLIS},
    float_in_sound::SoundRequest,
    float_ins::FloatIns,
    review::{JudgeState, Judgment},
    verdict_badge::{Badge, BadgeChange, BadgeFrame},
};

#[derive(Debug, Default)]
pub struct ListEffects {
    noted: Option<HashMap<String, Noted>>,
    float_ins: FloatIns,
    badge_changes: HashMap<String, BadgeChange>,
    title_pops: HashMap<String, u64>,
    message_flashes: HashMap<String, u64>,
    sounds: Vec<SoundRequest>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Noted {
    verdict: Option<Badge>,
    event: Option<Badge>,
    title: Option<String>,
    messages: Option<u32>,
}

impl ListEffects {
    pub(crate) fn has_baseline(&self) -> bool {
        self.noted.is_some()
    }

    pub(crate) fn note_approvals(&mut self, approvals: Vec<String>, now_millis: u64) {
        for id in approvals {
            self.float_ins.add(&id, Badge::ApprovedByJudge, now_millis);
        }
    }

    pub fn note(
        &mut self,
        entries: &[Prompt],
        answered: &HashMap<String, Response>,
        now_millis: u64,
    ) {
        let before = self.noted.take();
        let mut noted = HashMap::new();
        for listed in entries {
            let now = noted_of(listed, answered.get(listed.target.id()));
            if let Some(before) = &before {
                self.start_effects(
                    listed.target.id(),
                    before.get(listed.target.id()),
                    &now,
                    now_millis,
                );
            }
            noted.insert(listed.target.id().to_owned(), now);
        }
        for (id, answer) in answered {
            if !noted.contains_key(id)
                && before.as_ref().is_some_and(|prior| prior.contains_key(id))
            {
                let event = match answer {
                    Response::Allow { .. } => Badge::Approved,
                    Response::Deny { .. } => Badge::DeclinedByOwner,
                };
                self.float_ins.update(id, event, now_millis);
            }
        }
        self.badge_changes.retain(|id, _| noted.contains_key(id));
        self.title_pops.retain(|id, _| noted.contains_key(id));
        self.message_flashes.retain(|id, _| noted.contains_key(id));
        self.float_ins.discard_old(now_millis);
        let landed = self.float_ins.take_landing_sounds(now_millis);
        self.sounds.extend(landed);
        self.noted = Some(noted);
    }

    #[must_use]
    pub fn entries_that_left(&self, entries: &[Prompt]) -> Vec<String> {
        let Some(noted) = &self.noted else {
            return Vec::new();
        };
        noted
            .keys()
            .filter(|id| !entries.iter().any(|listed| listed.target.id() == **id))
            .cloned()
            .collect()
    }

    pub fn note_judgment_of_left_entry(&mut self, id: &str, judgment: &Judgment, now_millis: u64) {
        let declined_before = self
            .noted
            .as_ref()
            .and_then(|noted| noted.get(id))
            .is_some_and(|noted| noted.verdict == Some(Badge::DeclinedByJudge));
        if matches!(judgment.state, JudgeState::DeclinedByJudge(_)) && !declined_before {
            self.float_ins.add(id, Badge::DeclinedByJudge, now_millis);
        }
    }

    pub fn take_sounds(&mut self) -> Vec<SoundRequest> {
        mem::take(&mut self.sounds)
    }

    #[must_use]
    pub fn float_ins(&self) -> &FloatIns {
        &self.float_ins
    }

    #[must_use]
    pub fn badge_frame(&self, id: &str, badge: Badge, now_millis: u64) -> BadgeFrame {
        BadgeFrame::at(badge, self.badge_changes.get(id), now_millis)
    }

    #[must_use]
    pub fn title_wave_elapsed(&self, id: &str, now_millis: u64) -> Option<u64> {
        elapsed_within(self.title_pops.get(id), now_millis, TITLE_WAVE_MILLIS)
    }

    #[must_use]
    pub fn message_flash_elapsed(&self, id: &str, now_millis: u64) -> Option<u64> {
        elapsed_within(self.message_flashes.get(id), now_millis, FLASH_MILLIS)
    }

    #[must_use]
    pub fn animates(&self, entries: &[Prompt], now_millis: u64) -> bool {
        self.float_ins.animates(now_millis)
            || entries.iter().any(|listed| {
                listed.details.title_pending
                    || matches!(
                        Judgment::state_of(listed.details.judge.as_ref()),
                        JudgeState::InReview { judging: true, .. }
                    )
                    || self
                        .title_wave_elapsed(listed.target.id(), now_millis)
                        .is_some()
                    || self
                        .message_flash_elapsed(listed.target.id(), now_millis)
                        .is_some()
                    || self
                        .badge_changes
                        .get(listed.target.id())
                        .is_some_and(|change| {
                            BadgeFrame::at(change.after, Some(change), now_millis).moves()
                        })
            })
    }

    fn start_effects(&mut self, id: &str, before: Option<&Noted>, now: &Noted, now_millis: u64) {
        let verdict_before = before.and_then(|noted| noted.verdict);
        if let Some(verdict) = now.verdict
            && verdict_before != Some(verdict)
        {
            self.badge_changes.insert(
                id.to_owned(),
                BadgeChange {
                    before: verdict_before,
                    after: verdict,
                    at_millis: now_millis,
                },
            );
        }
        let event_before = before.and_then(|noted| noted.event);
        if let Some(event) = now.event
            && event_before != Some(event)
            && event != Badge::ApprovedByJudge
        {
            if matches!(event, Badge::Approved | Badge::DeclinedByOwner) {
                self.float_ins.update(id, event, now_millis);
            } else {
                self.float_ins.add(id, event, now_millis);
            }
        }
        let Some(before) = before else {
            return;
        };
        if now.title != before.title && now.title.is_some() {
            self.title_pops.insert(id.to_owned(), now_millis);
        }
        if let (Some(earlier), Some(later)) = (before.messages, now.messages)
            && later > earlier
        {
            self.message_flashes.insert(id.to_owned(), now_millis);
        }
    }
}

fn noted_of(listed: &Prompt, answer: Option<&Response>) -> Noted {
    let messages = match Judgment::state_of(listed.details.judge.as_ref()) {
        JudgeState::InReview { messages, .. } => Some(*messages),
        _ => None,
    };
    Noted {
        verdict: Badge::verdict_of(&listed.details),
        event: Badge::event_of(&listed.details, answer),
        title: listed.details.title.clone(),
        messages,
    }
}

fn elapsed_within(start: Option<&u64>, now_millis: u64, duration: u64) -> Option<u64> {
    let elapsed = now_millis.checked_sub(*start?)?;
    (elapsed < duration).then_some(elapsed)
}
