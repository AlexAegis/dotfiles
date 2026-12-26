use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

use crate::{config::RepoKey, github::rate_limit::RepoRateLimits};

const IN_USE_AFTER_A_RUN: Duration = Duration::from_hours(1);
const POLLS_PER_INTERVAL_IN_USE: u32 = 3;
const QUIET_FALLBACK_FACTOR: u32 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PollGroup {
    /// Repositories in use and those with a due refresh.
    First,
    Others,
}

#[derive(Debug)]
struct PollTimes {
    first: Instant,
    last_poll: Option<Instant>,
    last_fallback: Option<Instant>,
    fallback_not_before: Option<Instant>,
    last_jobs_poll: Option<Instant>,
    refresh_at: Option<Instant>,
    last_active_run: Option<Instant>,
}

impl PollTimes {
    fn is_in_use(&self, now: Instant) -> bool {
        self.last_active_run
            .is_some_and(|at| now < at + IN_USE_AFTER_A_RUN)
    }

    fn refresh_is_due(&self, now: Instant) -> bool {
        self.refresh_at.is_some_and(|at| now >= at)
    }

    fn group(&self, now: Instant) -> PollGroup {
        if self.is_in_use(now) || self.refresh_is_due(now) {
            PollGroup::First
        } else {
            PollGroup::Others
        }
    }
}

/// When the runs of each repository are read. A repository is in use while it has an active run
/// and for an hour after that. Its runs are read three times per poll interval, the runs of the
/// others once. The others need the lists of the fallback only every fourth time.
#[derive(Debug)]
pub struct PollSchedule {
    poll_interval: Duration,
    fallback_interval: Duration,
    times: BTreeMap<RepoKey, PollTimes>,
}

impl PollSchedule {
    #[must_use]
    pub fn new(
        repos: &[RepoKey],
        poll_interval_secs: u64,
        fallback_interval_secs: u64,
        now: Instant,
    ) -> Self {
        let poll_secs = poll_interval_secs.max(1);
        let poll_interval = Duration::from_secs(poll_secs);
        let fallback_interval = Duration::from_secs(fallback_interval_secs.max(1));
        let repo_count = repos.len().max(1);
        let stagger_step = if (repo_count as u64) <= poll_secs {
            Duration::from_secs(poll_secs / (repo_count as u64))
        } else {
            poll_interval / u32::try_from(repo_count).unwrap_or(u32::MAX)
        };
        let times = repos.iter().enumerate().map(|(idx, repo)| {
            let offset = stagger_step.saturating_mul(u32::try_from(idx).unwrap_or(u32::MAX));
            let times = PollTimes {
                first: now + offset,
                last_poll: None,
                last_fallback: None,
                fallback_not_before: None,
                last_jobs_poll: None,
                refresh_at: None,
                last_active_run: None,
            };
            (repo.clone(), times)
        });
        Self {
            poll_interval,
            fallback_interval,
            times: times.collect(),
        }
    }

    /// The due repositories of a group: a due refresh first, then the longest due.
    #[must_use]
    pub fn due_repos(
        &self,
        group: PollGroup,
        rate_limits: &RepoRateLimits,
        now: Instant,
    ) -> Vec<RepoKey> {
        let mut due: Vec<_> = self
            .times
            .iter()
            .filter(|(repo, times)| times.group(now) == group && !rate_limits.is_limited(repo, now))
            .filter_map(|(repo, times)| {
                let since = self
                    .next_poll(times, now)
                    .min(self.next_fallback(times, now));
                (now >= since).then_some((!times.refresh_is_due(now), since, repo))
            })
            .collect();
        due.sort();
        due.into_iter().map(|(_, _, repo)| repo.clone()).collect()
    }

    #[must_use]
    pub fn has_due_repo(&self, rate_limits: &RepoRateLimits, now: Instant) -> bool {
        self.times.iter().any(|(repo, times)| {
            !rate_limits.is_limited(repo, now)
                && now
                    >= self
                        .next_poll(times, now)
                        .min(self.next_fallback(times, now))
        })
    }

