use std::collections::BTreeMap;

use crate::{config::RepoKey, github::queued_demand::QueuedDemand};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueueWait {
    pub waiting_jobs: usize,
    pub oldest_age_secs: Option<u64>,
}

#[derive(Debug, Clone, Copy)]
pub struct IdleGate {
    deadline_secs: u64,
}

impl IdleGate {
    #[must_use]
    pub fn new(deadline_secs: u64) -> Self {
        Self { deadline_secs }
    }

    #[must_use]
    pub fn overdue_counts(
        &self,
        demand: &BTreeMap<RepoKey, QueuedDemand>,
        now_unix: u64,
    ) -> BTreeMap<RepoKey, usize> {
        demand
            .iter()
            .map(|(repo, jobs)| (repo.clone(), self.overdue(jobs, now_unix)))
            .collect()
    }

    #[must_use]
    pub fn queue_wait(
        &self,
        demand: &BTreeMap<RepoKey, QueuedDemand>,
        in_flight: &BTreeMap<RepoKey, usize>,
        host_idle: bool,
        now_unix: u64,
    ) -> Option<QueueWait> {
        if host_idle {
            return None;
        }
        let mut wait = QueueWait {
            waiting_jobs: 0,
            oldest_age_secs: None,
        };
        for (repo, jobs) in demand {
            let covered = in_flight.get(repo).copied().unwrap_or(0);
            let first_held = self.overdue(jobs, now_unix).max(covered);
            wait.waiting_jobs += jobs.len().saturating_sub(first_held);
            wait.oldest_age_secs = wait
                .oldest_age_secs
                .max(jobs.age_secs(first_held, now_unix));
        }
        (wait.waiting_jobs > 0).then_some(wait)
    }

    fn overdue(self, jobs: &QueuedDemand, now_unix: u64) -> usize {
        jobs.overdue_count(now_unix, self.deadline_secs)
    }
}
