use std::{
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

use github_runner::{
    slot::state::SlotState, supervisor::DrainSignals, systemd_units::UnitActiveState,
};

use crate::{
    lifecycle::{default_resources, make_sup, queued_run_and_job},
    mock_supervisor::{
        FakeClock, MockApi, MockApiState, MockStorage, MockUnitsState, RecordingUnits, test_config,
    },
};

#[test]
fn waiting_for_pickup_exit_refreshes_poller_at_backoff_expiry_before_relaunch() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let drain = DrainSignals::default();
    let (runs, jobs) = queued_run_and_job();
    let mut cfg = test_config(&["repo-1"]);
    cfg.max_concurrent_vms = 1;
    cfg.poll_interval_secs = 45;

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
    let mut sup = make_sup(cfg, &clock, &mut api, &resources, &mut units, &storage);

    sup.step(&sigterm, &drain);
    assert!(matches!(sup.slots()[0], SlotState::Starting { .. }));
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);

    clock.advance(Duration::from_secs(1));
    sup.step(&sigterm, &drain);
    assert!(matches!(sup.slots()[0], SlotState::WaitingForPickup { .. }));

    {
        let mut guard = api_state.lock().unwrap();
        guard.runs.clear();
        guard.jobs.clear();
    }
    units_state.lock().unwrap().states.insert(
        "aegis-runner-vm@0.service".to_owned(),
        UnitActiveState::Inactive,
    );
    clock.advance(Duration::from_secs(3));
    sup.step(&sigterm, &drain);
    assert_eq!(sup.slots()[0], SlotState::Idle);
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);

    clock.advance(Duration::from_secs(10));
    sup.step(&sigterm, &drain);
    assert_eq!(sup.slots()[0], SlotState::Idle);
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);
    assert_eq!(api_state.lock().unwrap().polled_repos.len(), 2);
}

#[test]
fn stopping_exit_after_pickup_timeout_refreshes_poller_before_relaunch() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let drain = DrainSignals::default();
    let (runs, jobs) = queued_run_and_job();
    let mut cfg = test_config(&["repo-1"]);
    cfg.max_concurrent_vms = 1;
    cfg.poll_interval_secs = 360;
    cfg.queued_fallback_secs = 180;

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
    let mut sup = make_sup(cfg, &clock, &mut api, &resources, &mut units, &storage);

    sup.step(&sigterm, &drain);
    assert!(matches!(sup.slots()[0], SlotState::Starting { .. }));
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);

    clock.advance(Duration::from_secs(1));
    sup.step(&sigterm, &drain);
    assert!(matches!(sup.slots()[0], SlotState::WaitingForPickup { .. }));

    clock.advance(Duration::from_secs(90));
    sup.step(&sigterm, &drain);
    assert!(matches!(sup.slots()[0], SlotState::Stopping { .. }));

    {
        let mut guard = api_state.lock().unwrap();
        guard.runs.clear();
        guard.jobs.clear();
    }
    units_state.lock().unwrap().states.insert(
        "aegis-runner-vm@0.service".to_owned(),
        UnitActiveState::Inactive,
    );
    clock.advance(Duration::from_secs(1));
    sup.step(&sigterm, &drain);
    assert_eq!(sup.slots()[0], SlotState::Idle);
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);
    assert_eq!(api_state.lock().unwrap().polled_repos.len(), 2);
}

#[test]
fn starting_exit_refreshes_poller_at_backoff_expiry_before_relaunch() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let drain = DrainSignals::default();
    let (runs, jobs) = queued_run_and_job();
    let mut cfg = test_config(&["repo-1"]);
    cfg.max_concurrent_vms = 1;
    cfg.poll_interval_secs = 45;

    let mut api = MockApi::new(MockApiState {
        runs,
        jobs,
        ..MockApiState::default()
    });
    let api_state = Arc::clone(&api.state);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState {
        start_override: Some((UnitActiveState::Activating, true)),
        ..MockUnitsState::default()
    });
    let units_state = Arc::clone(&units.state);
    let storage = MockStorage::default();
    let mut sup = make_sup(cfg, &clock, &mut api, &resources, &mut units, &storage);

    sup.step(&sigterm, &drain);
    assert!(matches!(sup.slots()[0], SlotState::Starting { .. }));
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);

    {
        let mut guard = api_state.lock().unwrap();
        guard.runs.clear();
        guard.jobs.clear();
    }
    {
        let mut guard = units_state.lock().unwrap();
        guard.states.insert(
            "aegis-runner-vm@0.service".to_owned(),
            UnitActiveState::Failed,
        );
        guard
            .pending_jobs
            .insert("aegis-runner-vm@0.service".to_owned(), false);
    }
    clock.advance(Duration::from_secs(4));
    sup.step(&sigterm, &drain);
    assert_eq!(sup.slots()[0], SlotState::Idle);

    clock.advance(Duration::from_secs(10));
    sup.step(&sigterm, &drain);
    assert_eq!(sup.slots()[0], SlotState::Idle);
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);
    assert_eq!(api_state.lock().unwrap().polled_repos.len(), 2);
}

