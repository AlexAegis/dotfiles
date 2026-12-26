#[path = "common/supervisor_harness.rs"]
mod harness;
#[path = "common/mock_supervisor.rs"]
mod mock_supervisor;

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use github_runner::{
    config::{Config, RepoKey},
    github::{model::GitHubRunner, rest::DeleteRunnerResult},
    slot::state::SlotState,
    supervisor::{DrainSignals, SupervisorSettings},
    systemd_units::UnitActiveState,
};
use harness::{
    default_resources, make_sup, queued_run_and_jobs, single_slot_config, stale_runner, step_after,
};
use mock_supervisor::{
    FakeClock, MockApi, MockApiState, MockStorage, MockUnitsState, RecordingUnits, test_config,
};

fn two_repo_single_slot_config() -> Config {
    let mut cfg = test_config(&["repo-1", "repo-2"]);
    cfg.max_concurrent_vms = 1;
    cfg
}

#[test]
fn async_early_vm_exit_from_starting_backs_off_exponentially_until_running() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let drain = DrainSignals::default();
    let (runs, jobs) = queued_run_and_jobs(1);
    let mut api = MockApi::new(MockApiState {
        runs,
        jobs,
        ..MockApiState::default()
    });
    let api_state = Arc::clone(&api.state);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState {
        start_override: Some((UnitActiveState::Failed, false)),
        ..MockUnitsState::default()
    });
    let units_state = Arc::clone(&units.state);
    let storage = MockStorage::default();
    let mut sup = make_sup(
        two_repo_single_slot_config(),
        SupervisorSettings::default(),
        &clock,
        &mut api,
        &resources,
        &mut units,
        &storage,
    );

    sup.step(&sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);
    for _ in 0..10 {
        clock.advance(Duration::from_secs(1));
        sup.step(&sigterm, &drain);
    }
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);

    clock.advance(Duration::from_secs(1));
    sup.step(&sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().jit_calls, 2);

    clock.advance(Duration::from_secs(1));
    sup.step(&sigterm, &drain);
    clock.advance(Duration::from_secs(15));
    sup.step(&sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().jit_calls, 2);

    units_state.lock().unwrap().start_override = None;
    api_state.lock().unwrap().runners.push(GitHubRunner {
        id: 503,
        name: "aegis-vm-box-s0-6553f100-3".to_owned(),
        status: "online".to_owned(),
        busy: true,
    });
    clock.advance(Duration::from_secs(6));
    sup.step(&sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().jit_calls, 3);
    clock.advance(Duration::from_secs(4));
    sup.step(&sigterm, &drain);
    assert!(matches!(sup.slots()[0], SlotState::Running { .. }));
    assert!(units_state.lock().unwrap().inhibited);

    {
        let mut guard = units_state.lock().unwrap();
        guard.states.insert(
            "aegis-runner-vm@0.service".to_owned(),
            UnitActiveState::Inactive,
        );
        guard.start_override = Some((UnitActiveState::Failed, false));
    }
    clock.advance(Duration::from_secs(1));
    sup.step(&sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().jit_calls, 4);
    clock.advance(Duration::from_secs(1));
    sup.step(&sigterm, &drain);
    clock.advance(Duration::from_secs(10));
    sup.step(&sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().jit_calls, 5);
    assert_eq!(storage.prepared.lock().unwrap().len(), 5);
    assert_ne!(*storage.cleaned.lock().unwrap(), Vec::<usize>::new());
    assert_ne!(
        units_state.lock().unwrap().reset_failed,
        Vec::<String>::new()
    );
}

