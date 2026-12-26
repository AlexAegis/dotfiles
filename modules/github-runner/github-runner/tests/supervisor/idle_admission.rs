use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anyhow::{Result, bail};
use github_runner::{
    clock::Clock,
    config::{RepoKey, VmSizing},
    github::{
        model::{GitHubRunner, WorkflowJob, WorkflowRun},
        poller::RepoPoller,
        rate_limit::RepoRateLimits,
    },
    host_resources::{HostResources, ResourceSnapshot},
    runtime_state::{StatusFile, StatusSnapshot, read_status},
    slot::state::SlotState,
    supervisor::{DrainSignals, Supervisor, SupervisorDeps, SupervisorSettings},
    systemd_units::UnitActiveState,
};
use jiff::Timestamp;
use tempfile::tempdir;

use crate::{
    lifecycle::default_resources,
    mock_supervisor::{
        FakeClock, MockApi, MockApiState, MockStorage, MockUnitsState, RecordingUnits, SharedIdle,
        test_config,
    },
};

pub const NOW: u64 = 1_765_500_000;
const HOUR: u64 = 3600;

pub fn queued_job(id: u64, age_hours: u64) -> WorkflowJob {
    let created = Timestamp::from_second(i64::try_from(NOW - age_hours * HOUR).unwrap()).unwrap();
    WorkflowJob {
        id,
        status: "queued".to_owned(),
        labels: vec!["self-hosted".to_owned(), "aegis-vm".to_owned()],
        runner_name: None,
        created_at: Some(created.to_string()),
        ..Default::default()
    }
}

pub fn api_with_jobs(jobs: Vec<WorkflowJob>) -> MockApi {
    MockApi::new(MockApiState {
        runs: vec![WorkflowRun {
            id: 1,
            status: Some("queued".to_owned()),
        }],
        jobs,
        ..MockApiState::default()
    })
}

/// Lets the runner of the first started VM take the first job.
pub fn pick_up_first_job(api: &mut MockApiState) {
    let runner_name = api.events[0].strip_prefix("jit:").unwrap().to_owned();
    api.jobs[0].status = "in_progress".to_owned();
    api.runners.push(GitHubRunner {
        id: 501,
        name: runner_name,
        status: "online".to_owned(),
        busy: true,
    });
}

pub fn supervisor<'a>(
    clock: &'a FakeClock,
    api: &'a mut MockApi,
    resources: &'a dyn HostResources,
    units: &'a mut RecordingUnits,
    storage: &'a MockStorage,
    idle: &SharedIdle,
    status_path: Option<PathBuf>,
) -> Supervisor<'a> {
    Supervisor::new(
        test_config(&["repo-1"]),
        VmSizing::default(),
        SupervisorSettings {
            status_path,
            ..SupervisorSettings::default()
        },
        SupervisorDeps {
            clock,
            api,
            resources,
            units,
            storage,
            idle: Box::new(idle.clone()),
        },
    )
}

pub fn status(path: &Path) -> StatusSnapshot {
    let StatusFile::Valid(status) = read_status(path).unwrap() else {
        panic!("no status snapshot");
    };
    status
}

struct FailingResources;

impl HostResources for FailingResources {
    fn snapshot(&self) -> Result<ResourceSnapshot> {
        bail!("injected snapshot failure")
    }
}

#[test]
fn should_hold_a_new_job_while_the_host_is_busy_and_start_it_when_idle() {
    let clock = FakeClock::with_wall(NOW);
    let (sigterm, drain) = (AtomicBool::new(false), DrainSignals::default());
    let mut api = api_with_jobs(vec![queued_job(100, 0)]);
    let api_state = Arc::clone(&api.state);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let units_state = Arc::clone(&units.state);
    let storage = MockStorage::default();
    let idle = SharedIdle::new(false);
    let status_dir = tempdir().unwrap();
    let status_path = status_dir.path().join("status.json");
    let mut sup = supervisor(
        &clock,
        &mut api,
        &resources,
        &mut units,
        &storage,
        &idle,
        Some(status_path.clone()),
    );
    for _ in 0..3 {
        sup.step(&sigterm, &drain);
        clock.advance(Duration::from_secs(5));
    }
    assert_eq!(api_state.lock().unwrap().jit_calls, 0);
    assert!(units_state.lock().unwrap().inhibited);
    let held = status(&status_path);
    assert_eq!(held.idle.waiting_jobs, 1);
    assert_eq!(held.idle.oldest_waiting_job_age_secs, Some(10));
    assert_eq!(held.idle.host_state, "busy");

    idle.idle.store(true, Ordering::Release);
    sup.step(&sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);
    let started = status(&status_path);
    assert_eq!(started.idle.host_state, "idle");
    assert_eq!(started.idle.waiting_jobs, 0);
}

