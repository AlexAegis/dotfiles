use std::{
    collections::{BTreeMap, HashSet},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::Result;
use command_center_api::{
    ReadStatus, Snapshot, Update,
    review::{JudgeState, Judgment},
};

use crate::{
    judge_store::KEPT_JUDGMENT_TIME, queue_folder::QueueFolder, queue_units,
    session_groups::SessionGroups,
};

#[cfg(test)]
mod tests;

#[derive(Default)]
pub struct Feed {
    last: Option<Snapshot>,
    approvals: HashSet<String>,
    departed: BTreeMap<String, SystemTime>,
    sessions: SessionGroups,
}

impl Feed {
    pub(super) fn disconnected(&self) -> Snapshot {
        Snapshot {
            stale: true,
            errors: vec!["Queue worker disconnected".into()],
            ..self.last.clone().unwrap_or_default()
        }
    }

    pub fn refresh(&mut self, queue: &QueueFolder, now: SystemTime, force: bool) -> Update {
        let mut errors = Vec::new();
        let mut update = Update::default();
        let mut snapshot = match self.scan(queue, now, &mut errors) {
            Ok(snapshot) => snapshot,
            Err(error) => {
                errors.push(format!("Queue scan failed: {error:#}"));
                Snapshot {
                    stale: true,
                    ..self.last.clone().unwrap_or_default()
                }
            }
        };
        let retained = match queue.retained() {
            Ok(retained) => {
                if !snapshot.stale && !self.approvals.is_empty() {
                    let live: HashSet<_> = snapshot.prompts.iter().map(|p| p.target.id()).collect();
                    self.approvals
                        .retain(|id| retained.contains_key(id) || live.contains(id.as_str()));
                }
                retained
            }
            Err(error) => {
                errors.insert(0, format!("Cannot read judge approvals: {error:#}"));
                BTreeMap::new()
            }
        };
        for prompt in &snapshot.prompts {
            if let Some(judgment) = &prompt.details.judge {
                self.notice(prompt.target.id(), judgment, &mut update);
            }
        }
        for (id, judgment) in &retained {
            self.notice(id, judgment, &mut update);
        }
        if !snapshot.stale
            && let Some(last) = &self.last
        {
            for prompt in &last.prompts {
                let id = prompt.target.id();
                let current = snapshot.prompts.iter().find(|p| p.target.id() == id);
                if current.is_none_or(|p| p.target != prompt.target) {
                    update.changed_prompts.insert(id.into());
                    if current.is_none() {
                        if let Some(judgment) = &prompt.details.judge {
                            update.departures.insert(id.into(), judgment.clone());
                        }
                        self.departed.insert(id.into(), now);
                    }
                }
            }
        }
        self.departed.retain(|id, left_at| {
            if let Some(judgment) = retained.get(id)
                && matches!(
                    judgment.state,
                    JudgeState::ApprovedByJudge(_) | JudgeState::DeclinedByJudge(_)
                )
            {
                update.departures.insert(id.clone(), judgment.clone());
                return false;
            }
            now.duration_since(*left_at)
                .is_ok_and(|age| age < KEPT_JUDGMENT_TIME)
        });
        snapshot.errors = errors;
        update.interrupted = snapshot.stale;
        if force || self.last.as_ref() != Some(&snapshot) {
            self.last = Some(snapshot.clone());
            update.snapshot = Some(snapshot);
        }
        update
    }

    fn notice(&mut self, id: &str, judgment: &Judgment, update: &mut Update) {
        if matches!(judgment.state, JudgeState::ApprovedByJudge(_))
            && self.approvals.insert(id.to_owned())
        {
            update.notices.push(id.into());
        }
    }

    fn scan(
        &mut self,
        queue: &QueueFolder,
        now: SystemTime,
        errors: &mut Vec<String>,
    ) -> Result<Snapshot> {
        let epoch = now.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
        if let Err(error) = queue.remove_leftovers() {
            errors.push(format!("Queue cleanup failed: {error:#}"));
        }
        queue.prune_notifications(epoch)?;
        let prompts = queue
            .scan()?
            .into_iter()
            .map(|(listed, status)| {
                if status == ReadStatus::Degraded {
                    errors.push(format!("Unreadable judgment: {}", listed.id));
                }
                listed.prompt(status)
            })
            .collect::<Result<_, _>>()?;
        Ok(Snapshot {
            prompts,
            notifications: queue.notifications(epoch)?,
            sessions: queue.session_rows(&mut self.sessions)?,
            muted_until: queue.pings_muted_until(),
            stopped: queue_units::is_stopped(),
            ..Snapshot::default()
        })
    }
}
