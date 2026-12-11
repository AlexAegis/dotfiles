use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use github_runner::{
    github::model::{GitHubRunner, WorkflowJob},
    runtime_state::StatusMode,
    slot::state::{RunningJob, SlotState},
    supervisor::DrainSignals,
    systemd_units::UnitActiveState,
};
use tempfile::tempdir;

use crate::{
    idle_admission::{status, supervisor},
    lifecycle::{default_resources, queued_run_and_job},
    mock_supervisor::{
        FakeClock, MockApi, MockApiState, MockStorage, MockUnitsState, RecordingUnits, SharedIdle,
    },
};

const RUNNER_NAME: &str = "aegis-vm-box-s0-6553f100-1";

pub fn api_with_queued_job(runners: Vec<GitHubRunner>) -> MockApi {
    let (runs, jobs) = queued_run_and_job();
    MockApi::new(MockApiState {
        runs,
        jobs,
        runners,
        ..MockApiState::default()
    })
}

pub fn busy_runner() -> GitHubRunner {
    GitHubRunner {
        id: 501,
        name: RUNNER_NAME.to_owned(),
        status: "online".to_owned(),
        busy: true,
    }
}

#[test]
fn should_name_the_polled_job_of_a_running_slot_in_the_status_file() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let (sigterm, drain) = (AtomicBool::new(false), DrainSignals::default());
    let mut api = api_with_queued_job(vec![busy_runner()]);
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

    sup.step(&sigterm, &drain);
    clock.advance(Duration::from_secs(4));
    sup.step(&sigterm, &drain);
    let unobserved = &status(&status_path).slots[0];
    assert_eq!(unobserved.state, "running");
    assert_eq!(unobserved.job, None);

    api_state.lock().unwrap().jobs = vec![WorkflowJob {
        id: 100,
        status: "in_progress".to_owned(),
        runner_name: Some(RUNNER_NAME.to_owned()),
        run_id: Some(7),
        name: Some("test \u{202e}linux".to_owned()),
        ..WorkflowJob::default()
    }];
    clock.advance(Duration::from_secs(11));
    sup.step(&sigterm, &drain);

    let expected = RunningJob {
        job_id: 100,
        run_id: Some(7),
        name: "test ?linux".to_owned(),
    };
    assert!(matches!(
        &sup.slots()[0],
        SlotState::Running { job: Some(job), .. } if *job == expected
    ));
    let observed = &status(&status_path).slots[0];
    assert_eq!(observed.job, Some(expected));
    assert_eq!(observed.failures, None);
}

#[test]
fn should_show_the_failed_clean_of_a_slot_in_the_status_file() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let (sigterm, drain) = (AtomicBool::new(false), DrainSignals::default());
    let mut api = api_with_queued_job(Vec::new());
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let units_state = Arc::clone(&units.state);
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

    sup.step(&sigterm, &drain);
    assert!(matches!(sup.slots()[0], SlotState::Starting { .. }));
    assert_eq!(status(&status_path).slots[0].failures, None);

    storage.fail_clean.store(true, Ordering::Release);
    units_state.lock().unwrap().states.insert(
        "aegis-runner-vm@0.service".to_owned(),
        UnitActiveState::Inactive,
    );
    clock.advance(Duration::from_secs(1));
    sup.step(&sigterm, &drain);

    assert!(matches!(
        sup.slots()[0],
        SlotState::QuarantinedClean { attempts: 1, .. }
    ));
    let quarantined = &status(&status_path).slots[0];
    assert_eq!(quarantined.state, "quarantined_clean");
    assert_eq!(quarantined.failures, Some(1));
}

fn assert_the_written_mode_until_the_exit(
    raise_signal: impl Fn(&AtomicBool, &DrainSignals),
    expected: StatusMode,
) {
    let clock = FakeClock::with_wall(1_700_000_000);
    let (sigterm, drain) = (AtomicBool::new(false), DrainSignals::default());
    let mut api = api_with_queued_job(vec![busy_runner()]);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let units_state = Arc::clone(&units.state);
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
    sup.step(&sigterm, &drain);
    clock.advance(Duration::from_secs(4));
    sup.step(&sigterm, &drain);
    let running = status(&status_path);
    assert_eq!(running.mode, StatusMode::Active);
    assert_eq!(running.slots[0].state, "running");

    raise_signal(&sigterm, &drain);
    clock.advance(Duration::from_secs(1));
    assert!(!sup.step(&sigterm, &drain));
    assert_eq!(status(&status_path).mode, expected);

    units_state.lock().unwrap().states.insert(
        "aegis-runner-vm@0.service".to_owned(),
        UnitActiveState::Inactive,
    );
    let exited = (0..10).any(|_| {
        clock.advance(Duration::from_secs(1));
        sup.step(&sigterm, &drain)
    });
    assert!(exited);
    assert_eq!(status(&status_path).mode, expected);
}

#[test]
fn should_write_the_draining_mode_after_sigusr1_until_the_exit() {
    assert_the_written_mode_until_the_exit(
        |_, drain| drain.drain_or_stop.store(true, Ordering::Release),
        StatusMode::Draining,
    );
}

#[test]
fn should_write_the_shutting_down_mode_after_sigterm_until_the_exit() {
    assert_the_written_mode_until_the_exit(
        |sigterm, _| sigterm.store(true, Ordering::Release),
        StatusMode::ShuttingDown,
    );
}
