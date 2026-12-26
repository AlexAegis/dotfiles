use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Mutex, atomic::AtomicBool},
    time::{Duration, Instant},
};

use anyhow::{Result, bail};
use github_runner::{
    clock::Clock,
    config::RepoKey,
    github::{
        model::{GitHubRunner, JitConfigResponse, WorkflowJob},
        rate_limit::RepoRateLimits,
        rest::{DeleteRunnerResult, GitHubApi, PollResult},
        visibility::RepoVisibility,
    },
    reaper::ReaperQueue,
    reconcile::StaleRunnerScanner,
};

struct StepClock {
    now: Mutex<Instant>,
}

impl StepClock {
    fn new() -> Self {
        Self {
            now: Mutex::new(Instant::now()),
        }
    }

    fn advance(&self, delta: Duration) {
        *self.now.lock().unwrap() += delta;
    }
}

impl Clock for StepClock {
    fn now(&self) -> Instant {
        *self.now.lock().unwrap()
    }
    fn wall_unix_secs(&self) -> u64 {
        1_700_000_000
    }
    fn sleep(&self, duration: Duration) {
        *self.now.lock().unwrap() += duration;
    }
}

struct TimedScanApi<'a> {
    clock: &'a StepClock,
    delay: Duration,
    runners: BTreeMap<RepoKey, Vec<GitHubRunner>>,
    listed: Vec<RepoKey>,
}

impl GitHubApi for TimedScanApi<'_> {
    fn preflight(&mut self, _repo: &RepoKey, _abort: &AtomicBool) -> Result<RepoVisibility> {
        Ok(RepoVisibility::Private)
    }
    fn poll_runs(
        &mut self,
        _repo: &RepoKey,
        _status: Option<&str>,
        _abort: &AtomicBool,
    ) -> Result<PollResult> {
        Ok(PollResult::NotModified)
    }
    fn list_run_jobs(
        &mut self,
        _repo: &RepoKey,
        _run_id: u64,
        _abort: &AtomicBool,
    ) -> Result<Vec<WorkflowJob>> {
        Ok(Vec::new())
    }
    fn list_runners(&mut self, repo: &RepoKey, _abort: &AtomicBool) -> Result<Vec<GitHubRunner>> {
        self.clock.advance(self.delay);
        self.listed.push(repo.clone());
        Ok(self.runners.get(repo).cloned().unwrap_or_default())
    }
    fn generate_jitconfig(
        &mut self,
        _repo: &RepoKey,
        _runner_name: &str,
        _labels: &[String],
        _abort: &AtomicBool,
    ) -> Result<JitConfigResponse> {
        bail!("unused")
    }
    fn delete_runner(
        &mut self,
        _repo: &RepoKey,
        _runner_id: u64,
        _abort: &AtomicBool,
    ) -> Result<DeleteRunnerResult> {
        Ok(DeleteRunnerResult::Deleted)
    }
}

fn repos(count: usize) -> Vec<RepoKey> {
    (0..count)
        .map(|idx| RepoKey {
            owner: "example-org".to_owned(),
            name: format!("repo-{idx:02}"),
        })
        .collect()
}

#[test]
fn should_scan_every_repository_in_one_shot_reconcile_past_one_second() {
    let all = repos(50);
    let last = all[49].clone();
    let clock = StepClock::new();
    let abort = AtomicBool::new(false);
    let mut reaper = ReaperQueue::default();
    let mut rate_limits = RepoRateLimits::default();
    let mut api = TimedScanApi {
        clock: &clock,
        delay: Duration::from_millis(300),
        runners: BTreeMap::from([(
            last,
            vec![GitHubRunner {
                id: 42,
                name: "aegis-vm-box-s0-1-1".to_owned(),
                status: "offline".to_owned(),
                busy: false,
            }],
        )]),
        listed: Vec::new(),
    };
    let mut scanner = StaleRunnerScanner::new(all.clone(), "box".to_owned(), Duration::ZERO);
    let failures = scanner.scan_all(
        &mut api,
        &mut reaper,
        &BTreeSet::new(),
        &mut rate_limits,
        &clock,
        &abort,
    );
    assert_eq!(failures, 0);
    assert_eq!(api.listed, all);
    assert_eq!(reaper.len(), 1);
}

#[test]
fn should_visit_every_repository_longest_due_first_without_starving_tail() {
    let all = repos(20);
    let clock = StepClock::new();
    let abort = AtomicBool::new(false);
    let mut reaper = ReaperQueue::default();
    let mut rate_limits = RepoRateLimits::default();
    let mut api = TimedScanApi {
        clock: &clock,
        delay: Duration::from_secs(4),
        runners: BTreeMap::new(),
        listed: Vec::new(),
    };
    let mut scanner =
        StaleRunnerScanner::new(all.clone(), "box".to_owned(), Duration::from_secs(30));
    for _ in 0..50 {
        scanner.scan_due(
            &mut api,
            &mut reaper,
            &BTreeSet::new(),
            &mut rate_limits,
            &clock,
            &abort,
        );
        clock.advance(Duration::from_secs(1));
    }
    let visited: BTreeSet<RepoKey> = api.listed.iter().cloned().collect();
    let expected: BTreeSet<RepoKey> = all.iter().cloned().collect();
    assert_eq!(visited, expected);
}