#[test]
fn waiting_for_pickup_early_inactive_and_failed_exits_back_off_both_repos() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let drain = DrainSignals::default();
    let (runs, jobs) = queued_run_and_jobs(1);
    let mut api = MockApi::new(MockApiState {
        runs,
        jobs,
        ..MockApiState::default()
    });
    let api_state = Arc::clone(&api.state);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let units_state = Arc::clone(&units.state);
    let storage = MockStorage::default();
    let mut sup = make_sup(
        two_repo_single_slot_config(),
        SupervisorSettings::default(),
        &clock,
        &mut api,
        &resources,
        &mut units,
        &storage,
    );

    sup.step(&sigterm, &drain);
    clock.advance(Duration::from_secs(1));
    sup.step(&sigterm, &drain);
    assert!(matches!(sup.slots()[0], SlotState::WaitingForPickup { .. }));

    units_state.lock().unwrap().states.insert(
        "aegis-runner-vm@0.service".to_owned(),
        UnitActiveState::Inactive,
    );
    for _ in 0..10 {
        clock.advance(Duration::from_secs(1));
        sup.step(&sigterm, &drain);
    }
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);

    clock.advance(Duration::from_secs(1));
    sup.step(&sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().jit_calls, 2);
    clock.advance(Duration::from_secs(1));
    sup.step(&sigterm, &drain);
    assert!(matches!(sup.slots()[0], SlotState::WaitingForPickup { .. }));

    units_state.lock().unwrap().states.insert(
        "aegis-runner-vm@0.service".to_owned(),
        UnitActiveState::Failed,
    );
    clock.advance(Duration::from_secs(1));
    sup.step(&sigterm, &drain);
    clock.advance(Duration::from_secs(19));
    sup.step(&sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().jit_calls, 2);

    clock.advance(Duration::from_secs(1));
    sup.step(&sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().jit_calls, 3);
    {
        let u = units_state.lock().unwrap();
        assert_eq!(u.started.len(), 3);
        assert_eq!(u.stopped, Vec::<String>::new());
        assert_eq!(u.killed, Vec::<String>::new());
    }
    {
        let a = api_state.lock().unwrap();
        assert_ne!(a.polled_repos.len(), 0);
        assert_eq!(a.deleted_ids, vec![501, 502]);
        assert_ne!(a.events, Vec::<String>::new());
    }
}

#[test]
fn host_local_prepare_and_start_unit_failures_back_off_second_repo() {
    let sigterm = AtomicBool::new(false);
    let drain = DrainSignals::default();
    let (runs, jobs) = queued_run_and_jobs(1);
    let resources = default_resources();

    let clock_prep = FakeClock::with_wall(1_700_000_000);
    let mut api_prep = MockApi::new(MockApiState {
        runs: runs.clone(),
        jobs: jobs.clone(),
        ..MockApiState::default()
    });
    let api_prep_state = Arc::clone(&api_prep.state);
    let mut units_prep = RecordingUnits::new(MockUnitsState::default());
    let storage_prep = MockStorage::default();
    storage_prep.fail_prepare.store(true, Ordering::Release);
    let mut sup_prep = make_sup(
        two_repo_single_slot_config(),
        SupervisorSettings::default(),
        &clock_prep,
        &mut api_prep,
        &resources,
        &mut units_prep,
        &storage_prep,
    );
    sup_prep.startup(&sigterm).unwrap();
    assert!(storage_prep.swept.load(Ordering::Acquire));
    sup_prep.step(&sigterm, &drain);
    assert_eq!(api_prep_state.lock().unwrap().jit_calls, 1);
    for _ in 0..9 {
        clock_prep.advance(Duration::from_secs(1));
        sup_prep.step(&sigterm, &drain);
    }
    assert_eq!(api_prep_state.lock().unwrap().jit_calls, 1);

    let clock_start = FakeClock::with_wall(1_700_000_000);
    let mut api_start = MockApi::new(MockApiState {
        runs,
        jobs,
        ..MockApiState::default()
    });
    let api_start_state = Arc::clone(&api_start.state);
    let mut units_start = RecordingUnits::new(MockUnitsState {
        fail_start: true,
        ..MockUnitsState::default()
    });
    let storage_start = MockStorage::default();
    let mut sup_start = make_sup(
        two_repo_single_slot_config(),
        SupervisorSettings::default(),
        &clock_start,
        &mut api_start,
        &resources,
        &mut units_start,
        &storage_start,
    );
    sup_start.step(&sigterm, &drain);
    assert_eq!(api_start_state.lock().unwrap().jit_calls, 1);
    for _ in 0..9 {
        clock_start.advance(Duration::from_secs(1));
        sup_start.step(&sigterm, &drain);
    }
    assert_eq!(api_start_state.lock().unwrap().jit_calls, 1);
}