#[test]
fn skipped_due_refresh_suppresses_stale_demand_until_polled() {
    use github_runner::config::RepoKey;

    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let drain = DrainSignals::default();
    let (runs, jobs) = queued_run_and_job();
    let repo1 = RepoKey {
        owner: "example-org".to_owned(),
        name: "repo-1".to_owned(),
    };
    let mut cfg = test_config(&["repo-1", "repo-2"]);
    cfg.max_concurrent_vms = 2;
    cfg.poll_interval_secs = 360;
    cfg.queued_fallback_secs = 360;

    let mut api = MockApi::new(MockApiState {
        clock: Some(clock.clone()),
        runs,
        jobs,
        ..MockApiState::default()
    });
    let api_state = Arc::clone(&api.state);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let units_state = Arc::clone(&units.state);
    let storage = MockStorage::default();
    let mut sup = make_sup(cfg, &clock, &mut api, &resources, &mut units, &storage);

    sup.step(&sigterm, &drain);
    clock.advance(Duration::from_secs(180));
    sup.step(&sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().jit_calls, 2);

    clock.advance(Duration::from_secs(1));
    sup.step(&sigterm, &drain);
    clock.advance(Duration::from_secs(90));
    sup.step(&sigterm, &drain);
    assert!(matches!(sup.slots()[0], SlotState::Stopping { .. }));
    assert!(matches!(sup.slots()[1], SlotState::Stopping { .. }));

    {
        let mut guard = api_state.lock().unwrap();
        guard.runs.clear();
        guard.jobs.clear();
        guard.poll_delays.insert(repo1, Duration::from_millis(1200));
    }
    {
        let mut guard = units_state.lock().unwrap();
        guard.states.insert(
            "aegis-runner-vm@0.service".to_owned(),
            UnitActiveState::Inactive,
        );
        guard.states.insert(
            "aegis-runner-vm@1.service".to_owned(),
            UnitActiveState::Inactive,
        );
    }
    clock.advance(Duration::from_secs(1));
    sup.step(&sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().jit_calls, 2);
    assert_eq!(sup.pause(), Duration::ZERO);

    sup.step(&sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().jit_calls, 2);
}

#[test]
fn others_group_advancing_clock_past_retry_at_does_not_launch_before_refresh() {
    use github_runner::config::RepoKey;

    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let drain = DrainSignals::default();
    let (runs, jobs) = queued_run_and_job();
    let repo2 = RepoKey {
        owner: "example-org".to_owned(),
        name: "repo-2".to_owned(),
    };
    let mut cfg = test_config(&["repo-1", "repo-2", "repo-3", "repo-4"]);
    cfg.max_concurrent_vms = 1;
    cfg.poll_interval_secs = 45;

    let mut api = MockApi::new(MockApiState {
        clock: Some(clock.clone()),
        runs,
        jobs,
        ..MockApiState::default()
    });
    let api_state = Arc::clone(&api.state);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let units_state = Arc::clone(&units.state);
    let storage = MockStorage::default();
    let mut sup = make_sup(cfg, &clock, &mut api, &resources, &mut units, &storage);

    sup.step(&sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);
    clock.advance(Duration::from_secs(1));
    sup.step(&sigterm, &drain);
    assert!(matches!(sup.slots()[0], SlotState::WaitingForPickup { .. }));

    {
        let mut guard = api_state.lock().unwrap();
        guard.runs.clear();
        guard.jobs.clear();
        guard.poll_delays.insert(repo2, Duration::from_millis(900));
    }
    units_state.lock().unwrap().states.insert(
        "aegis-runner-vm@0.service".to_owned(),
        UnitActiveState::Inactive,
    );
    clock.advance(Duration::from_secs(4));
    sup.step(&sigterm, &drain);
    assert_eq!(sup.slots()[0], SlotState::Idle);

    clock.advance(Duration::from_millis(9800));
    sup.step(&sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);
    assert_eq!(sup.pause(), Duration::ZERO);

    sup.step(&sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);
}