#[test]
fn should_start_only_the_overdue_job_while_busy_and_none_after_its_vm_ends() {
    let clock = FakeClock::with_wall(NOW);
    let (sigterm, drain) = (AtomicBool::new(false), DrainSignals::default());
    let mut api = api_with_jobs(vec![queued_job(100, 21), queued_job(101, 0)]);
    let api_state = Arc::clone(&api.state);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let units_state = Arc::clone(&units.state);
    let storage = MockStorage::default();
    let idle = SharedIdle::new(false);
    let mut sup = supervisor(
        &clock, &mut api, &resources, &mut units, &storage, &idle, None,
    );
    sup.step(&sigterm, &drain);
    {
        let mut api = api_state.lock().unwrap();
        assert_eq!(api.jit_calls, 1);
        pick_up_first_job(&mut api);
    }
    for _ in 0..4 {
        clock.advance(Duration::from_secs(5));
        sup.step(&sigterm, &drain);
    }
    assert!(matches!(sup.slots()[0], SlotState::Running { .. }));

    api_state.lock().unwrap().jobs.remove(0);
    api_state.lock().unwrap().runners.clear();
    units_state.lock().unwrap().states.insert(
        "aegis-runner-vm@0.service".to_owned(),
        UnitActiveState::Inactive,
    );
    for _ in 0..12 {
        clock.advance(Duration::from_secs(5));
        sup.step(&sigterm, &drain);
    }
    assert_eq!(sup.slots()[0], SlotState::Idle);
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);
}

#[test]
fn should_release_the_sleep_block_of_waiting_jobs_when_draining_and_keep_measuring() {
    let clock = FakeClock::with_wall(NOW);
    let (sigterm, drain) = (AtomicBool::new(false), DrainSignals::default());
    let mut api = api_with_jobs(vec![queued_job(100, 0)]);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let units_state = Arc::clone(&units.state);
    let storage = MockStorage::default();
    let idle = SharedIdle::new(false);
    let mut sup = supervisor(
        &clock, &mut api, &resources, &mut units, &storage, &idle, None,
    );
    sup.step(&sigterm, &drain);
    assert!(units_state.lock().unwrap().inhibited);
    drain.drain_or_stop.store(true, Ordering::Release);
    clock.advance(Duration::from_secs(1));
    sup.step(&sigterm, &drain);
    assert!(!units_state.lock().unwrap().inhibited);
    let before = idle.observed.load(Ordering::Acquire);
    for _ in 0..3 {
        clock.advance(Duration::from_secs(1));
        sup.step(&sigterm, &drain);
    }
    assert_eq!(idle.observed.load(Ordering::Acquire), before + 3);
}

#[test]
fn should_keep_the_sleep_block_and_the_waiting_jobs_through_a_rate_limit() {
    let clock = FakeClock::with_wall(NOW);
    let (sigterm, drain) = (AtomicBool::new(false), DrainSignals::default());
    let mut api = api_with_jobs(vec![queued_job(100, 0)]);
    let api_state = Arc::clone(&api.state);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let units_state = Arc::clone(&units.state);
    let storage = MockStorage::default();
    let idle = SharedIdle::new(false);
    let status_dir = tempdir().unwrap();
    let status_path = status_dir.path().join("status.json");
    let mut sup = supervisor(
        &clock,
        &mut api,
        &resources,
        &mut units,
        &storage,
        &idle,
        Some(status_path.clone()),
    );
    sup.step(&sigterm, &drain);
    assert!(units_state.lock().unwrap().inhibited);
    api_state.lock().unwrap().poll_rate_limit = Some(Duration::from_secs(3600));
    for _ in 0..5 {
        clock.advance(Duration::from_secs(16));
        sup.step(&sigterm, &drain);
    }
    assert!(units_state.lock().unwrap().inhibited);
    assert_eq!(status(&status_path).idle.waiting_jobs, 1);
    assert_eq!(api_state.lock().unwrap().jit_calls, 0);
}

