use std::{
    collections::BTreeSet,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Result, bail};
use github_runner::{
    clock::Clock,
    config::RepoKey,
    github::{
        http::RateLimitedError,
        model::{GitHubRunner, JitConfigResponse, WorkflowJob},
        rate_limit::RepoRateLimits,
        rest::{DeleteRunnerResult, GitHubApi, PollResult},
        visibility::RepoVisibility,
    },
    reaper::ReaperQueue,
    reconcile::{StaleRunnerScanner, check_base_image_warning, reconcile_host_only},
    slot_files::SlotStorage,
    systemd_units::{ServiceStatus, UnitActiveState, UnitControl},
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

struct StubUnits {
    active_units: Mutex<Vec<String>>,
    stop_clears: bool,
    kill_clears: bool,
    stopped: Mutex<Vec<String>>,
    killed: Mutex<Vec<String>>,
    reset_failed: Mutex<Vec<String>>,
}

impl StubUnits {
    fn new(unit: &str, stop_clears: bool, kill_clears: bool) -> Self {
        Self {
            active_units: Mutex::new(vec![unit.to_owned()]),
            stop_clears,
            kill_clears,
            stopped: Mutex::new(Vec::new()),
            killed: Mutex::new(Vec::new()),
            reset_failed: Mutex::new(Vec::new()),
        }
    }
}

impl UnitControl for StubUnits {
    fn memory_max_bytes(&self, _unit_name: &str) -> Result<u64> {
        Ok(0)
    }
    fn list_active_vm_units(&self) -> Result<Vec<String>> {
        Ok(self.active_units.lock().unwrap().clone())
    }
    fn unit_status(&self, _unit_name: &str) -> Result<ServiceStatus> {
        Ok(ServiceStatus {
            active_state: UnitActiveState::Inactive,
            main_pid: 0,
            has_pending_job: false,
        })
    }
    fn start_unit(&self, _unit_name: &str) -> Result<()> {
        Ok(())
    }
    fn stop_unit(&self, unit_name: &str) -> Result<()> {
        self.stopped.lock().unwrap().push(unit_name.to_owned());
        if self.stop_clears {
            self.active_units.lock().unwrap().retain(|u| u != unit_name);
        }
        Ok(())
    }
    fn kill_unit(&self, unit_name: &str, _signal: i32) -> Result<()> {
        self.killed.lock().unwrap().push(unit_name.to_owned());
        if self.kill_clears {
            self.active_units.lock().unwrap().retain(|u| u != unit_name);
        }
        Ok(())
    }
    fn reset_failed_unit(&self, unit_name: &str) -> Result<()> {
        self.reset_failed.lock().unwrap().push(unit_name.to_owned());
        Ok(())
    }
    fn inhibit_sleep(&mut self, _why: &str) -> Result<()> {
        Ok(())
    }
    fn release_sleep_inhibit(&mut self) {}
}

struct StubStorage {
    swept: AtomicBool,
    base_image_age: Result<Option<u64>, String>,
}

impl Default for StubStorage {
    fn default() -> Self {
        Self {
            swept: AtomicBool::new(false),
            base_image_age: Ok(Some(5)),
        }
    }
}

impl SlotStorage for StubStorage {
    fn prepare_slot(&self, _slot: usize, _jit: &str, _disk: u64) -> Result<()> {
        Ok(())
    }
    fn clean_slot(&self, _slot: usize) -> Result<()> {
        Ok(())
    }
    fn sweep_all_slots(&self) -> Result<()> {
        self.swept.store(true, Ordering::Release);
        Ok(())
    }
    fn base_image_age_days(&self, _now: u64) -> Result<Option<u64>> {
        match &self.base_image_age {
            Ok(days) => Ok(*days),
            Err(msg) => bail!("{msg}"),
        }
    }
}

#[test]
fn reconcile_host_only_aborts_sweep_on_stuck_unit_resets_killed_and_respects_abort() {
    let clock = StepClock::new();
    let abort = AtomicBool::new(false);

    let mut stuck_units = StubUnits::new("aegis-runner-vm@0.service", false, false);
    let stuck_storage = StubStorage::default();
    let err = reconcile_host_only(&mut stuck_units, &stuck_storage, &clock, &abort).unwrap_err();
    assert!(err.to_string().contains("stayed active after SIGKILL"));
    assert!(!stuck_storage.swept.load(Ordering::Acquire));
    assert_eq!(
        *stuck_units.stopped.lock().unwrap(),
        vec!["aegis-runner-vm@0.service".to_owned()]
    );
    assert_eq!(
        *stuck_units.killed.lock().unwrap(),
        vec!["aegis-runner-vm@0.service".to_owned()]
    );

    let mut killed_units = StubUnits::new("aegis-runner-vm@0.service", false, true);
    let killed_storage = StubStorage::default();
    reconcile_host_only(&mut killed_units, &killed_storage, &clock, &abort).unwrap();
    assert!(killed_storage.swept.load(Ordering::Acquire));
    assert_eq!(
        *killed_units.reset_failed.lock().unwrap(),
        vec!["aegis-runner-vm@0.service".to_owned()]
    );

    let abort_early = AtomicBool::new(true);
    let mut abort_units = StubUnits::new("aegis-runner-vm@0.service", true, true);
    let abort_storage = StubStorage::default();
    let abort_err =
        reconcile_host_only(&mut abort_units, &abort_storage, &clock, &abort_early).unwrap_err();
    assert!(abort_err.to_string().contains("aborted by shutdown signal"));
    assert!(!abort_storage.swept.load(Ordering::Acquire));
}

#[test]
fn check_base_image_warning_reports_fresh_stale_missing_and_error() {
    let clock = StepClock::new();
    let fresh = StubStorage {
        base_image_age: Ok(Some(45)),
        ..StubStorage::default()
    };
    assert!(!check_base_image_warning(&fresh, &clock));

    let stale = StubStorage {
        base_image_age: Ok(Some(46)),
        ..StubStorage::default()
    };
    assert!(check_base_image_warning(&stale, &clock));

    let missing = StubStorage {
        base_image_age: Ok(None),
        ..StubStorage::default()
    };
    assert!(check_base_image_warning(&missing, &clock));

    let unreadable = StubStorage {
        base_image_age: Err("EACCES".to_owned()),
        ..StubStorage::default()
    };
    assert!(check_base_image_warning(&unreadable, &clock));
}

struct StaleScanApi {
    listed_repos: Vec<RepoKey>,
    rate_limited_repo: RepoKey,
    error_repo: Option<RepoKey>,
    abort_on_repo: Option<RepoKey>,
}

impl GitHubApi for StaleScanApi {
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
    fn list_runners(&mut self, repo: &RepoKey, abort: &AtomicBool) -> Result<Vec<GitHubRunner>> {
        self.listed_repos.push(repo.clone());
        if self.abort_on_repo.as_ref() == Some(repo) {
            abort.store(true, Ordering::Release);
            bail!("aborted during list_runners");
        }
        if self.error_repo.as_ref() == Some(repo) {
            bail!("HTTP 502 Bad Gateway");
        }
        if *repo == self.rate_limited_repo {
            return Err(RateLimitedError {
                retry_after: Duration::from_secs(35),
            }
            .into());
        }
        Ok(Vec::new())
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

fn repo(name: &str) -> RepoKey {
    RepoKey {
        owner: "example-org".to_owned(),
        name: name.to_owned(),
    }
}

#[test]
fn stale_runner_scanner_skips_rate_limited_repos_and_tracks_per_repo_schedules() {
    let repo1 = repo("repo-1");
    let repo2 = repo("repo-2");
    let clock = StepClock::new();
    let t0 = clock.now();
    let abort = AtomicBool::new(false);
    let mut reaper = ReaperQueue::default();
    let mut api = StaleScanApi {
        listed_repos: Vec::new(),
        rate_limited_repo: repo2.clone(),
        error_repo: None,
        abort_on_repo: None,
    };
    let mut rate_limits = RepoRateLimits::default();
    rate_limits.record(&repo1, t0, Duration::from_secs(60));
    let mut scanner = StaleRunnerScanner::new(
        vec![repo1.clone(), repo2.clone()],
        "box".to_owned(),
        Duration::from_secs(600),
    );
    scanner.scan_due(
        &mut api,
        &mut reaper,
        &BTreeSet::new(),
        &mut rate_limits,
        &clock,
        &abort,
    );
    assert_eq!(api.listed_repos, vec![repo2.clone()]);
    assert_eq!(
        rate_limits.deadline(&repo2, t0),
        Some(t0 + Duration::from_secs(35))
    );
    assert_eq!(
        rate_limits.deadline(&repo1, t0),
        Some(t0 + Duration::from_secs(60))
    );

    clock.advance(Duration::from_secs(34));
    scanner.scan_due(
        &mut api,
        &mut reaper,
        &BTreeSet::new(),
        &mut rate_limits,
        &clock,
        &abort,
    );
    assert_eq!(api.listed_repos, vec![repo2.clone()]);

    api.rate_limited_repo = repo("none");
    clock.advance(Duration::from_secs(1));
    scanner.scan_due(
        &mut api,
        &mut reaper,
        &BTreeSet::new(),
        &mut rate_limits,
        &clock,
        &abort,
    );
    assert_eq!(api.listed_repos, vec![repo2.clone(), repo2.clone()]);

    clock.advance(Duration::from_secs(25));
    scanner.scan_due(
        &mut api,
        &mut reaper,
        &BTreeSet::new(),
        &mut rate_limits,
        &clock,
        &abort,
    );
    assert_eq!(api.listed_repos, vec![repo2.clone(), repo2, repo1]);
}

#[test]
fn stale_runner_scanner_counts_list_and_rate_limit_failures_excluding_abort() {
    let repo1 = repo("repo-1");
    let repo2 = repo("repo-2");
    let repo3 = repo("repo-3");
    let clock = StepClock::new();
    let abort = AtomicBool::new(false);
    let mut reaper = ReaperQueue::default();
    let mut rate_limits = RepoRateLimits::default();
    let mut api = StaleScanApi {
        listed_repos: Vec::new(),
        rate_limited_repo: repo2.clone(),
        error_repo: Some(repo1.clone()),
        abort_on_repo: None,
    };
    let mut scanner = StaleRunnerScanner::new(
        vec![repo1.clone(), repo2.clone(), repo3.clone()],
        "box".to_owned(),
        Duration::from_secs(60),
    );
    let failures = scanner.scan_due(
        &mut api,
        &mut reaper,
        &BTreeSet::new(),
        &mut rate_limits,
        &clock,
        &abort,
    );
    assert_eq!(failures, 2);

    let mut abort_api = StaleScanApi {
        listed_repos: Vec::new(),
        rate_limited_repo: repo3,
        error_repo: None,
        abort_on_repo: Some(repo1.clone()),
    };
    let mut abort_scanner =
        StaleRunnerScanner::new(vec![repo1, repo2], "box".to_owned(), Duration::ZERO);
    let abort_failures = abort_scanner.scan_due(
        &mut abort_api,
        &mut reaper,
        &BTreeSet::new(),
        &mut RepoRateLimits::default(),
        &clock,
        &abort,
    );
    assert_eq!(abort_failures, 0);
    assert!(abort.load(Ordering::Acquire));

    let pre_aborted = abort_scanner.scan_due(
        &mut abort_api,
        &mut reaper,
        &BTreeSet::new(),
        &mut RepoRateLimits::default(),
        &clock,
        &abort,
    );
    assert_eq!(pre_aborted, 0);
    assert_eq!(abort_api.listed_repos.len(), 1);
}
