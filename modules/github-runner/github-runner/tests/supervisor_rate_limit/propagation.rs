use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use github_runner::{
    config::RepoKey,
    github::rest::DeleteRunnerResult,
    slot::state::{SlotDeadlines, SlotState},
    supervisor::{DrainSignals, SupervisorSettings},
    systemd_units::UnitActiveState,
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

fn pickup_settings(secs: u64) -> SupervisorSettings {
    SupervisorSettings {
        deadlines: SlotDeadlines {
            pickup: Duration::from_secs(secs),
            ..SlotDeadlines::default()
        },
        ..SupervisorSettings::default()
    }
}

#[test]
fn pickup_timeout_delete_rate_limit_defers_due_reaper_entry_in_same_step() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let drain = DrainSignals::default();
    let (runs, jobs) = queued_run_and_jobs(1);
    let mut api = MockApi::new(MockApiState {
        runs,
        jobs,
        runners: vec![stale_runner(999)],
        delete_result: Ok(DeleteRunnerResult::Busy422),
        ..MockApiState::default()
    });
    let api_state = Arc::clone(&api.state);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let units_state = Arc::clone(&units.state);
    let storage = MockStorage::default();
    let mut sup = make_sup(
        single_slot_config(),
        pickup_settings(10),
        &clock,
        &mut api,
        &resources,
        &mut units,
        &storage,
    );

    sup.startup(&sigterm).unwrap();
    assert!(storage.swept.load(Ordering::Acquire));
    sup.step(&sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().deleted_ids, vec![999]);
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);

    step_after(&mut sup, &clock, 5, &sigterm, &drain);
    assert!(matches!(sup.slots()[0], SlotState::WaitingForPickup { .. }));
    assert!(units_state.lock().unwrap().inhibited);

    let polls_before_limit = api_state.lock().unwrap().polled_repos.len();
    api_state.lock().unwrap().delete_result = Ok(DeleteRunnerResult::RateLimited {
        retry_after: Duration::from_secs(45),
    });
    step_after(&mut sup, &clock, 10, &sigterm, &drain);
    assert!(matches!(sup.slots()[0], SlotState::Stopping { .. }));
    {
        let u = units_state.lock().unwrap();
        assert_eq!(u.stopped, vec!["aegis-runner-vm@0.service".to_owned()]);
        assert_eq!(u.killed, Vec::<String>::new());
        assert_eq!(u.started.len(), 1);
        assert_ne!(u.reset_failed, Vec::<String>::new());
    }
    {
        let a = api_state.lock().unwrap();
        assert_eq!(a.deleted_ids, vec![999, 501]);
        assert_eq!(a.jit_calls, 1);
        assert_eq!(a.polled_repos.len(), polls_before_limit);
        assert_ne!(a.events, Vec::<String>::new());
    }

    units_state.lock().unwrap().states.insert(
        "aegis-runner-vm@0.service".to_owned(),
        UnitActiveState::Inactive,
    );
    step_after(&mut sup, &clock, 1, &sigterm, &drain);
    assert_eq!(sup.slots()[0], SlotState::Idle);
    assert!(!units_state.lock().unwrap().inhibited);

    step_after(&mut sup, &clock, 43, &sigterm, &drain);
    {
        let a = api_state.lock().unwrap();
        assert_eq!(a.deleted_ids, vec![999, 501]);
        assert_eq!(a.jit_calls, 1);
        assert_eq!(a.polled_repos.len(), polls_before_limit);
    }

    api_state.lock().unwrap().delete_result = Ok(DeleteRunnerResult::Deleted);
    step_after(&mut sup, &clock, 1, &sigterm, &drain);
    {
        let a = api_state.lock().unwrap();
        assert_eq!(a.deleted_ids, vec![999, 501, 501, 999]);
        assert_eq!(a.polled_repos.len(), polls_before_limit + 1);
        assert_eq!(a.jit_calls, 2);
    }
    assert_eq!(storage.prepared.lock().unwrap().len(), 2);
    assert_ne!(*storage.cleaned.lock().unwrap(), Vec::<usize>::new());
}

