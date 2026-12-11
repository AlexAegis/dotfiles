use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use github_runner::{
    config::{Config, VmSizing},
    github::model::{GitHubRunner, WorkflowJob, WorkflowRun},
    host_resources::ResourceSnapshot,
    slot::state::{SlotState, SupervisorMode},
    supervisor::{Supervisor, SupervisorDeps, SupervisorSettings},
    systemd_units::UnitActiveState,
};

use crate::mock_supervisor::{
    FakeClock, MockApi, MockApiState, MockResources, MockStorage, MockUnitsState, RecordingUnits,
    SharedIdle, test_config,
};

pub fn default_resources() -> MockResources {
    MockResources(ResourceSnapshot {
        mem_available_mib: 32_768,
        free_disk_gib: 100,
    })
}

pub fn queued_run_and_job() -> (Vec<WorkflowRun>, Vec<WorkflowJob>) {
    (
        vec![WorkflowRun {
            id: 1,
            status: Some("queued".to_owned()),
        }],
        vec![WorkflowJob {
            id: 100,
            status: "queued".to_owned(),
            labels: vec!["self-hosted".to_owned(), "aegis-vm".to_owned()],
            runner_name: None,
            created_at: None,
            ..Default::default()
        }],
    )
}

pub fn make_sup<'a>(
    cfg: Config,
    clock: &'a FakeClock,
    api: &'a mut MockApi,
    resources: &'a MockResources,
    units: &'a mut RecordingUnits,
    storage: &'a MockStorage,
) -> Supervisor<'a> {
    Supervisor::new(
        cfg,
        VmSizing::default(),
        SupervisorSettings::default(),
        SupervisorDeps {
            clock,
            api,
            resources,
            units,
            storage,
            idle: Box::new(SharedIdle::idle()),
        },
    )
}

#[test]
fn sigterm_during_three_repo_poll_aborts_remaining_repos_and_stops_slot_immediately() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = Arc::new(AtomicBool::new(false));
    let sigusr1 = AtomicBool::new(false);
    let (runs, jobs) = queued_run_and_job();
    let mut api = MockApi::new(MockApiState {
        runs,
        jobs,
        runners: vec![GitHubRunner {
            id: 501,
            name: "aegis-vm-box-s0-6553f100-1".to_owned(),
            status: "online".to_owned(),
            busy: true,
        }],
        ..MockApiState::default()
    });
    let api_state = Arc::clone(&api.state);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let units_state = Arc::clone(&units.state);
    let storage = MockStorage::default();
    let mut sup = make_sup(
        test_config(&["repo-1", "repo-2", "repo-3"]),
        &clock,
        &mut api,
        &resources,
        &mut units,
        &storage,
    );
    sup.step(&sigterm, &sigusr1);
    assert!(matches!(sup.slots()[0], SlotState::Starting { .. }));
    clock.advance(Duration::from_secs(4));
    sup.step(&sigterm, &sigusr1);
    assert!(matches!(sup.slots()[0], SlotState::Running { .. }));

    {
        let mut guard = api_state.lock().unwrap();
        guard.polled_repos.clear();
        guard.runs.clear();
        guard.jobs.clear();
        guard.trigger_sigterm_on_first_poll = Some(Arc::clone(&sigterm));
    }
    clock.advance(Duration::from_secs(30));

    assert!(!sup.step(&sigterm, &sigusr1));
    assert!(sigterm.load(Ordering::Acquire));
    {
        let polled = &api_state.lock().unwrap().polled_repos;
        assert_eq!(polled.len(), 1);
        assert_eq!(polled[0].name, "repo-1");
    }
    assert_eq!(sup.mode(), SupervisorMode::ShuttingDown);
    assert!(matches!(sup.slots()[0], SlotState::Stopping { .. }));
    assert!(
        units_state
            .lock()
            .unwrap()
            .stopped
            .contains(&"aegis-runner-vm@0.service".to_owned())
    );
    assert_eq!(storage.prepared.lock().unwrap().len(), 1);
}