#[test]
fn should_not_count_a_job_whose_slot_starts_as_waiting() {
    let clock = FakeClock::with_wall(NOW);
    let (sigterm, drain) = (AtomicBool::new(false), DrainSignals::default());
    let mut api = api_with_jobs(vec![queued_job(100, 0)]);
    let api_state = Arc::clone(&api.state);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let storage = MockStorage::default();
    let idle = SharedIdle::new(true);
    let status_dir = tempdir().unwrap();
    let status_path = status_dir.path().join("status.json");
    let mut sup = supervisor(
        &clock,
        &mut api,
        &resources,
        &mut units,
        &storage,
        &idle,
        Some(status_path.clone()),
    );
    sup.step(&sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);
    idle.idle.store(false, Ordering::Release);
    clock.advance(Duration::from_secs(1));
    sup.step(&sigterm, &drain);
    assert!(
        sup.slots()[0]
            .counts_against_queued_demand(&BTreeMap::new(), Duration::ZERO)
            .is_some()
    );
    let wait = status(&status_path);
    assert_eq!(wait.idle.host_state, "busy");
    assert_eq!(wait.idle.waiting_jobs, 0);
}

#[test]
fn should_count_waiting_jobs_when_the_resource_snapshot_fails() {
    let clock = FakeClock::with_wall(NOW);
    let (sigterm, drain) = (AtomicBool::new(false), DrainSignals::default());
    let mut api = api_with_jobs(vec![queued_job(100, 0)]);
    let resources = FailingResources;
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let units_state = Arc::clone(&units.state);
    let storage = MockStorage::default();
    let idle = SharedIdle::new(false);
    let status_dir = tempdir().unwrap();
    let status_path = status_dir.path().join("status.json");
    let mut sup = supervisor(
        &clock,
        &mut api,
        &resources,
        &mut units,
        &storage,
        &idle,
        Some(status_path.clone()),
    );
    sup.step(&sigterm, &drain);
    assert_eq!(status(&status_path).idle.waiting_jobs, 1);
    assert!(units_state.lock().unwrap().inhibited);
}

fn repo_1() -> RepoKey {
    RepoKey {
        owner: "example-org".to_owned(),
        name: "repo-1".to_owned(),
    }
}

#[test]
fn should_keep_job_ages_through_a_rate_limit_and_drop_the_oldest_unobserved_job() {
    let clock = FakeClock::with_wall(NOW);
    let abort = AtomicBool::new(false);
    let mut api = api_with_jobs(vec![queued_job(100, 21), queued_job(101, 1)]);
    let api_state = Arc::clone(&api.state);
    let labels = test_config(&["repo-1"]).runner_labels;
    let mut poller = RepoPoller::new(vec![repo_1()], 15, 90, labels, clock.now());
    let mut limits = RepoRateLimits::default();
    let oldest =
        |poller: &RepoPoller| poller.queued_demand()[&repo_1()].age_secs(0, clock.wall_unix_secs());
    poller.poll_due(&mut api, &mut [], &mut limits, &clock, &abort);
    assert_eq!(oldest(&poller), Some(21 * HOUR));

    api_state.lock().unwrap().poll_rate_limit = Some(Duration::from_secs(60));
    clock.advance(Duration::from_secs(16));
    poller.poll_due(&mut api, &mut [], &mut limits, &clock, &abort);
    assert_eq!(oldest(&poller), Some(21 * HOUR + 16));
    assert_eq!(poller.queued_counts(&limits, clock.now())[&repo_1()], 0);

    api_state.lock().unwrap().poll_rate_limit = None;
    clock.advance(Duration::from_secs(61));
    poller.poll_due(&mut api, &mut [], &mut limits, &clock, &abort);
    assert_eq!(oldest(&poller), Some(21 * HOUR + 77));
    assert_eq!(poller.queued_counts(&limits, clock.now())[&repo_1()], 2);

    poller.note_unobserved_job_finished(&repo_1(), clock.now());
    assert_eq!(oldest(&poller), Some(HOUR + 77));
}

#[test]
fn should_recheck_idle_state_after_polling_before_starting_a_job() {
    let clock = FakeClock::with_wall(NOW);
    let (sigterm, drain) = (AtomicBool::new(false), DrainSignals::default());
    let idle = SharedIdle::new(true);
    let mut api = MockApi::new(MockApiState {
        runs: vec![WorkflowRun {
            id: 1,
            status: Some("queued".to_owned()),
        }],
        jobs: vec![queued_job(100, 0)],
        clear_idle_on_first_poll: Some(Arc::clone(&idle.idle)),
        ..MockApiState::default()
    });
    let api_state = Arc::clone(&api.state);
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
        &idle,
        Some(status_path.clone()),
    );

    sup.step(&sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().jit_calls, 0);
    assert!(units_state.lock().unwrap().inhibited);
    let held = status(&status_path);
    assert_eq!(held.idle.host_state, "busy");
    assert_eq!(held.idle.waiting_jobs, 1);

    idle.idle.store(true, Ordering::Release);
    sup.step(&sigterm, &drain);
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);
    let started = status(&status_path);
    assert_eq!(started.idle.host_state, "idle");
    assert_eq!(started.idle.waiting_jobs, 0);
}
