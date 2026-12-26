use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, atomic::AtomicBool},
    time::Duration,
};

use anyhow::{Result, bail};
use github_runner::{
    clock::Clock,
    config::RepoKey,
    github::{
        model::{GitHubRunner, JitConfigResponse, WorkflowJob},
        poller::RepoPoller,
        rate_limit::RepoRateLimits,
        rest::{DeleteRunnerResult, GitHubApi, PollResult},
        visibility::RepoVisibility,
    },
    slot::state::SlotState,
    supervisor::{DrainSignals, SupervisorSettings},
};

use crate::{
    harness::{
        default_resources, make_sup, queued_run_and_jobs, single_slot_config, stale_runner,
        step_after,
    },
    mock_supervisor::{
        FakeClock, MockApi, MockApiState, MockStorage, MockUnitsState, RecordingUnits, test_config,
    },
};

fn repo_key(name: &str) -> RepoKey {
    RepoKey {
        owner: "example-org".to_owned(),
        name: name.to_owned(),
    }
}

fn count_repo(log: &Arc<Mutex<Vec<RepoKey>>>, repo: &RepoKey) -> usize {
    log.lock().unwrap().iter().filter(|r| *r == repo).count()
}

#[test]
fn rate_limited_repo_stale_scan_does_not_amplify_healthy_sibling() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let drain = DrainSignals::default();
    let repo1 = repo_key("repo-1");
    let repo2 = repo_key("repo-2");
    let runners_log = Arc::new(Mutex::new(Vec::new()));
    let mut api = MockApi::new(MockApiState {
        list_runners_rate_limits: BTreeMap::from([(repo1.clone(), Duration::from_secs(5))]),
        list_runners_log: Some(Arc::clone(&runners_log)),
        ..MockApiState::default()
    });
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let storage = MockStorage::default();
    let settings = SupervisorSettings {
        stale_scan_interval: Duration::from_secs(600),
        ..SupervisorSettings::default()
    };
    let mut sup = make_sup(
        test_config(&["repo-1", "repo-2"]),
        settings,
        &clock,
        &mut api,
        &resources,
        &mut units,
        &storage,
    );

    sup.startup(&sigterm).unwrap();
    assert_eq!(count_repo(&runners_log, &repo1), 1);
    assert_eq!(count_repo(&runners_log, &repo2), 1);

    step_after(&mut sup, &clock, 5, &sigterm, &drain);
    step_after(&mut sup, &clock, 5, &sigterm, &drain);
    step_after(&mut sup, &clock, 5, &sigterm, &drain);

    assert_eq!(count_repo(&runners_log, &repo1), 4);
    assert_eq!(count_repo(&runners_log, &repo2), 1);
}

#[test]
fn poll_rate_limit_deferring_one_repo_stale_scan_does_not_rescan_sibling() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let drain = DrainSignals::default();
    let repo1 = repo_key("repo-1");
    let repo2 = repo_key("repo-2");
    let runners_log = Arc::new(Mutex::new(Vec::new()));
    let mut api = MockApi::new(MockApiState {
        list_runners_log: Some(Arc::clone(&runners_log)),
        ..MockApiState::default()
    });
    let api_state = Arc::clone(&api.state);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let storage = MockStorage::default();
    let settings = SupervisorSettings {
        stale_scan_interval: Duration::from_secs(600),
        ..SupervisorSettings::default()
    };
    let mut sup = make_sup(
        test_config(&["repo-1", "repo-2"]),
        settings,
        &clock,
        &mut api,
        &resources,
        &mut units,
        &storage,
    );

    sup.startup(&sigterm).unwrap();
    assert_eq!(count_repo(&runners_log, &repo1), 1);
    assert_eq!(count_repo(&runners_log, &repo2), 1);

    api_state
        .lock()
        .unwrap()
        .poll_rate_limits
        .insert(repo1.clone(), Duration::from_secs(11));
    step_after(&mut sup, &clock, 590, &sigterm, &drain);
    api_state.lock().unwrap().poll_rate_limits.clear();

    step_after(&mut sup, &clock, 10, &sigterm, &drain);
    assert_eq!(count_repo(&runners_log, &repo1), 1);
    assert_eq!(count_repo(&runners_log, &repo2), 2);

    step_after(&mut sup, &clock, 1, &sigterm, &drain);
    assert_eq!(count_repo(&runners_log, &repo1), 2);
    assert_eq!(count_repo(&runners_log, &repo2), 2);
}

#[test]
fn periodic_stale_scan_rate_limit_suppresses_due_reaper_entry_in_same_step() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let drain = DrainSignals::default();
    let repo1 = repo_key("repo-1");
    let mut api = MockApi::new(MockApiState {
        runners: vec![stale_runner(999)],
        delete_result: Ok(DeleteRunnerResult::Busy422),
        ..MockApiState::default()
    });
    let api_state = Arc::clone(&api.state);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let storage = MockStorage::default();
    let settings = SupervisorSettings {
        stale_scan_interval: Duration::from_secs(15),
        ..SupervisorSettings::default()
    };
    let mut sup = make_sup(
        single_slot_config(),
        settings,
        &clock,
        &mut api,
        &resources,
        &mut units,
        &storage,
    );

    sup.startup(&sigterm).unwrap();
    sup.step(&sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().deleted_ids, vec![999]);
    assert_eq!(api_state.lock().unwrap().polled_repos.len(), 1);

    {
        let mut a = api_state.lock().unwrap();
        a.list_runners_rate_limits
            .insert(repo1, Duration::from_secs(45));
        a.delete_result = Ok(DeleteRunnerResult::Deleted);
    }
    step_after(&mut sup, &clock, 15, &sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().deleted_ids, vec![999]);
    assert_eq!(api_state.lock().unwrap().polled_repos.len(), 1);

    step_after(&mut sup, &clock, 44, &sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().deleted_ids, vec![999]);
    assert_eq!(api_state.lock().unwrap().polled_repos.len(), 1);

    api_state.lock().unwrap().list_runners_rate_limits.clear();
    step_after(&mut sup, &clock, 1, &sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().deleted_ids, vec![999, 999]);
    assert_eq!(api_state.lock().unwrap().polled_repos.len(), 2);
}

