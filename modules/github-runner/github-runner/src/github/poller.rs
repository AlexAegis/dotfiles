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
        known_jobs::KnownJobs,
        model::{WorkflowRun, aggregate_jobs},
        poll_schedule::{PollGroup, PollSchedule},
        queued_demand::QueuedDemand,
        rate_limit::RepoRateLimits,
        rest::{GitHubApi, IncompleteRunsError, PollResult},
    },
    slot::state::SlotState,
};

const POLL_TIME_PER_GROUP: Duration = Duration::from_secs(1);

#[derive(Default)]
struct RepoPollTracker {
    recent_active_run_ids: BTreeSet<u64>,
    fallback_active_run_ids: BTreeSet<u64>,
    partial_fallback_run_ids: BTreeSet<u64>,
    known_jobs: KnownJobs,
    known_queued: QueuedDemand,
    queued: QueuedDemand,
    queued_stale: bool,
    queue_read_at: Option<Instant>,
    jobs_without_created_at: BTreeSet<u64>,
}

impl RepoPollTracker {
    fn active_run_ids(&self) -> BTreeSet<u64> {
        self.recent_active_run_ids
            .iter()
            .chain(&self.fallback_active_run_ids)
            .chain(&self.partial_fallback_run_ids)
            .copied()
            .collect()
    }
}

struct PollContext<'a> {
    api: &'a mut dyn GitHubApi,
    slots: &'a mut [SlotState],
    rate_limits: &'a mut RepoRateLimits,
    clock: &'a dyn Clock,
    abort: &'a AtomicBool,
    group_ends: Instant,
}

pub struct RepoPoller {
    runner_labels: Vec<String>,
    schedule: PollSchedule,
    trackers: BTreeMap<RepoKey, RepoPollTracker>,
}