    #[must_use]
    pub fn poll_is_due(&self, repo: &RepoKey, now: Instant) -> bool {
        self.times
            .get(repo)
            .is_some_and(|times| now >= self.next_poll(times, now))
    }

    #[must_use]
    pub fn fallback_is_due(&self, repo: &RepoKey, now: Instant) -> bool {
        self.times
            .get(repo)
            .is_some_and(|times| now >= self.next_fallback(times, now))
    }

    #[must_use]
    pub fn refresh_is_due(&self, repo: &RepoKey, now: Instant) -> bool {
        self.times
            .get(repo)
            .is_some_and(|times| times.refresh_is_due(now))
    }

    #[must_use]
    pub fn jobs_poll_is_due(&self, repo: &RepoKey, now: Instant) -> bool {
        self.times.get(repo).is_some_and(|times| {
            times
                .last_jobs_poll
                .is_none_or(|last| now >= last + self.poll_interval)
        })
    }

    pub fn request_refresh(&mut self, repo: &RepoKey, at: Instant) {
        if let Some(times) = self.times.get_mut(repo) {
            times.refresh_at = Some(times.refresh_at.map_or(at, |earlier| earlier.min(at)));
        }
    }

    pub fn record_poll(&mut self, repo: &RepoKey, started: Instant, done: Instant) {
        if let Some(times) = self.times.get_mut(repo) {
            times.last_poll = Some(done);
            times.refresh_at = times.refresh_at.filter(|at| *at > started);
        }
    }

    pub fn record_poll_error(&mut self, repo: &RepoKey, done: Instant) {
        let poll_interval = self.poll_interval;
        let fallback_interval = self.fallback_interval;
        if let Some(times) = self.times.get_mut(repo) {
            times.last_poll = Some(done);
            times.refresh_at = times.refresh_at.filter(|at| *at > done);
            let next = next_poll_for(times, poll_interval, done);
            if done >= next_fallback_for(times, fallback_interval, done) {
                times.fallback_not_before = Some(next);
            }
        }
    }

    pub fn record_fallback(&mut self, repo: &RepoKey, done: Instant) {
        if let Some(times) = self.times.get_mut(repo) {
            times.last_fallback = Some(done);
            times.fallback_not_before = None;
        }
    }

    pub fn record_jobs_poll(&mut self, repo: &RepoKey, done: Instant) {
        if let Some(times) = self.times.get_mut(repo) {
            times.last_jobs_poll = Some(done);
        }
    }

    pub fn record_active_run(&mut self, repo: &RepoKey, now: Instant) {
        if let Some(times) = self.times.get_mut(repo) {
            times.last_active_run = Some(now);
        }
    }

    pub fn remove(&mut self, repo: &RepoKey) {
        self.times.remove(repo);
    }

    fn next_poll(&self, times: &PollTimes, now: Instant) -> Instant {
        next_poll_for(times, self.poll_interval, now)
    }

    fn next_fallback(&self, times: &PollTimes, now: Instant) -> Instant {
        next_fallback_for(times, self.fallback_interval, now)
    }
}

fn next_poll_for(times: &PollTimes, poll_interval: Duration, now: Instant) -> Instant {
    let interval = if times.is_in_use(now) {
        poll_interval / POLLS_PER_INTERVAL_IN_USE
    } else {
        poll_interval
    };
    let regular = times.last_poll.map_or(times.first, |last| last + interval);
    times.refresh_at.map_or(regular, |at| at.min(regular))
}

fn next_fallback_for(times: &PollTimes, fallback_interval: Duration, now: Instant) -> Instant {
    let interval = if times.is_in_use(now) {
        fallback_interval
    } else {
        fallback_interval.saturating_mul(QUIET_FALLBACK_FACTOR)
    };
    let regular = times
        .last_fallback
        .map_or(times.first, |last| last + interval);
    times
        .fallback_not_before
        .map_or(regular, |not_before| regular.max(not_before))
}
