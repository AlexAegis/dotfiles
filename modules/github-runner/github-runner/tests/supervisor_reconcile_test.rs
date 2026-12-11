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
    config::VmSizing,
    github::{
        model::{GitHubRunner, WorkflowJob, WorkflowRun},
        rest::DeleteRunnerResult,
    },
    host_resources::ResourceSnapshot,
    slot::state::{SlotDeadlines, SlotState, SupervisorMode},
    supervisor::{Supervisor, SupervisorDeps, SupervisorSettings},
    systemd_units::UnitActiveState,
};
use mock_supervisor::{
    FakeClock, MockApi, MockApiState, MockResources, MockStorage, MockUnitsState, RecordingUnits,
    SharedIdle, test_config,
};
use tempfile::tempdir;

fn build_supervisor<'a>(
    cfg: github_runner::config::Config,
    settings: SupervisorSettings,
    clock: &'a FakeClock,
    api: &'a mut MockApi,
    resources: &'a MockResources,
    units: &'a mut RecordingUnits,
    storage: &'a MockStorage,
) -> Supervisor<'a> {
    Supervisor::new(
        cfg,
        VmSizing::default(),
        settings,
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

fn gh_runner(id: u64, name: &str, busy: bool) -> GitHubRunner {
    GitHubRunner {
        id,
        name: name.to_owned(),
        status: if busy { "online" } else { "offline" }.to_owned(),
        busy,
    }
}

fn default_resources() -> MockResources {
    MockResources(ResourceSnapshot {
        mem_available_mib: 32_768,
        free_disk_gib: 100,
    })
}

fn queued_run_and_job() -> (Vec<WorkflowRun>, Vec<WorkflowJob>) {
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

fn drive_slot0_to_quarantined(
    sup: &mut Supervisor<'_>,
    clock: &FakeClock,
    api_state: &Arc<Mutex<MockApiState>>,
    sigterm: &AtomicBool,
    sigusr1: &AtomicBool,
) {
    sup.step(sigterm, sigusr1);
    assert!(matches!(sup.slots()[0], SlotState::Starting { .. }));
    api_state.lock().unwrap().runs.clear();
    api_state.lock().unwrap().jobs.clear();

    clock.advance(Duration::from_secs(1));
    sup.step(sigterm, sigusr1);
    assert!(matches!(sup.slots()[0], SlotState::WaitingForPickup { .. }));

    clock.advance(Duration::from_secs(5));
    sup.step(sigterm, sigusr1);
    assert!(matches!(sup.slots()[0], SlotState::Stopping { .. }));

    clock.advance(Duration::from_secs(20));
    sup.step(sigterm, sigusr1);
    assert!(matches!(sup.slots()[0], SlotState::ForceKilling { .. }));

    clock.advance(Duration::from_secs(10));
    sup.step(sigterm, sigusr1);
    assert!(matches!(sup.slots()[0], SlotState::QuarantinedUnit { .. }));
}

#[test]
fn two_slot_shutdown_with_quarantined_and_running_exits_bounded_within_45s() {
    let dir = tempdir().unwrap();
    let status_path = dir.path().join("status.json");
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let sigusr1 = AtomicBool::new(false);
    let (runs, jobs) = queued_run_and_job();
    let mut api = MockApi::new(MockApiState {
        runs: runs.clone(),
        jobs: jobs.clone(),
        ..MockApiState::default()
    });
    let api_state = Arc::clone(&api.state);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState {
        stop_clears_active: false,
        kill_clears_active: false,
        ..MockUnitsState::default()
    });
    let units_state = Arc::clone(&units.state);
    let storage = MockStorage::default();
    let mut cfg = test_config(&["repo-1"]);
    cfg.poll_interval_secs = 2;

    let mut sup = build_supervisor(
        cfg,
        SupervisorSettings {
            deadlines: SlotDeadlines {
                pickup: Duration::from_secs(5),
                ..SlotDeadlines::default()
            },
            status_path: Some(status_path),
            ..SupervisorSettings::default()
        },
        &clock,
        &mut api,
        &resources,
        &mut units,
        &storage,
    );

    drive_slot0_to_quarantined(&mut sup, &clock, &api_state, &sigterm, &sigusr1);

    {
        let mut guard = api_state.lock().unwrap();
        guard.runs = runs;
        guard.jobs = jobs;
        guard.runners = vec![gh_runner(502, "aegis-vm-box-s1-6553f100-2", true)];
    }
    clock.advance(Duration::from_secs(2));
    sup.step(&sigterm, &sigusr1);
    clock.advance(Duration::from_secs(3));
    sup.step(&sigterm, &sigusr1);
    assert!(matches!(sup.slots()[1], SlotState::Running { .. }));
    assert!(units_state.lock().unwrap().inhibited);

    let kills_before = units_state
        .lock()
        .unwrap()
        .killed
        .iter()
        .filter(|u| u.as_str() == "aegis-runner-vm@0.service")
        .count();

    sigterm.store(true, Ordering::Release);
    let mut ticks = 0u64;
    while !sup.step(&sigterm, &sigusr1) {
        clock.advance(Duration::from_secs(1));
        ticks += 1;
        assert!(ticks <= 40, "shutdown exceeded bounded timeout at {ticks}s");
    }
    assert!(ticks <= 32, "expected exit by ~30s, took {ticks}s");
    assert!(matches!(
        sup.slots()[0],
        SlotState::ShutdownStuckUnit { .. }
    ));
    assert!(matches!(
        sup.slots()[1],
        SlotState::ShutdownStuckUnit { .. }
    ));
    let kills_after = units_state
        .lock()
        .unwrap()
        .killed
        .iter()
        .filter(|u| u.as_str() == "aegis-runner-vm@0.service")
        .count();
    assert_eq!(kills_after - kills_before, 1);
    assert!(!units_state.lock().unwrap().inhibited);
    assert_eq!(storage.prepared.lock().unwrap().len(), 2);
}

#[test]
fn sigusr1_drains_and_pickup_delete_503_still_cleans_local_slot() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let sigusr1 = AtomicBool::new(false);
    let (runs, jobs) = queued_run_and_job();
    let mut api = MockApi::new(MockApiState {
        runs,
        jobs,
        delete_result: Err("HTTP 503".to_owned()),
        ..MockApiState::default()
    });
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let units_state = Arc::clone(&units.state);
    let storage = MockStorage::default();
    let cfg = test_config(&["repo-1"]);

    let mut sup = build_supervisor(
        cfg.clone(),
        SupervisorSettings {
            deadlines: SlotDeadlines {
                pickup: Duration::from_secs(10),
                ..SlotDeadlines::default()
            },
            ..SupervisorSettings::default()
        },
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

    clock.advance(Duration::from_secs(11));
    assert!(!sup.step(&sigterm, &sigusr1));
    assert!(matches!(sup.slots()[0], SlotState::Stopping { .. }));

    units_state.lock().unwrap().states.insert(
        "aegis-runner-vm@0.service".to_owned(),
        UnitActiveState::Inactive,
    );
    assert!(sup.step(&sigterm, &sigusr1));
    assert_eq!(sup.slots()[0], SlotState::Idle);
    assert_eq!(*storage.cleaned.lock().unwrap(), vec![0]);

    let mut preflight_api = MockApi::new(MockApiState {
        preflight_fail: true,
        delete_result: Ok(DeleteRunnerResult::Deleted),
        ..MockApiState::default()
    });
    let mut preflight_units = RecordingUnits::new(MockUnitsState::default());
    let mut preflight_sup = build_supervisor(
        cfg,
        SupervisorSettings::default(),
        &clock,
        &mut preflight_api,
        &resources,
        &mut preflight_units,
        &storage,
    );
    assert!(preflight_sup.startup(&sigterm).is_err());
}

#[test]
fn reaper_runs_before_scheduling_and_periodic_stale_scan_reaps_orphans() {
    let sigterm = AtomicBool::new(false);
    let sigusr1 = AtomicBool::new(false);
    let (runs, jobs) = queued_run_and_job();
    let resources = default_resources();
    let clock = FakeClock::with_wall(1_700_000_100);
    let mut api = MockApi::new(MockApiState {
        runs,
        jobs,
        runners: vec![
            gh_runner(1, "aegis-vm-box-s0-1000-1", false),
            gh_runner(2, "aegis-vm-box-2-s0-1000-1", false),
        ],
        ..MockApiState::default()
    });
    let api_state = Arc::clone(&api.state);
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let units_state = Arc::clone(&units.state);
    let storage = MockStorage::default();
    let mut sup = build_supervisor(
        test_config(&["repo-1"]),
        SupervisorSettings {
            stale_scan_interval: Duration::from_secs(30),
            ..SupervisorSettings::default()
        },
        &clock,
        &mut api,
        &resources,
        &mut units,
        &storage,
    );
    sup.startup(&sigterm).unwrap();
    sup.step(&sigterm, &sigusr1);

    let first_minted = {
        let guard = api_state.lock().unwrap();
        assert_eq!(guard.deleted_ids, vec![1]);
        assert!(guard.events.len() >= 2);
        assert_eq!(guard.events[0], "delete:1");
        assert!(guard.events[1].starts_with("jit:"));
        assert_eq!(guard.polled_repos.len(), 1);
        guard.events[1].clone()
    };
    assert_eq!(units_state.lock().unwrap().started.len(), 1);

    {
        let mut guard = api_state.lock().unwrap();
        guard.runs.clear();
        guard.jobs.clear();
        guard.runners = vec![
            gh_runner(501, first_minted.trim_start_matches("jit:"), false),
            gh_runner(999, "aegis-vm-box-s1-dead-9", false),
            gh_runner(888, "aegis-vm-box-2-s0-dead-8", false),
        ];
    }
    clock.advance(Duration::from_secs(31));
    sup.step(&sigterm, &sigusr1);
    assert_eq!(api_state.lock().unwrap().deleted_ids, vec![1, 999]);
}

#[test]
fn sequential_supervisor_restarts_mint_distinct_runner_names_and_jit_rate_limit_backs_off() {
    let sigterm = AtomicBool::new(false);
    let sigusr1 = AtomicBool::new(false);
    let (runs, jobs) = queued_run_and_job();
    let resources = default_resources();

    let mint_at = |wall_secs: u64| -> String {
        let clock = FakeClock::with_wall(wall_secs);
        let mut api = MockApi::new(MockApiState {
            runs: runs.clone(),
            jobs: jobs.clone(),
            ..MockApiState::default()
        });
        let state = Arc::clone(&api.state);
        let mut units = RecordingUnits::new(MockUnitsState::default());
        let storage = MockStorage::default();
        let mut sup = build_supervisor(
            test_config(&["repo-1"]),
            SupervisorSettings::default(),
            &clock,
            &mut api,
            &resources,
            &mut units,
            &storage,
        );
        sup.step(&sigterm, &sigusr1);
        state.lock().unwrap().events[0].clone()
    };
    assert_ne!(mint_at(1_700_000_100), mint_at(1_700_000_200));

    let clock = FakeClock::with_wall(1_700_000_300);
    let mut two_jobs = jobs;
    two_jobs.push(WorkflowJob {
        id: 101,
        status: "queued".to_owned(),
        labels: vec!["self-hosted".to_owned(), "aegis-vm".to_owned()],
        runner_name: None,
        created_at: None,
        ..Default::default()
    });
    let mut api = MockApi::new(MockApiState {
        runs,
        jobs: two_jobs,
        jit_rate_limit: Some(Duration::from_secs(60)),
        ..MockApiState::default()
    });
    let state = Arc::clone(&api.state);
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let storage = MockStorage::default();
    let mut sup = build_supervisor(
        test_config(&["repo-1"]),
        SupervisorSettings::default(),
        &clock,
        &mut api,
        &resources,
        &mut units,
        &storage,
    );
    for _ in 0..10 {
        sup.step(&sigterm, &sigusr1);
        clock.advance(Duration::from_secs(1));
    }
    assert_eq!(state.lock().unwrap().jit_calls, 1);

    state.lock().unwrap().jit_rate_limit = None;
    clock.advance(Duration::from_secs(50));
    sup.step(&sigterm, &sigusr1);
    assert_eq!(state.lock().unwrap().jit_calls, 3);
    assert!(matches!(sup.slots()[0], SlotState::Starting { .. }));
    assert!(matches!(sup.slots()[1], SlotState::Starting { .. }));
}
