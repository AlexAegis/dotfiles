use std::{
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

use github_runner::{
    config::RepoKey, slot::state::SlotState, supervisor::DrainSignals,
    systemd_units::UnitActiveState,
};

use crate::{
    lifecycle::{default_resources, make_sup, queued_run_and_job},
    mock_supervisor::{
        FakeClock, MockApi, MockApiState, MockStorage, MockUnitsState, RecordingUnits, test_config,
    },
};

#[test]
fn poll_error_crossing_retry_at_does_not_launch_phantom_vm() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let drain = DrainSignals::default();
    let (runs, jobs) = queued_run_and_job();
    let repo1 = RepoKey {
        owner: "example-org".to_owned(),
        name: "repo-1".to_owned(),
    };
    let mut cfg = test_config(&["repo-1"]);
    cfg.max_concurrent_vms = 1;
    cfg.poll_interval_secs = 42;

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
    }
    units_state.lock().unwrap().states.insert(
        "aegis-runner-vm@0.service".to_owned(),
        UnitActiveState::Inactive,
    );
    clock.advance(Duration::from_millis(3500));
    sup.step(&sigterm, &drain);
    assert_eq!(sup.slots()[0], SlotState::Idle);

    {
        let mut guard = api_state.lock().unwrap();
        guard.poll_delays.insert(repo1, Duration::from_millis(600));
        guard.poll_error = Some("HTTP 502".to_owned());
    }
    clock.advance(Duration::from_millis(9500));
    sup.step(&sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);

    {
        let mut guard = api_state.lock().unwrap();
        guard.poll_delays.clear();
        guard.poll_error = None;
    }
    clock.advance(Duration::from_secs(14));
    sup.step(&sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);
}

#[test]
fn failed_poll_runs_on_due_exit_refresh_keeps_demand_stale() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let drain = DrainSignals::default();
    let (runs, jobs) = queued_run_and_job();
    let mut cfg = test_config(&["repo-1"]);
    cfg.max_concurrent_vms = 1;
    cfg.poll_interval_secs = 360;
    cfg.queued_fallback_secs = 360;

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
    clock.advance(Duration::from_secs(1));
    sup.step(&sigterm, &drain);
    clock.advance(Duration::from_secs(90));
    sup.step(&sigterm, &drain);
    assert!(matches!(sup.slots()[0], SlotState::Stopping { .. }));

    {
        let mut guard = api_state.lock().unwrap();
        guard.runs.clear();
        guard.jobs.clear();
        guard.poll_error = Some("HTTP 502".to_owned());
    }
    units_state.lock().unwrap().states.insert(
        "aegis-runner-vm@0.service".to_owned(),
        UnitActiveState::Inactive,
    );
    clock.advance(Duration::from_secs(1));
    sup.step(&sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);

    api_state.lock().unwrap().poll_error = None;
    clock.advance(Duration::from_secs(120));
    sup.step(&sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);
}

#[test]
fn failed_list_run_jobs_on_due_exit_refresh_keeps_demand_stale() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let drain = DrainSignals::default();
    let (runs, jobs) = queued_run_and_job();
    let mut cfg = test_config(&["repo-1"]);
    cfg.max_concurrent_vms = 1;
    cfg.poll_interval_secs = 360;
    cfg.queued_fallback_secs = 360;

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
    clock.advance(Duration::from_secs(1));
    sup.step(&sigterm, &drain);
    clock.advance(Duration::from_secs(90));
    sup.step(&sigterm, &drain);
    assert!(matches!(sup.slots()[0], SlotState::Stopping { .. }));

    api_state
        .lock()
        .unwrap()
        .jobs_by_run
        .insert(1, Err("HTTP 502".to_owned()));
    units_state.lock().unwrap().states.insert(
        "aegis-runner-vm@0.service".to_owned(),
        UnitActiveState::Inactive,
    );
    clock.advance(Duration::from_secs(1));
    sup.step(&sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);

    {
        let mut guard = api_state.lock().unwrap();
        guard.runs.clear();
        guard.jobs.clear();
        guard.jobs_by_run.clear();
    }
    clock.advance(Duration::from_secs(120));
    sup.step(&sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);
}
