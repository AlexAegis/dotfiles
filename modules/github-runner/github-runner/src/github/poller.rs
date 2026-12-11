use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use crate::{
    clock::Clock,
    config::RepoKey,
    github::{
        http::RateLimitedError,
        model::{WorkflowRun, aggregate_jobs},
        queued_demand::QueuedDemand,
        rate_limit::RepoRateLimits,
        rest::{GitHubApi, PollResult},
    },
    slot::state::SlotState,
};

struct RepoPollTracker {
    next_poll: Instant,
    next_fallback: Instant,
    recent_active_run_ids: BTreeSet<u64>,
    fallback_active_run_ids: BTreeSet<u64>,
    queued: QueuedDemand,
    queued_stale: bool,
    jobs_without_created_at: BTreeSet<u64>,
}

impl RepoPollTracker {
    fn active_run_ids(&self) -> Vec<u64> {
        self.recent_active_run_ids
            .union(&self.fallback_active_run_ids)
            .copied()
            .collect()
    }
}

struct PollConfig {
    poll_interval: Duration,
    fallback_interval: Duration,
    runner_labels: Vec<String>,
}

struct PollContext<'a> {
    api: &'a mut dyn GitHubApi,
    slots: &'a mut [SlotState],
    rate_limits: &'a mut RepoRateLimits,
    clock: &'a dyn Clock,
    abort: &'a AtomicBool,
}

pub struct RepoPoller {
    config: PollConfig,
    repos: Vec<RepoKey>,
    trackers: BTreeMap<RepoKey, RepoPollTracker>,
}

enum FallbackOutcome {
    Complete(BTreeSet<u64>),
    Partial,
    RateLimited { retry_after: Duration },
    Aborted,
}

impl RepoPoller {
    #[must_use]
    pub fn new(
        repos: Vec<RepoKey>,
        poll_interval_secs: u64,
        queued_fallback_secs: u64,
        runner_labels: Vec<String>,
        now: Instant,
    ) -> Self {
        let stagger_step = if repos.is_empty() {
            0
        } else {
            (poll_interval_secs / (repos.len() as u64)).max(1)
        };
        let mut trackers = BTreeMap::new();
        for (idx, repo) in repos.iter().enumerate() {
            let offset = Duration::from_secs((idx as u64).saturating_mul(stagger_step));
            trackers.insert(
                repo.clone(),
                RepoPollTracker {
                    next_poll: now + offset,
                    next_fallback: now + offset,
                    recent_active_run_ids: BTreeSet::new(),
                    fallback_active_run_ids: BTreeSet::new(),
                    queued: QueuedDemand::default(),
                    queued_stale: false,
                    jobs_without_created_at: BTreeSet::new(),
                },
            );
        }
        Self {
            config: PollConfig {
                poll_interval: Duration::from_secs(poll_interval_secs),
                fallback_interval: Duration::from_secs(queued_fallback_secs),
                runner_labels,
            },
            repos,
            trackers,
        }
    }

    pub fn poll_due(
        &mut self,
        api: &mut dyn GitHubApi,
        slots: &mut [SlotState],
        rate_limits: &mut RepoRateLimits,
        clock: &dyn Clock,
        abort: &AtomicBool,
    ) {
        let mut ctx = PollContext {
            api,
            slots,
            rate_limits,
            clock,
            abort,
        };
        for repo in &self.repos {
            if ctx.abort.load(Ordering::Acquire) {
                break;
            }
            let now = ctx.clock.now();
            if ctx.rate_limits.is_limited(repo, now) {
                mark_queued_stale(&mut self.trackers, repo);
                continue;
            }
            let (poll_due, fallback_due) = match self.trackers.get(repo) {
                Some(tracker) => (now >= tracker.next_poll, now >= tracker.next_fallback),
                None => continue,
            };
            if !poll_due && !fallback_due {
                continue;
            }
            poll_single_repo(&self.config, &mut self.trackers, repo, poll_due, &mut ctx);
        }
    }