#[test]
fn short_reaper_rate_limit_throttles_poller_without_truncating_repo_backoff() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let drain = DrainSignals::default();
    let (runs, jobs) = queued_run_and_jobs(1);
    let mut api = MockApi::new(MockApiState {
        runs,
        jobs,
        runners: vec![stale_runner(999)],
        delete_result: Ok(DeleteRunnerResult::Busy422),
        jit_fail: true,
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
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);

    step_after(&mut sup, &clock, 10, &sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().jit_calls, 2);

    step_after(&mut sup, &clock, 5, &sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().deleted_ids, vec![999, 999]);
    assert_eq!(api_state.lock().unwrap().jit_calls, 2);

    step_after(&mut sup, &clock, 15, &sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().jit_calls, 3);

    let polls_before_limit = api_state.lock().unwrap().polled_repos.len();
    api_state.lock().unwrap().delete_result = Ok(DeleteRunnerResult::RateLimited {
        retry_after: Duration::from_secs(10),
    });
    step_after(&mut sup, &clock, 15, &sigterm, &drain);
    {
        let a = api_state.lock().unwrap();
        assert_eq!(a.deleted_ids, vec![999, 999, 999]);
        assert_eq!(a.polled_repos.len(), polls_before_limit);
        assert_eq!(a.jit_calls, 3);
    }

    step_after(&mut sup, &clock, 9, &sigterm, &drain);
    assert_eq!(
        api_state.lock().unwrap().polled_repos.len(),
        polls_before_limit
    );
    assert_eq!(api_state.lock().unwrap().jit_calls, 3);

    {
        let mut a = api_state.lock().unwrap();
        a.delete_result = Ok(DeleteRunnerResult::Deleted);
        a.jit_fail = false;
    }
    step_after(&mut sup, &clock, 1, &sigterm, &drain);
    {
        let a = api_state.lock().unwrap();
        assert_eq!(a.deleted_ids, vec![999, 999, 999, 999]);
        assert_eq!(a.polled_repos.len(), polls_before_limit + 1);
        assert_eq!(a.jit_calls, 3);
    }

    step_after(&mut sup, &clock, 14, &sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().jit_calls, 3);

    step_after(&mut sup, &clock, 1, &sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().jit_calls, 4);
}

#[test]
fn jit_rate_limit_defers_due_reaper_entry() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let drain = DrainSignals::default();
    let (runs, jobs) = queued_run_and_jobs(1);
    let runners_log = Arc::new(Mutex::new(Vec::new()));
    let mut api = MockApi::new(MockApiState {
        runs,
        jobs,
        runners: vec![stale_runner(999)],
        delete_result: Ok(DeleteRunnerResult::Busy422),
        jit_rate_limit: Some(Duration::from_secs(60)),
        list_runners_log: Some(Arc::clone(&runners_log)),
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
    assert_eq!(runners_log.lock().unwrap().len(), 1);
    sup.step(&sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().deleted_ids, vec![999]);
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);

    step_after(&mut sup, &clock, 15, &sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().deleted_ids, vec![999]);
    assert_eq!(api_state.lock().unwrap().polled_repos.len(), 1);
    assert_eq!(runners_log.lock().unwrap().len(), 1);

    step_after(&mut sup, &clock, 44, &sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().deleted_ids, vec![999]);
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);
    assert_eq!(runners_log.lock().unwrap().len(), 1);

    {
        let mut a = api_state.lock().unwrap();
        a.jit_rate_limit = None;
        a.delete_result = Ok(DeleteRunnerResult::Deleted);
    }
    step_after(&mut sup, &clock, 1, &sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().deleted_ids, vec![999, 999]);
    assert_eq!(api_state.lock().unwrap().jit_calls, 2);
    assert_eq!(runners_log.lock().unwrap().len(), 2);
}