struct FallbackInProgressRlApi {
    in_progress_rl: Duration,
}

impl GitHubApi for FallbackInProgressRlApi {
    fn preflight(&mut self, _repo: &RepoKey, _abort: &AtomicBool) -> Result<RepoVisibility> {
        Ok(RepoVisibility::Private)
    }
    fn poll_runs(
        &mut self,
        _repo: &RepoKey,
        status_filter: Option<&str>,
        _abort: &AtomicBool,
    ) -> Result<PollResult> {
        match status_filter {
            Some("queued") => Ok(PollResult::Runs(Vec::new())),
            Some("in_progress") => Ok(PollResult::RateLimited {
                retry_after: self.in_progress_rl,
            }),
            _ => Ok(PollResult::NotModified),
        }
    }
    fn list_run_jobs(
        &mut self,
        _repo: &RepoKey,
        _run_id: u64,
        _abort: &AtomicBool,
    ) -> Result<Vec<WorkflowJob>> {
        Ok(Vec::new())
    }
    fn list_runners(&mut self, _repo: &RepoKey, _abort: &AtomicBool) -> Result<Vec<GitHubRunner>> {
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

#[test]
fn fallback_poll_rate_limit_records_limit_hides_demand_and_defers_reaper() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let drain = DrainSignals::default();
    let repo1 = repo_key("repo-1");
    let mut cfg = single_slot_config();
    cfg.queued_fallback_secs = 30;
    let (runs, jobs) = queued_run_and_jobs(1);
    let mut api = MockApi::new(MockApiState {
        runs,
        runners: vec![stale_runner(999)],
        delete_result: Ok(DeleteRunnerResult::Busy422),
        ..MockApiState::default()
    });
    let api_state = Arc::clone(&api.state);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let storage = MockStorage::default();
    let mut sup = make_sup(
        cfg,
        SupervisorSettings::default(),
        &clock,
        &mut api,
        &resources,
        &mut units,
        &storage,
    );

    sup.startup(&sigterm).unwrap();
    sup.step(&sigterm, &drain);
    step_after(&mut sup, &clock, 15, &sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().deleted_ids, vec![999, 999]);

    {
        let mut a = api_state.lock().unwrap();
        a.jobs = jobs;
        a.fallback_rate_limits
            .insert(repo1.clone(), Duration::from_secs(60));
        a.delete_result = Ok(DeleteRunnerResult::Deleted);
    }
    step_after(&mut sup, &clock, 15, &sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().jit_calls, 0);

    step_after(&mut sup, &clock, 15, &sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().deleted_ids, vec![999, 999]);
    assert_eq!(api_state.lock().unwrap().jit_calls, 0);

    step_after(&mut sup, &clock, 44, &sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().deleted_ids, vec![999, 999]);

    api_state.lock().unwrap().fallback_rate_limits.clear();
    step_after(&mut sup, &clock, 1, &sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().deleted_ids, vec![999, 999, 999]);
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);

    let unit_clock = FakeClock::with_wall(1_700_000_000);
    let t0 = unit_clock.now();
    let mut poller = RepoPoller::new(
        vec![repo1.clone()],
        15,
        90,
        vec!["self-hosted".to_owned(), "aegis-vm".to_owned()],
        t0,
    );
    let mut slots = vec![SlotState::Idle];
    let mut rate_limits = RepoRateLimits::default();
    let mut unit_api = FallbackInProgressRlApi {
        in_progress_rl: Duration::from_secs(40),
    };
    poller.poll_due(
        &mut unit_api,
        &mut slots,
        &mut rate_limits,
        &unit_clock,
        &sigterm,
    );
    assert_eq!(
        rate_limits.deadline(&repo1, t0),
        Some(t0 + Duration::from_secs(40))
    );
    assert_eq!(poller.queued_counts(&rate_limits, t0).get(&repo1), Some(&0));
}

#[test]
fn should_hide_the_jobs_read_before_a_rate_limit_until_the_next_read() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let abort = AtomicBool::new(false);
    let repo1 = repo_key("repo-1");
    let labels = vec!["self-hosted".to_owned(), "aegis-vm".to_owned()];
    let (runs, jobs) = queued_run_and_jobs(1);
    let mut api = MockApi::new(MockApiState {
        runs,
        jobs,
        ..MockApiState::default()
    });
    let mut limits = RepoRateLimits::default();
    let mut poller = RepoPoller::new(vec![repo1.clone()], 15, 90, labels, clock.now());
    poller.poll_due(&mut api, &mut [], &mut limits, &clock, &abort);
    assert_eq!(poller.queued_counts(&limits, clock.now())[&repo1], 1);

    limits.record(&repo1, clock.now(), Duration::from_secs(60));
    poller.poll_due(&mut api, &mut [], &mut limits, &clock, &abort);
    clock.advance(Duration::from_secs(60));
    assert_eq!(poller.queued_counts(&limits, clock.now())[&repo1], 0);
    poller.poll_due(&mut api, &mut [], &mut limits, &clock, &abort);
    assert_eq!(poller.queued_counts(&limits, clock.now())[&repo1], 1);
}