    #[must_use]
    pub fn queued_demand(&self) -> BTreeMap<RepoKey, QueuedDemand> {
        self.trackers
            .iter()
            .map(|(repo, tracker)| (repo.clone(), tracker.queued.clone()))
            .collect()
    }

    #[must_use]
    pub fn queued_counts(
        &self,
        rate_limits: &RepoRateLimits,
        now: Instant,
    ) -> BTreeMap<RepoKey, usize> {
        self.trackers
            .iter()
            .map(|(repo, tracker)| {
                let count = if tracker.queued_stale || rate_limits.is_limited(repo, now) {
                    0
                } else {
                    tracker.queued.len()
                };
                (repo.clone(), count)
            })
            .collect()
    }

    pub fn note_unobserved_job_finished(&mut self, repo: &RepoKey, now: Instant) {
        if let Some(tracker) = self.trackers.get_mut(repo) {
            tracker.queued.remove_oldest();
            tracker.next_poll = tracker.next_poll.min(now);
        }
    }

    #[must_use]
    pub fn serves(&self, repo: &RepoKey) -> bool {
        self.trackers.contains_key(repo)
    }

    pub fn remove_repo(&mut self, repo: &RepoKey) {
        self.repos.retain(|enrolled| enrolled != repo);
        self.trackers.remove(repo);
    }

    pub fn request_refresh(&mut self, repo: &RepoKey, at: Instant) {
        if let Some(tracker) = self.trackers.get_mut(repo) {
            tracker.next_poll = tracker.next_poll.min(at);
        }
    }
}

fn poll_single_repo(
    config: &PollConfig,
    trackers: &mut BTreeMap<RepoKey, RepoPollTracker>,
    repo: &RepoKey,
    poll_due: bool,
    ctx: &mut PollContext<'_>,
) {
    let mut saw_update = false;

    if poll_due {
        match ctx.api.poll_runs(repo, None, ctx.abort) {
            Ok(PollResult::Runs(runs)) => {
                let done = ctx.clock.now();
                saw_update = true;
                let mut recent = BTreeSet::new();
                collect_active_runs(runs, &mut recent);
                if let Some(tracker) = trackers.get_mut(repo) {
                    tracker.recent_active_run_ids = recent;
                    tracker.next_poll = done + config.poll_interval;
                }
            }
            Ok(PollResult::NotModified) => {
                let done = ctx.clock.now();
                if let Some(tracker) = trackers.get_mut(repo) {
                    tracker.next_poll = done + config.poll_interval;
                }
            }
            Ok(PollResult::RateLimited { retry_after }) => {
                let done = ctx.clock.now();
                ctx.rate_limits.record(repo, done, retry_after);
                mark_queued_stale(trackers, repo);
                return;
            }
            Err(err) => {
                if !ctx.abort.load(Ordering::Acquire) {
                    let done = ctx.clock.now();
                    eprintln!("aegis-runner: poll_runs failed for {repo}: {err}");
                    if let Some(tracker) = trackers.get_mut(repo) {
                        tracker.next_poll = done + config.poll_interval;
                    }
                }
                return;
            }
        }
    }

    let fallback_due = trackers
        .get(repo)
        .is_some_and(|tracker| ctx.clock.now() >= tracker.next_fallback);
    if fallback_due && !ctx.abort.load(Ordering::Acquire) {
        match poll_fallback_runs(repo, ctx.api, ctx.abort) {
            FallbackOutcome::Complete(fallback_ids) => {
                let done = ctx.clock.now();
                saw_update = true;
                if let Some(tracker) = trackers.get_mut(repo) {
                    tracker.fallback_active_run_ids = fallback_ids;
                    tracker.next_fallback = done + config.fallback_interval;
                }
            }
            FallbackOutcome::Partial => {
                let done = ctx.clock.now();
                if let Some(tracker) = trackers.get_mut(repo) {
                    tracker.next_fallback = done + config.fallback_interval;
                }
            }
            FallbackOutcome::RateLimited { retry_after } => {
                let done = ctx.clock.now();
                ctx.rate_limits.record(repo, done, retry_after);
                mark_queued_stale(trackers, repo);
                return;
            }
            FallbackOutcome::Aborted => return,
        }
    }

    let Some(run_ids) = trackers.get(repo).and_then(|tracker| {
        let ids = tracker.active_run_ids();
        if !saw_update && ids.is_empty() {
            None
        } else {
            Some(ids)
        }
    }) else {
        return;
    };
    refresh_job_demand(config, trackers, repo, &run_ids, ctx);
}