#[test]
fn sigterm_during_jitconfig_skips_vm_start_and_prepare_failure_queues_reaper() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = Arc::new(AtomicBool::new(false));
    let sigusr1 = AtomicBool::new(false);
    let (runs, jobs) = queued_run_and_job();
    let mut api = MockApi::new(MockApiState {
        runs: runs.clone(),
        jobs: jobs.clone(),
        trigger_sigterm_on_jit: Some(Arc::clone(&sigterm)),
        ..MockApiState::default()
    });
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let units_state = Arc::clone(&units.state);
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
    assert_eq!(sup.mode(), SupervisorMode::ShuttingDown);
    assert_eq!(sup.slots()[0], SlotState::Idle);
    assert_eq!(*storage.prepared.lock().unwrap(), Vec::<usize>::new());
    assert_eq!(*storage.cleaned.lock().unwrap(), vec![0]);
    assert_eq!(units_state.lock().unwrap().started, Vec::<String>::new());

    let sigterm2 = AtomicBool::new(false);
    let mut api2 = MockApi::new(MockApiState {
        runs,
        jobs,
        ..MockApiState::default()
    });
    let api2_state = Arc::clone(&api2.state);
    let mut units2 = RecordingUnits::new(MockUnitsState::default());
    let storage2 = MockStorage::default();
    storage2.fail_prepare.store(true, Ordering::Release);
    let mut sup2 = make_sup(
        test_config(&["repo-1"]),
        &clock,
        &mut api2,
        &resources,
        &mut units2,
        &storage2,
    );
    sup2.step(&sigterm2, &sigusr1);
    assert_eq!(sup2.slots()[0], SlotState::Idle);
    for _ in 0..9 {
        clock.advance(Duration::from_secs(1));
        sup2.step(&sigterm2, &sigusr1);
    }
    assert_eq!(api2_state.lock().unwrap().deleted_ids, vec![501]);
    assert_eq!(api2_state.lock().unwrap().jit_calls, 1);
    clock.advance(Duration::from_secs(2));
    sup2.step(&sigterm2, &sigusr1);
    assert_eq!(api2_state.lock().unwrap().jit_calls, 2);
}

#[test]
fn async_start_unit_with_pending_job_waits_before_treating_unit_as_exited() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let sigusr1 = AtomicBool::new(false);
    let (runs, jobs) = queued_run_and_job();
    let mut api = MockApi::new(MockApiState {
        runs,
        jobs,
        ..MockApiState::default()
    });
    let api_state = Arc::clone(&api.state);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState {
        start_override: Some((UnitActiveState::Inactive, true)),
        ..MockUnitsState::default()
    });
    let units_state = Arc::clone(&units.state);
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
    assert!(units_state.lock().unwrap().inhibited);
    assert!(
        units_state
            .lock()
            .unwrap()
            .reset_failed
            .contains(&"aegis-runner-vm@0.service".to_owned())
    );

    api_state.lock().unwrap().runs.clear();
    api_state.lock().unwrap().jobs.clear();
    clock.advance(Duration::from_secs(1));
    sup.step(&sigterm, &sigusr1);
    assert!(matches!(sup.slots()[0], SlotState::Starting { .. }));
    assert_eq!(*storage.cleaned.lock().unwrap(), Vec::<usize>::new());

    units_state.lock().unwrap().states.insert(
        "aegis-runner-vm@0.service".to_owned(),
        UnitActiveState::Failed,
    );
    clock.advance(Duration::from_secs(1));
    sup.step(&sigterm, &sigusr1);
    assert!(matches!(sup.slots()[0], SlotState::Starting { .. }));
    assert_eq!(*storage.cleaned.lock().unwrap(), Vec::<usize>::new());

    units_state
        .lock()
        .unwrap()
        .pending_jobs
        .insert("aegis-runner-vm@0.service".to_owned(), false);
    clock.advance(Duration::from_secs(15));
    sup.step(&sigterm, &sigusr1);
    assert_eq!(sup.slots()[0], SlotState::Idle);
    assert_eq!(*storage.cleaned.lock().unwrap(), vec![0]);
}