enum FallbackOutcome {
    Complete(BTreeSet<u64>),
    Partial(BTreeSet<u64>),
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
        let schedule = PollSchedule::new(&repos, poll_interval_secs, queued_fallback_secs, now);
        let trackers = repos
            .into_iter()
            .map(|repo| (repo, RepoPollTracker::default()))
            .collect();
        Self {
            runner_labels,
            schedule,
            trackers,
        }
    }

    /// Polls the due repositories, each group until `POLL_TIME_PER_GROUP` is over. A longer poll
    /// ends after two runs for each slot.
    pub fn poll_due(
        &mut self,
        api: &mut dyn GitHubApi,
        slots: &mut [SlotState],
        rate_limits: &mut RepoRateLimits,
        clock: &dyn Clock,
        abort: &AtomicBool,
    ) {
        let now = clock.now();
        for (repo, tracker) in &mut self.trackers {
            tracker.queued_stale |= rate_limits.is_limited(repo, now);
        }
        let mut ctx = PollContext {
            api,
            slots,
            rate_limits,
            clock,
            abort,
            group_ends: now,
        };
        for group in [PollGroup::First, PollGroup::Others] {
            let started = ctx.clock.now();
            ctx.group_ends = started + POLL_TIME_PER_GROUP;
            for repo in self.schedule.due_repos(group, ctx.rate_limits, started) {
                if ctx.abort.load(Ordering::Acquire) || ctx.clock.now() >= ctx.group_ends {
                    break;
                }
                self.poll_single_repo(&repo, &mut ctx);
            }
        }
    }

    #[must_use]
    pub fn has_due_repo(&self, rate_limits: &RepoRateLimits, now: Instant) -> bool {
        self.schedule.has_due_repo(rate_limits, now)
    }

    /// The queued jobs that the last poll read, for VM starts. An aborted, rate-limited or
    /// newly failing poll keeps the jobs of the poll before it.
    #[must_use]
    pub fn queued_demand(&self) -> BTreeMap<RepoKey, QueuedDemand> {
        self.trackers
            .iter()
            .map(|(repo, tracker)| (repo.clone(), tracker.queued.clone()))
            .collect()
    }

    /// The queued jobs of the active runs, each run as last read. A poll that stops early or has a
    /// newly failed read keeps the jobs of the poll before it.
    #[must_use]
    pub fn known_demand(&self) -> BTreeMap<RepoKey, QueuedDemand> {
        self.trackers
            .iter()
            .map(|(repo, tracker)| (repo.clone(), tracker.known_queued.clone()))
            .collect()
    }

    /// When the poll that read the queued jobs of a repository started.
    #[must_use]
    pub fn queue_read_times(&self) -> BTreeMap<RepoKey, Instant> {
        self.trackers
            .iter()
            .filter_map(|(repo, tracker)| Some((repo.clone(), tracker.queue_read_at?)))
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
                let count = if tracker.queued_stale
                    || rate_limits.is_limited(repo, now)
                    || self.schedule.refresh_is_due(repo, now)
                {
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
        }
        self.schedule.request_refresh(repo, now);
    }

    #[must_use]
    pub fn serves(&self, repo: &RepoKey) -> bool {
        self.trackers.contains_key(repo)
    }

    pub fn remove_repo(&mut self, repo: &RepoKey) {
        self.schedule.remove(repo);
        self.trackers.remove(repo);
    }

    pub fn request_refresh(&mut self, repo: &RepoKey, at: Instant) {
        self.schedule.request_refresh(repo, at);
    }

    fn poll_single_repo(&mut self, repo: &RepoKey, ctx: &mut PollContext<'_>) {
        let mut saw_update = false;
        let mut polled_runs = false;
        let mut polled_fallback = false;
        let started = ctx.clock.now();
        let refresh_was_due = self.schedule.refresh_is_due(repo, started);

        if self.schedule.poll_is_due(repo, started) {
            match ctx.api.poll_runs(repo, None, ctx.abort) {
                Ok(PollResult::Runs(runs)) => {
                    polled_runs = true;
                    saw_update = true;
                    if let Some(tracker) = self.trackers.get_mut(repo) {
                        tracker.recent_active_run_ids = active_run_ids(runs);
                    }
                }
                Ok(PollResult::NotModified) => polled_runs = true,
                Ok(PollResult::RateLimited { retry_after }) => {
                    record_rate_limit(&mut self.trackers, repo, retry_after, ctx);
                    return;
                }
                Err(err) => {
                    if !ctx.abort.load(Ordering::Acquire) {
                        let done = ctx.clock.now();
                        if refresh_was_due || self.schedule.refresh_is_due(repo, done) {
                            mark_queued_stale(&mut self.trackers, repo);
                        }
                        self.schedule.record_poll_error(repo, done);
                        eprintln!("aegis-runner: poll_runs failed for {repo}: {err}");
                    }
                    return;
                }
            }
        }

        let fallback_due = self.schedule.fallback_is_due(repo, ctx.clock.now());
        if fallback_due && !ctx.abort.load(Ordering::Acquire) {
            match poll_fallback_runs(repo, ctx.api, ctx.abort) {
                FallbackOutcome::Complete(fallback_ids) => {
                    polled_fallback = true;
                    saw_update = true;
                    if let Some(tracker) = self.trackers.get_mut(repo) {
                        tracker.fallback_active_run_ids = fallback_ids;
                        tracker.partial_fallback_run_ids.clear();
                    }
                }
                FallbackOutcome::Partial(found_ids) => {
                    polled_fallback = true;
                    if let Some(tracker) = self.trackers.get_mut(repo)
                        && !found_ids.is_empty()
                    {
                        tracker.partial_fallback_run_ids = found_ids;
                    }
                }
                FallbackOutcome::RateLimited { retry_after } => {
                    record_rate_limit(&mut self.trackers, repo, retry_after, ctx);
                    return;
                }
                FallbackOutcome::Aborted => return,
            }
        }

        let Some(tracker) = self.trackers.get_mut(repo) else {
            return;
        };
        let active = tracker.active_run_ids();
        if !active.is_empty() {
            self.schedule.record_active_run(repo, ctx.clock.now());
        }
        let read_jobs = saw_update
            || refresh_was_due
            || tracker.queued_stale
            || (!active.is_empty() && self.schedule.jobs_poll_is_due(repo, ctx.clock.now()));
        if read_jobs {
            if refresh_job_demand(&self.runner_labels, tracker, repo, &active, ctx) {
                tracker.queue_read_at = Some(started);
            } else if refresh_was_due {
                tracker.queued_stale = true;
            }
        }
        let done = ctx.clock.now();
        if !ctx.abort.load(Ordering::Acquire) && !ctx.rate_limits.is_limited(repo, done) {
            if read_jobs {
                self.schedule.record_jobs_poll(repo, done);
            }
            if polled_runs {
                self.schedule.record_poll(repo, started, done);
            }
            if polled_fallback {
                self.schedule.record_fallback(repo, done);
            }
        }
    }
}

