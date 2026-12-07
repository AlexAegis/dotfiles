use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use crate::{
    clock::Clock,
    config::RepoKey,
    github::{
        rate_limit::RepoRateLimits,
        rest::{DeleteRunnerResult, GitHubApi},
    },
    slot::state::RunnerRef,
};

const BASE_BACKOFF: Duration = Duration::from_secs(15);
const MAX_BACKOFF: Duration = Duration::from_secs(300);

#[derive(Debug, Clone)]
struct PendingReap {
    runner: RunnerRef,
    next_try: Instant,
    attempts: u32,
}

#[derive(Debug, Default)]
pub struct ReaperQueue {
    entries: BTreeMap<(RepoKey, u64), PendingReap>,
}

impl ReaperQueue {
    pub fn enqueue(&mut self, runner: RunnerRef, next_try: Instant) {
        let key = (runner.repo.clone(), runner.runner_id);
        self.entries
            .entry(key)
            .and_modify(|existing| {
                existing.next_try = existing.next_try.max(next_try);
            })
            .or_insert(PendingReap {
                runner,
                next_try,
                attempts: 0,
            });
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn process_due(
        &mut self,
        api: &mut dyn GitHubApi,
        rate_limits: &mut RepoRateLimits,
        clock: &dyn Clock,
        abort: &AtomicBool,
    ) {
        rate_limits.prune(clock.now());
        let keys: Vec<(RepoKey, u64)> = self.entries.keys().cloned().collect();
        for key in keys {
            if abort.load(Ordering::Acquire) {
                break;
            }
            let Some(entry) = self.entries.get(&key).cloned() else {
                continue;
            };
            let now = clock.now();
            if rate_limits.is_limited(&entry.runner.repo, now) || now < entry.next_try {
                continue;
            }
            match api.delete_runner(&entry.runner.repo, entry.runner.runner_id, abort) {
                Ok(DeleteRunnerResult::Deleted | DeleteRunnerResult::NotFound) => {
                    self.entries.remove(&key);
                }
                Ok(DeleteRunnerResult::Busy422) => {
                    let done = clock.now();
                    self.schedule_retry(&key, done, entry.attempts);
                }
                Ok(DeleteRunnerResult::RateLimited { retry_after }) => {
                    let done = clock.now();
                    eprintln!(
                        "aegis-runner: reaper delete_runner {} ({}) rate limited, retry after {}s",
                        entry.runner.runner_name,
                        entry.runner.repo,
                        retry_after.as_secs()
                    );
                    rate_limits.record(&entry.runner.repo, done, retry_after);
                }
                Err(err) => {
                    if abort.load(Ordering::Acquire) {
                        break;
                    }
                    let done = clock.now();
                    eprintln!(
                        "aegis-runner: reaper failed deleting {} ({}): {err}",
                        entry.runner.runner_name, entry.runner.repo
                    );
                    self.schedule_retry(&key, done, entry.attempts);
                }
            }
        }
    }

    fn schedule_retry(&mut self, key: &(RepoKey, u64), now: Instant, previous_attempts: u32) {
        let attempts = previous_attempts.saturating_add(1);
        let delay = backoff_for(attempts);
        if let Some(entry) = self.entries.get_mut(key) {
            entry.attempts = attempts;
            entry.next_try = now + delay;
        }
    }
}

fn backoff_for(attempts: u32) -> Duration {
    let shift = attempts.saturating_sub(1).min(8);
    let factor = 1_u32.checked_shl(shift).unwrap_or(u32::MAX);
    BASE_BACKOFF.saturating_mul(factor).min(MAX_BACKOFF)
}
