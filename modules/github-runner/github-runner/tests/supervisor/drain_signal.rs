use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use github_runner::{
    runtime_state::StatusMode,
    slot::state::{SlotState, SupervisorMode},
    supervisor::{DrainSignals, Supervisor},
};
use tempfile::tempdir;

use crate::{
    idle_admission::{status, supervisor},
    job_status::{api_with_queued_job, busy_runner},
    lifecycle::default_resources,
    mock_supervisor::{FakeClock, MockStorage, MockUnitsState, RecordingUnits, SharedIdle},
};

fn with_a_running_job(scenario: impl FnOnce(&mut Supervisor<'_>, &AtomicBool, &DrainSignals)) {
    let clock = FakeClock::with_wall(1_700_000_000);
    let (sigterm, drain) = (AtomicBool::new(false), DrainSignals::default());
    let mut api = api_with_queued_job(vec![busy_runner()]);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let storage = MockStorage::default();
    let mut sup = supervisor(
        &clock,
        &mut api,
        &resources,
        &mut units,
        &storage,
        &SharedIdle::idle(),
        None,
    );
    sup.step(&sigterm, &drain);
    clock.advance(Duration::from_secs(4));
    sup.step(&sigterm, &drain);
    assert!(is_running(&sup));
    scenario(&mut sup, &sigterm, &drain);
}

fn is_running(sup: &Supervisor<'_>) -> bool {
    matches!(sup.slots()[0], SlotState::Running { .. })
}

fn raise(flag: &AtomicBool) {
    flag.store(true, Ordering::Release);
}

#[test]
fn should_drain_on_each_sigusr2_without_a_stop_of_the_running_job() {
    with_a_running_job(|sup, sigterm, drain| {
        raise(&drain.drain_only);
        assert!(!sup.step(sigterm, drain));
        assert_eq!(sup.mode(), SupervisorMode::Draining);
        assert!(is_running(sup));

        raise(&drain.drain_only);
        assert!(!sup.step(sigterm, drain));
        assert_eq!(sup.mode(), SupervisorMode::Draining);
        assert!(is_running(sup));

        raise(&drain.drain_or_stop);
        sup.step(sigterm, drain);
        assert_eq!(sup.mode(), SupervisorMode::ShuttingDown);
        assert!(!is_running(sup));

        raise(&drain.drain_only);
        sup.step(sigterm, drain);
        assert_eq!(sup.mode(), SupervisorMode::ShuttingDown);
    });
}

#[test]
fn should_only_drain_when_sigusr1_and_sigusr2_arrive_in_the_same_step() {
    with_a_running_job(|sup, sigterm, drain| {
        raise(&drain.drain_or_stop);
        raise(&drain.drain_only);
        assert!(!sup.step(sigterm, drain));
        assert_eq!(sup.mode(), SupervisorMode::Draining);
        assert!(is_running(sup));
    });
}

#[test]
fn should_take_a_sigusr2_that_arrives_during_the_jit_request_in_the_same_step() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let (sigterm, drain) = (AtomicBool::new(false), DrainSignals::default());
    let mut api = api_with_queued_job(Vec::new());
    api.state.lock().unwrap().raise_flag_on_jit = Some(Arc::clone(&drain.drain_only));
    let api_state = Arc::clone(&api.state);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let storage = MockStorage::default();
    let status_dir = tempdir().unwrap();
    let status_path = status_dir.path().join("status.json");
    let mut sup = supervisor(
        &clock,
        &mut api,
        &resources,
        &mut units,
        &storage,
        &SharedIdle::idle(),
        Some(status_path.clone()),
    );

    assert!(!sup.step(&sigterm, &drain));
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);
    assert_eq!(sup.mode(), SupervisorMode::Draining);
    assert_eq!(status(&status_path).mode, StatusMode::Draining);
}