#[test]
fn poller_rate_limits_defer_reaper_until_retry_after_expires() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let drain = DrainSignals::default();
    let (runs, jobs) = queued_run_and_jobs(1);
    let mut api = MockApi::new(MockApiState {
        runs,
        jobs,
        runners: vec![stale_runner(999)],
        delete_result: Ok(DeleteRunnerResult::Busy422),
        poll_rate_limit: Some(Duration::from_secs(60)),
        ..MockApiState::default()
    });
    let api_state = Arc::clone(&api.state);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let storage = MockStorage::default();
    let mut sup = make_sup(
        single_slot_config(),
        SupervisorSettings::default(),
        &clock,
        &mut api,
        &resources,
        &mut units,
        &storage,
    );

    sup.startup(&sigterm).unwrap();
    sup.step(&sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().deleted_ids, vec![999]);

    step_after(&mut sup, &clock, 15, &sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().deleted_ids, vec![999]);
    step_after(&mut sup, &clock, 44, &sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().deleted_ids, vec![999]);

    {
        let mut a = api_state.lock().unwrap();
        a.poll_rate_limit = None;
        a.jobs_rate_limit = Some(Duration::from_secs(50));
    }
    step_after(&mut sup, &clock, 1, &sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().deleted_ids, vec![999, 999]);
    step_after(&mut sup, &clock, 30, &sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().deleted_ids, vec![999, 999]);

    {
        let mut a = api_state.lock().unwrap();
        a.jobs_rate_limit = None;
        a.delete_result = Ok(DeleteRunnerResult::Deleted);
    }
    step_after(&mut sup, &clock, 20, &sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().deleted_ids, vec![999, 999, 999]);
}

#[test]
fn list_runners_rate_limits_throttle_same_step_without_stalling_sibling_repo() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let drain = DrainSignals::default();
    let repo1 = RepoKey {
        owner: "example-org".to_owned(),
        name: "repo-1".to_owned(),
    };
    let repo2 = RepoKey {
        owner: "example-org".to_owned(),
        name: "repo-2".to_owned(),
    };
    let (runs, jobs) = queued_run_and_jobs(1);
    let runners_log = Arc::new(Mutex::new(Vec::new()));
    let mut api = MockApi::new(MockApiState {
        runs,
        jobs,
        runners: vec![stale_runner(999)],
        delete_result: Ok(DeleteRunnerResult::Busy422),
        list_runners_log: Some(Arc::clone(&runners_log)),
        ..MockApiState::default()
    });
    let api_state = Arc::clone(&api.state);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let storage = MockStorage::default();
    let mut sup = make_sup(
        test_config(&["repo-1", "repo-2"]),
        SupervisorSettings::default(),
        &clock,
        &mut api,
        &resources,
        &mut units,
        &storage,
    );

    sup.startup(&sigterm).unwrap();
    sup.step(&sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().deleted_ids, vec![999, 999]);
    step_after(&mut sup, &clock, 1, &sigterm, &drain);
    step_after(&mut sup, &clock, 6, &sigterm, &drain);
    step_after(&mut sup, &clock, 1, &sigterm, &drain);
    assert!(matches!(sup.slots()[0], SlotState::WaitingForPickup { .. }));
    assert!(matches!(sup.slots()[1], SlotState::WaitingForPickup { .. }));

    api_state
        .lock()
        .unwrap()
        .list_runners_rate_limits
        .insert(repo1.clone(), Duration::from_secs(60));
    let r1_polls = || {
        let a = api_state.lock().unwrap();
        a.polled_repos.iter().filter(|r| **r == repo1).count()
    };
    let r1_polls_at_8 = r1_polls();
    step_after(&mut sup, &clock, 7, &sigterm, &drain);
    assert!(matches!(sup.slots()[1], SlotState::WaitingForPickup { .. }));
    assert_eq!(api_state.lock().unwrap().deleted_ids, vec![999, 999, 999]);
    assert_eq!(r1_polls(), r1_polls_at_8);

    let r1_lists_at_15 = runners_log
        .lock()
        .unwrap()
        .iter()
        .filter(|r| **r == repo1)
        .count();
    let r2_lists_at_15 = runners_log
        .lock()
        .unwrap()
        .iter()
        .filter(|r| **r == repo2)
        .count();
    api_state.lock().unwrap().runners.push(GitHubRunner {
        id: 502,
        name: "aegis-vm-box-s1-1-502".to_owned(),
        status: "online".to_owned(),
        busy: true,
    });
    step_after(&mut sup, &clock, 3, &sigterm, &drain);
    assert!(matches!(sup.slots()[1], SlotState::Running { .. }));
    let r1_lists_at_18 = runners_log
        .lock()
        .unwrap()
        .iter()
        .filter(|r| **r == repo1)
        .count();
    let r2_lists_at_18 = runners_log
        .lock()
        .unwrap()
        .iter()
        .filter(|r| **r == repo2)
        .count();
    assert_eq!(r1_lists_at_18, r1_lists_at_15);
    assert_eq!(r2_lists_at_18, r2_lists_at_15 + 1);
}