/// Returns whether the poll read the queued jobs.
fn refresh_job_demand(
    runner_labels: &[String],
    tracker: &mut RepoPollTracker,
    repo: &RepoKey,
    active: &BTreeSet<u64>,
    ctx: &mut PollContext<'_>,
) -> bool {
    let runs = tracker.known_jobs.start_poll(active);
    let least_runs = 2 * ctx.slots.len().max(1);
    for (runs_read, run_id) in runs.into_iter().enumerate() {
        if ctx.abort.load(Ordering::Acquire) {
            return false;
        }
        if runs_read >= least_runs && ctx.clock.now() >= ctx.group_ends {
            break;
        }
        match ctx.api.list_run_jobs(repo, run_id, ctx.abort) {
            Ok(jobs) => tracker.known_jobs.record(run_id, jobs, runner_labels),
            Err(err) => {
                if let Some(rl) = err.downcast_ref::<RateLimitedError>() {
                    let done = ctx.clock.now();
                    ctx.rate_limits.record(repo, done, rl.retry_after);
                    tracker.queued_stale = true;
                    return false;
                }
                tracker.known_jobs.record_failure(run_id);
                if !ctx.abort.load(Ordering::Acquire) {
                    eprintln!("aegis-runner: list_run_jobs failed for {repo} run {run_id}: {err}");
                }
            }
        }
    }
    if tracker.known_jobs.has_new_failure() {
        return false;
    }
    let known = aggregate_jobs(tracker.known_jobs.jobs(), runner_labels);
    for (runner_name, job) in &known.non_queued_jobs {
        for slot in ctx.slots.iter_mut() {
            slot.observe_job(runner_name, job);
        }
    }
    for job_id in known
        .jobs_without_created_at
        .difference(&tracker.jobs_without_created_at)
    {
        eprintln!("aegis-runner: job {job_id} of {repo} has no valid created_at");
    }
    let just_read = tracker.known_jobs.jobs_read_in_this_poll();
    tracker.queued = aggregate_jobs(just_read, runner_labels).queued;
    tracker.queued_stale = false;
    tracker.known_queued = known.queued;
    tracker.jobs_without_created_at = known.jobs_without_created_at;
    true
}

fn record_rate_limit(
    trackers: &mut BTreeMap<RepoKey, RepoPollTracker>,
    repo: &RepoKey,
    retry_after: Duration,
    ctx: &mut PollContext<'_>,
) {
    ctx.rate_limits.record(repo, ctx.clock.now(), retry_after);
    mark_queued_stale(trackers, repo);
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
            Ok(PollResult::Runs(runs)) => discovered.extend(active_run_ids(runs)),
            Ok(PollResult::RateLimited { retry_after }) => {
                return FallbackOutcome::RateLimited { retry_after };
            }
            Ok(PollResult::NotModified) => both_succeeded = false,
            Err(err) => {
                both_succeeded = false;
                if !abort.load(Ordering::Acquire) {
                    eprintln!("aegis-runner: fallback poll ({status}) failed for {repo}: {err}");
                }
                if let Ok(incomplete) = err.downcast::<IncompleteRunsError>() {
                    discovered.extend(active_run_ids(incomplete.runs));
                }
            }
        }
    }
    if both_succeeded {
        FallbackOutcome::Complete(discovered)
    } else {
        FallbackOutcome::Partial(discovered)
    }
}

fn active_run_ids(runs: Vec<WorkflowRun>) -> BTreeSet<u64> {
    runs.into_iter()
        .filter(WorkflowRun::is_active)
        .map(|run| run.id)
        .collect()
}
