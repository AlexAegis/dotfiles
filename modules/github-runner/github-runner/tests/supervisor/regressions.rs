use std::{
    collections::BTreeMap,
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

use github_runner::{
    config::VmSizing,
    github::model::{GitHubRunner, WorkflowJob, WorkflowRun},
    runtime_state::{StatusFile, read_status},
    slot::state::{SlotState, SupervisorMode},
    supervisor::{Supervisor, SupervisorDeps, SupervisorSettings},
    systemd_units::UnitActiveState,
};
use tempfile::tempdir;

use crate::{
    lifecycle::{default_resources, make_sup, queued_run_and_job},
    mock_supervisor::{
        FakeClock, MockApi, MockApiState, MockStorage, MockUnitsState, RecordingUnits, SharedIdle,
        test_config,
    },
};

fn busy_runner_501() -> GitHubRunner {
    GitHubRunner {
        id: 501,
        name: "aegis-vm-box-s0-6553f100-1".to_owned(),
        status: "online".to_owned(),
        busy: true,
    }
}

fn matching_job(id: u64, status: &str, runner_name: Option<&str>) -> WorkflowJob {
    WorkflowJob {
        id,
        status: status.to_owned(),
        labels: vec!["self-hosted".to_owned(), "aegis-vm".to_owned()],
        runner_name: runner_name.map(str::to_owned),
        created_at: None,
    }
}

#[test]
fn fast_unobserved_job_exit_refreshes_immediately_and_avoids_phantom_vm() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let sigusr1 = AtomicBool::new(false);
    let (runs, jobs) = queued_run_and_job();
    let mut cfg = test_config(&["repo-1"]);
    cfg.max_concurrent_vms = 1;
    cfg.poll_interval_secs = 15;

    let mut api = MockApi::new(MockApiState {
        runs: runs.clone(),
        jobs: jobs.clone(),
        runners: vec![busy_runner_501()],
        ..MockApiState::default()
    });
    let api_state = Arc::clone(&api.state);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let units_state = Arc::clone(&units.state);
    let storage = MockStorage::default();
    let mut sup = make_sup(
        cfg.clone(),
        &clock,
        &mut api,
        &resources,
        &mut units,
        &storage,
    );

    sup.step(&sigterm, &sigusr1);
    assert!(matches!(sup.slots()[0], SlotState::Starting { .. }));
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);

    clock.advance(Duration::from_secs(4));
    sup.step(&sigterm, &sigusr1);
    assert!(matches!(
        sup.slots()[0],
        SlotState::Running {
            observed_in_jobs: false,
            ..
        }
    ));

    {
        let mut guard = api_state.lock().unwrap();
        guard.runs.clear();
        guard.jobs.clear();
    }
    units_state.lock().unwrap().states.insert(
        "aegis-runner-vm@0.service".to_owned(),
        UnitActiveState::Inactive,
    );
    clock.advance(Duration::from_secs(6));
    sup.step(&sigterm, &sigusr1);

    assert_eq!(sup.slots()[0], SlotState::Idle);
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);
    assert_eq!(api_state.lock().unwrap().polled_repos.len(), 2);

    let mut api_err = MockApi::new(MockApiState {
        runs,
        jobs,
        runners: vec![busy_runner_501()],
        ..MockApiState::default()
    });
    let api_err_state = Arc::clone(&api_err.state);
    let mut units_err = RecordingUnits::new(MockUnitsState::default());
    let units_err_state = Arc::clone(&units_err.state);
    let storage_err = MockStorage::default();
    let mut sup_err = make_sup(
        cfg,
        &clock,
        &mut api_err,
        &resources,
        &mut units_err,
        &storage_err,
    );
    sup_err.step(&sigterm, &sigusr1);
    clock.advance(Duration::from_secs(4));
    sup_err.step(&sigterm, &sigusr1);
    api_err_state.lock().unwrap().poll_error = Some("HTTP 502".to_owned());
    units_err_state.lock().unwrap().states.insert(
        "aegis-runner-vm@0.service".to_owned(),
        UnitActiveState::Inactive,
    );
    clock.advance(Duration::from_secs(6));
    sup_err.step(&sigterm, &sigusr1);
    assert_eq!(sup_err.slots()[0], SlotState::Idle);
    assert_eq!(api_err_state.lock().unwrap().jit_calls, 1);
}