#[test]
fn draining_slot_polls_pickup_to_running_and_double_sigusr1_forces_shutdown() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let sigusr1 = AtomicBool::new(false);
    let (runs, jobs) = queued_run_and_job();
    let mut api = MockApi::new(MockApiState {
        runs,
        jobs,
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
    clock.advance(Duration::from_secs(1));
    sup.step(&sigterm, &sigusr1);
    assert!(matches!(sup.slots()[0], SlotState::WaitingForPickup { .. }));

    sigusr1.store(true, Ordering::Release);
    assert!(!sup.step(&sigterm, &sigusr1));
    assert_eq!(sup.mode(), SupervisorMode::Draining);

    api_state.lock().unwrap().runners.push(GitHubRunner {
        id: 501,
        name: "aegis-vm-box-s0-6553f100-1".to_owned(),
        status: "online".to_owned(),
        busy: true,
    });
    clock.advance(Duration::from_secs(4));
    assert!(!sup.step(&sigterm, &sigusr1));
    assert!(matches!(sup.slots()[0], SlotState::Running { .. }));
    assert_eq!(api_state.lock().unwrap().deleted_ids, Vec::<u64>::new());

    sigusr1.store(true, Ordering::Release);
    assert!(!sup.step(&sigterm, &sigusr1));
    assert_eq!(sup.mode(), SupervisorMode::ShuttingDown);
    assert!(matches!(sup.slots()[0], SlotState::Stopping { .. }));
}

#[test]
fn runner_busy_vs_stale_jobs_prevents_duplicate_vm_and_startup_validates_memory() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let sigusr1 = AtomicBool::new(false);
    let (runs, jobs) = queued_run_and_job();
    let mut api = MockApi::new(MockApiState {
        runs,
        jobs,
        runners: vec![GitHubRunner {
            id: 501,
            name: "aegis-vm-box-s0-6553f100-1".to_owned(),
            status: "online".to_owned(),
            busy: true,
        }],
        ..MockApiState::default()
    });
    let api_state = Arc::clone(&api.state);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let units_state = Arc::clone(&units.state);
    let storage = MockStorage::default();
    let mut sup = make_sup(
        test_config(&["repo-1"]),
        &clock,
        &mut api,
        &resources,
        &mut units,
        &storage,
    );
    sup.startup(&sigterm).unwrap();
    assert!(storage.swept.load(Ordering::Acquire));

    sup.step(&sigterm, &sigusr1);
    assert!(matches!(sup.slots()[0], SlotState::Starting { .. }));
    assert!(matches!(sup.slots()[1], SlotState::Idle));
    assert!(units_state.lock().unwrap().inhibited);
    assert_eq!(units_state.lock().unwrap().killed, Vec::<String>::new());

    clock.advance(Duration::from_secs(4));
    sup.step(&sigterm, &sigusr1);
    assert!(matches!(sup.slots()[0], SlotState::Running { .. }));
    assert!(matches!(sup.slots()[1], SlotState::Idle));

    clock.advance(Duration::from_secs(16));
    sup.step(&sigterm, &sigusr1);
    assert!(matches!(sup.slots()[1], SlotState::Idle));
    assert_eq!(
        api_state
            .lock()
            .unwrap()
            .events
            .iter()
            .filter(|e| e.starts_with("jit:"))
            .count(),
        1
    );

    let mut bad_units = RecordingUnits::new(MockUnitsState {
        unit_mem_bytes: 8 * 1024 * 1024 * 1024,
        ..MockUnitsState::default()
    });
    let mut bad_api = MockApi::new(MockApiState::default());
    let mut bad_sup = make_sup(
        test_config(&["repo-1"]),
        &clock,
        &mut bad_api,
        &resources,
        &mut bad_units,
        &storage,
    );
    assert!(bad_sup.startup(&sigterm).is_err());
}