fn refresh_job_demand(
    config: &PollConfig,
    trackers: &mut BTreeMap<RepoKey, RepoPollTracker>,
    repo: &RepoKey,
    run_ids: &[u64],
    ctx: &mut PollContext<'_>,
) {
    let mut all_jobs = Vec::new();
    let mut saw_error = false;
    for &run_id in run_ids {
        if ctx.abort.load(Ordering::Acquire) {
            return;
        }
        match ctx.api.list_run_jobs(repo, run_id, ctx.abort) {
            Ok(jobs) => all_jobs.extend(jobs),
            Err(err) => {
                if let Some(rl) = err.downcast_ref::<RateLimitedError>() {
                    let done = ctx.clock.now();
                    ctx.rate_limits.record(repo, done, rl.retry_after);
                    mark_queued_stale(trackers, repo);
                    return;
                }
                saw_error = true;
                if !ctx.abort.load(Ordering::Acquire) {
                    eprintln!("aegis-runner: list_run_jobs failed for {repo} run {run_id}: {err}");
                }
            }
        }
    }
    if !saw_error {
        let snapshot = aggregate_jobs(&all_jobs, &config.runner_labels);
        for (runner_name, job) in &snapshot.non_queued_jobs {
            for slot in ctx.slots.iter_mut() {
                slot.observe_job(runner_name, job);
            }
        }
        if let Some(tracker) = trackers.get_mut(repo) {
            for job_id in snapshot
                .jobs_without_created_at
                .difference(&tracker.jobs_without_created_at)
            {
                eprintln!("aegis-runner: job {job_id} of {repo} has no valid created_at");
            }
            tracker.queued = snapshot.queued;
            tracker.queued_stale = false;
            tracker.jobs_without_created_at = snapshot.jobs_without_created_at;
        }
    }
}

fn mark_queued_stale(trackers: &mut BTreeMap<RepoKey, RepoPollTracker>, repo: &RepoKey) {
    if let Some(tracker) = trackers.get_mut(repo) {
        tracker.queued_stale = true;
    }
}

fn poll_fallback_runs(
    repo: &RepoKey,
    api: &mut dyn GitHubApi,
    abort: &AtomicBool,
) -> FallbackOutcome {
    let mut discovered = BTreeSet::new();
    let mut both_succeeded = true;
    for status in ["queued", "in_progress"] {
        if abort.load(Ordering::Acquire) {
            return FallbackOutcome::Aborted;
        }
        match api.poll_runs(repo, Some(status), abort) {
            Ok(PollResult::Runs(runs)) => collect_active_runs(runs, &mut discovered),
            Ok(PollResult::RateLimited { retry_after }) => {
                return FallbackOutcome::RateLimited { retry_after };
            }
            Ok(PollResult::NotModified) => both_succeeded = false,
            Err(err) => {
                both_succeeded = false;
                if !abort.load(Ordering::Acquire) {
                    eprintln!("aegis-runner: fallback poll ({status}) failed for {repo}: {err}");
                }
            }
        }
    }
    if both_succeeded {
        FallbackOutcome::Complete(discovered)
    } else {
        FallbackOutcome::Partial
    }
}

fn collect_active_runs(runs: Vec<WorkflowRun>, discovered: &mut BTreeSet<u64>) {
    for run in runs {
        if run.is_active() {
            discovered.insert(run.id);
        }
    }
}