#[test]
fn observed_job_exit_preserves_remaining_queued_demand_when_repoll_fails() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let sigusr1 = AtomicBool::new(false);
    let mut cfg = test_config(&["repo-1"]);
    cfg.max_concurrent_vms = 1;
    cfg.poll_interval_secs = 15;

    let (runs, jobs) = queued_run_and_job();
    let mut api = MockApi::new(MockApiState {
        runs,
        jobs,
        runners: vec![busy_runner_501()],
        ..MockApiState::default()
    });
    let api_state = Arc::clone(&api.state);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let units_state = Arc::clone(&units.state);
    let storage = MockStorage::default();
    let mut sup = make_sup(cfg, &clock, &mut api, &resources, &mut units, &storage);

    sup.step(&sigterm, &sigusr1);
    clock.advance(Duration::from_secs(4));
    sup.step(&sigterm, &sigusr1);
    assert!(matches!(
        sup.slots()[0],
        SlotState::Running {
            observed_in_jobs: false,
            ..
        }
    ));

    api_state.lock().unwrap().jobs = vec![
        matching_job(100, "in_progress", Some("aegis-vm-box-s0-6553f100-1")),
        matching_job(101, "queued", None),
    ];
    clock.advance(Duration::from_secs(11));
    sup.step(&sigterm, &sigusr1);
    assert!(matches!(
        sup.slots()[0],
        SlotState::Running {
            observed_in_jobs: true,
            ..
        }
    ));

    api_state.lock().unwrap().poll_error = Some("HTTP 502".to_owned());
    units_state.lock().unwrap().states.insert(
        "aegis-runner-vm@0.service".to_owned(),
        UnitActiveState::Inactive,
    );
    clock.advance(Duration::from_secs(5));
    sup.step(&sigterm, &sigusr1);
    assert_eq!(api_state.lock().unwrap().jit_calls, 2);
    assert!(matches!(sup.slots()[0], SlotState::Starting { .. }));
}

#[test]
fn partial_list_run_jobs_failure_keeps_observed_false_and_blocks_duplicate_vm() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let sigusr1 = AtomicBool::new(false);
    let mut jobs_by_run = BTreeMap::new();
    jobs_by_run.insert(10, Ok(vec![matching_job(100, "queued", None)]));
    jobs_by_run.insert(11, Ok(Vec::new()));

    let mut api = MockApi::new(MockApiState {
        runs: vec![
            WorkflowRun {
                id: 10,
                status: Some("queued".to_owned()),
            },
            WorkflowRun {
                id: 11,
                status: Some("in_progress".to_owned()),
            },
        ],
        jobs_by_run,
        runners: vec![busy_runner_501()],
        ..MockApiState::default()
    });
    let api_state = Arc::clone(&api.state);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let storage = MockStorage::default();
    let mut sup = make_sup(
        test_config(&["repo-1"]),
        &clock,
        &mut api,
        &resources,
        &mut units,
        &storage,
    );

    sup.step(&sigterm, &sigusr1);
    assert!(matches!(sup.slots()[0], SlotState::Starting { .. }));
    assert_eq!(sup.slots()[1], SlotState::Idle);

    clock.advance(Duration::from_secs(4));
    sup.step(&sigterm, &sigusr1);
    assert!(matches!(
        sup.slots()[0],
        SlotState::Running {
            observed_in_jobs: false,
            ..
        }
    ));

    {
        let mut guard = api_state.lock().unwrap();
        guard.jobs_by_run.insert(
            10,
            Ok(vec![matching_job(
                100,
                "in_progress",
                Some("aegis-vm-box-s0-6553f100-1"),
            )]),
        );
        guard.jobs_by_run.insert(11, Err("HTTP 502".to_owned()));
    }
    clock.advance(Duration::from_secs(11));
    sup.step(&sigterm, &sigusr1);

    assert!(matches!(
        sup.slots()[0],
        SlotState::Running {
            observed_in_jobs: false,
            ..
        }
    ));
    assert_eq!(sup.slots()[1], SlotState::Idle);
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);

    api_state
        .lock()
        .unwrap()
        .jobs_by_run
        .insert(11, Ok(Vec::new()));
    clock.advance(Duration::from_secs(15));
    sup.step(&sigterm, &sigusr1);
    assert!(matches!(
        sup.slots()[0],
        SlotState::Running {
            observed_in_jobs: true,
            ..
        }
    ));
}