#[test]
fn shorter_rate_limit_preserves_active_longer_rate_limit_window() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let drain = DrainSignals::default();
    let (runs, jobs) = queued_run_and_jobs(2);
    let runners_log = Arc::new(Mutex::new(Vec::new()));
    let mut api = MockApi::new(MockApiState {
        runs,
        jobs,
        delete_result: Ok(DeleteRunnerResult::RateLimited {
            retry_after: Duration::from_secs(60),
        }),
        list_runners_log: Some(Arc::clone(&runners_log)),
        ..MockApiState::default()
    });
    let api_state = Arc::clone(&api.state);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let units_state = Arc::clone(&units.state);
    let storage = MockStorage::default();
    let mut sup = make_sup(
        test_config(&["repo-1"]),
        pickup_settings(10),
        &clock,
        &mut api,
        &resources,
        &mut units,
        &storage,
    );

    sup.step(&sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().jit_calls, 2);
    units_state.lock().unwrap().states.insert(
        "aegis-runner-vm@1.service".to_owned(),
        UnitActiveState::Activating,
    );
    step_after(&mut sup, &clock, 1, &sigterm, &drain);
    assert!(matches!(sup.slots()[0], SlotState::WaitingForPickup { .. }));

    units_state.lock().unwrap().states.insert(
        "aegis-runner-vm@1.service".to_owned(),
        UnitActiveState::Active,
    );
    step_after(&mut sup, &clock, 5, &sigterm, &drain);
    assert!(matches!(sup.slots()[1], SlotState::WaitingForPickup { .. }));

    let list_calls_before_rl = runners_log.lock().unwrap().len();
    let polls_before_rl = api_state.lock().unwrap().polled_repos.len();
    step_after(&mut sup, &clock, 5, &sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().deleted_ids, vec![501]);
    assert_eq!(runners_log.lock().unwrap().len(), list_calls_before_rl);

    step_after(&mut sup, &clock, 3, &sigterm, &drain);
    assert!(matches!(sup.slots()[1], SlotState::WaitingForPickup { .. }));
    assert_eq!(runners_log.lock().unwrap().len(), list_calls_before_rl);

    api_state.lock().unwrap().delete_result = Ok(DeleteRunnerResult::RateLimited {
        retry_after: Duration::from_secs(5),
    });
    step_after(&mut sup, &clock, 2, &sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().deleted_ids, vec![501, 502]);
    assert_eq!(runners_log.lock().unwrap().len(), list_calls_before_rl);

    for unit in ["aegis-runner-vm@0.service", "aegis-runner-vm@1.service"] {
        units_state
            .lock()
            .unwrap()
            .states
            .insert(unit.to_owned(), UnitActiveState::Inactive);
    }
    step_after(&mut sup, &clock, 1, &sigterm, &drain);
    assert_eq!(sup.slots()[0], SlotState::Idle);
    assert_eq!(sup.slots()[1], SlotState::Idle);

    api_state.lock().unwrap().delete_result = Ok(DeleteRunnerResult::Deleted);
    step_after(&mut sup, &clock, 53, &sigterm, &drain);
    {
        let a = api_state.lock().unwrap();
        assert_eq!(a.deleted_ids, vec![501, 502]);
        assert_eq!(a.jit_calls, 2);
        assert_eq!(a.polled_repos.len(), polls_before_rl);
    }

    step_after(&mut sup, &clock, 1, &sigterm, &drain);
    {
        let a = api_state.lock().unwrap();
        assert_eq!(a.deleted_ids, vec![501, 502, 501, 502]);
        assert_eq!(a.jit_calls, 4);
    }
}

#[test]
fn startup_stale_scan_rate_limit_defers_poll_and_resumes_on_expiry() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let drain = DrainSignals::default();
    let repo1 = RepoKey {
        owner: "example-org".to_owned(),
        name: "repo-1".to_owned(),
    };
    let (runs, jobs) = queued_run_and_jobs(1);
    let scan_log = Arc::new(Mutex::new(Vec::new()));
    let mut api = MockApi::new(MockApiState {
        runs,
        jobs,
        list_runners_rate_limits: BTreeMap::from([(repo1, Duration::from_secs(45))]),
        list_runners_log: Some(Arc::clone(&scan_log)),
        ..MockApiState::default()
    });
    let api_state = Arc::clone(&api.state);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let storage = MockStorage::default();
    let mut sup = make_sup(
        test_config(&["repo-1"]),
        SupervisorSettings::default(),
        &clock,
        &mut api,
        &resources,
        &mut units,
        &storage,
    );
    sup.startup(&sigterm).unwrap();
    sup.step(&sigterm, &drain);
    step_after(&mut sup, &clock, 44, &sigterm, &drain);
    assert_eq!(scan_log.lock().unwrap().len(), 1);
    assert_eq!(api_state.lock().unwrap().polled_repos.len(), 0);

    api_state.lock().unwrap().list_runners_rate_limits.clear();
    step_after(&mut sup, &clock, 1, &sigterm, &drain);
    assert_eq!(scan_log.lock().unwrap().len(), 2);
    assert_eq!(api_state.lock().unwrap().polled_repos.len(), 1);
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);
}
