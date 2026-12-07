use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

use crate::config::RepoKey;

#[derive(Debug, Default, Clone)]
pub struct RepoRateLimits {
    until: BTreeMap<RepoKey, Instant>,
}

impl RepoRateLimits {
    #[must_use]
    pub fn is_limited(&self, repo: &RepoKey, now: Instant) -> bool {
        self.deadline(repo, now).is_some()
    }

    #[must_use]
    pub fn deadline(&self, repo: &RepoKey, now: Instant) -> Option<Instant> {
        self.until.get(repo).copied().filter(|&until| now < until)
    }

    pub fn record(&mut self, repo: &RepoKey, now: Instant, retry_after: Duration) -> Instant {
        let candidate = now + retry_after;
        *self
            .until
            .entry(repo.clone())
            .and_modify(|prev| *prev = (*prev).max(candidate))
            .or_insert(candidate)
    }

    pub fn prune(&mut self, now: Instant) {
        self.until.retain(|_, &mut until| now < until);
    }
}