#[test]
fn default_lag_grace_scales_with_poll_interval_secs() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let sigusr1 = AtomicBool::new(false);
    let mut cfg = test_config(&["repo-1"]);
    cfg.poll_interval_secs = 45;
    cfg.max_concurrent_vms = 2;

    let (runs, jobs) = queued_run_and_job();
    let mut api = MockApi::new(MockApiState {
        runs,
        jobs,
        runners: vec![busy_runner_501()],
        ..MockApiState::default()
    });
    let api_state = Arc::clone(&api.state);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let storage = MockStorage::default();
    let mut sup = make_sup(cfg, &clock, &mut api, &resources, &mut units, &storage);

    sup.step(&sigterm, &sigusr1);
    assert!(matches!(sup.slots()[0], SlotState::Starting { .. }));
    assert_eq!(sup.slots()[1], SlotState::Idle);

    clock.advance(Duration::from_secs(4));
    sup.step(&sigterm, &sigusr1);
    assert!(matches!(sup.slots()[0], SlotState::Running { .. }));

    clock.advance(Duration::from_secs(31));
    sup.step(&sigterm, &sigusr1);
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);
    assert_eq!(sup.slots()[1], SlotState::Idle);
}

#[test]
fn sigusr1_during_poll_enters_draining_and_skips_scheduling() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let sigusr1 = Arc::new(AtomicBool::new(false));
    let (runs, jobs) = queued_run_and_job();
    let mut api = MockApi::new(MockApiState {
        runs,
        jobs,
        trigger_sigusr1_on_first_poll: Some(Arc::clone(&sigusr1)),
        ..MockApiState::default()
    });
    let api_state = Arc::clone(&api.state);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let storage = MockStorage::default();
    let mut sup = make_sup(
        test_config(&["repo-1"]),
        &clock,
        &mut api,
        &resources,
        &mut units,
        &storage,
    );

    assert!(sup.step(&sigterm, &sigusr1));
    assert_eq!(sup.mode(), SupervisorMode::Draining);
    assert_eq!(api_state.lock().unwrap().jit_calls, 0);
    assert_eq!(sup.slots()[0], SlotState::Idle);
}

#[test]
fn base_image_age_warning_refreshes_periodically_in_status_snapshot() {
    let dir = tempdir().unwrap();
    let status_path = dir.path().join("status.json");
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let sigusr1 = AtomicBool::new(false);
    let mut api = MockApi::new(MockApiState::default());
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let storage = MockStorage::default();
    let settings = SupervisorSettings {
        stale_scan_interval: Duration::from_secs(30),
        status_path: Some(status_path.clone()),
        ..SupervisorSettings::default()
    };
    let mut sup = Supervisor::new(
        test_config(&["repo-1"]),
        VmSizing::default(),
        settings,
        SupervisorDeps {
            clock: &clock,
            api: &mut api,
            resources: &resources,
            units: &mut units,
            storage: &storage,
            idle: Box::new(SharedIdle::idle()),
        },
    );

    sup.startup(&sigterm).unwrap();
    let StatusFile::Valid(initial) = read_status(&status_path).unwrap() else {
        panic!("expected valid initial status");
    };
    assert!(!initial.base_image_age_warning);

    *storage.base_image_age.lock().unwrap() = Ok(Some(46));
    clock.advance(Duration::from_secs(15));
    sup.step(&sigterm, &sigusr1);
    let StatusFile::Valid(before_due) = read_status(&status_path).unwrap() else {
        panic!("expected valid status before refresh interval");
    };
    assert!(!before_due.base_image_age_warning);

    clock.advance(Duration::from_secs(15));
    sup.step(&sigterm, &sigusr1);
    let StatusFile::Valid(stale) = read_status(&status_path).unwrap() else {
        panic!("expected valid stale status");
    };
    assert!(stale.base_image_age_warning);

    *storage.base_image_age.lock().unwrap() = Ok(Some(1));
    clock.advance(Duration::from_secs(30));
    sup.step(&sigterm, &sigusr1);
    let StatusFile::Valid(rebuilt) = read_status(&status_path).unwrap() else {
        panic!("expected valid rebuilt status");
    };
    assert!(!rebuilt.base_image_age_warning);
}
