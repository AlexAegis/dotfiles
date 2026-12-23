use std::{
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use github_runner::{
    config::{RepoKey, VmSizing},
    github::model::WorkflowJob,
    host_resources::ResourceSnapshot,
    idle::signal::{HostState, IdleReading, IdleSignal},
    slot::state::{RunnerRef, SlotState},
    supervisor::{DrainSignals, Supervisor, SupervisorDeps, SupervisorSettings},
    systemd_units::UnitActiveState,
};
use tempfile::tempdir;

use crate::{
    idle_admission::{NOW, api_with_jobs, pick_up_first_job, queued_job, status},
    mock_supervisor::{
        FakeClock, MockApiState, MockResources, MockStorage, MockUnitsState, RecordingUnits,
        test_config,
    },
};

#[derive(Clone)]
struct HostLoad(Arc<Mutex<HostState>>);

impl IdleSignal for HostLoad {
    fn observe(&mut self) -> IdleReading {
        IdleReading {
            state: *self.0.lock().unwrap(),
            busy_percent: None,
        }
    }
}

struct Host<'a> {
    supervisor: Supervisor<'a>,
    clock: &'a FakeClock,
    api: Arc<Mutex<MockApiState>>,
    units: Arc<Mutex<MockUnitsState>>,
    storage: &'a MockStorage,
    load: HostLoad,
}

impl Host<'_> {
    /// Runs a step of the supervisor every five seconds at the load.
    fn run(&mut self, load: HostState, steps: usize) {
        *self.load.0.lock().unwrap() = load;
        for _ in 0..steps {
            self.supervisor
                .step(&AtomicBool::new(false), &DrainSignals::default());
            self.clock.advance(Duration::from_secs(5));
        }
    }

    fn started_vms(&self) -> usize {
        self.api.lock().unwrap().jit_calls
    }

    fn slot_name(&self, slot: usize) -> &'static str {
        self.supervisor.slots()[slot].name()
    }
}

fn on_host<T>(
    max_vms: usize,
    jobs: Vec<WorkflowJob>,
    status_path: Option<PathBuf>,
    check: impl FnOnce(&mut Host<'_>) -> T,
) -> T {
    let clock = FakeClock::with_wall(NOW);
    let mut api = api_with_jobs(jobs);
    let api_state = Arc::clone(&api.state);
    let resources = MockResources(ResourceSnapshot {
        mem_available_mib: 65_536,
        free_disk_gib: 100,
    });
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let units_state = Arc::clone(&units.state);
    let storage = MockStorage::default();
    let load = HostLoad(Arc::new(Mutex::new(HostState::Measuring)));
    let mut config = test_config(&["repo-1"]);
    config.max_concurrent_vms = max_vms;
    let supervisor = Supervisor::new(
        config,
        VmSizing::default(),
        SupervisorSettings {
            status_path,
            ..SupervisorSettings::default()
        },
        SupervisorDeps {
            clock: &clock,
            api: &mut api,
            resources: &resources,
            units: &mut units,
            storage: &storage,
            idle: Box::new(load.clone()),
        },
    );
    check(&mut Host {
        supervisor,
        clock: &clock,
        api: api_state,
        units: units_state,
        storage: &storage,
        load,
    })
}

/// The number of VMs started so far after three steps at each of the `loads`.
fn started_vms(max_vms: usize, jobs: Vec<WorkflowJob>, loads: &[HostState]) -> Vec<usize> {
    on_host(max_vms, jobs, None, |host| {
        loads
            .iter()
            .map(|load| {
                host.run(*load, 3);
                host.started_vms()
            })
            .collect()
    })
}

#[test]
fn should_start_one_vm_below_the_limit_of_the_first_vm_and_the_others_when_idle() {
    let jobs = vec![queued_job(100, 0), queued_job(101, 0), queued_job(102, 0)];
    for load in [HostState::FirstVmOnly, HostState::CpuPeak] {
        for max_vms in 1..=3 {
            assert_eq!(
                started_vms(max_vms, jobs.clone(), &[load, HostState::Idle]),
                vec![1, max_vms],
                "{load:?} with {max_vms} VMs"
            );
        }
    }
}

#[test]
fn should_start_no_vm_for_a_new_job_on_a_busy_or_unknown_host() {
    let loads = [
        HostState::Busy,
        HostState::Measuring,
        HostState::Unreadable,
        HostState::FirstVmOnly,
    ];
    assert_eq!(
        started_vms(2, vec![queued_job(100, 0)], &loads),
        vec![0, 0, 0, 1]
    );
}

#[test]
fn should_start_every_overdue_job_on_a_busy_host_and_hold_the_new_one() {
    let jobs = vec![queued_job(100, 0), queued_job(101, 22), queued_job(102, 21)];
    let loads = [HostState::Busy, HostState::FirstVmOnly, HostState::Idle];
    assert_eq!(started_vms(3, jobs, &loads), vec![2, 2, 3]);
}

#[test]
fn should_use_up_the_first_vm_with_an_overdue_job() {
    let jobs = vec![queued_job(100, 21), queued_job(101, 0)];
    let loads = [HostState::FirstVmOnly, HostState::Idle];
    assert_eq!(started_vms(2, jobs, &loads), vec![1, 2]);
}

#[test]
fn should_hold_a_new_job_while_the_first_vm_runs_one() {
    let jobs = vec![queued_job(100, 0), queued_job(101, 0)];
    let status_dir = tempdir().unwrap();
    let status_path = status_dir.path().join("status.json");
    let waiting_jobs = || status(&status_path).idle.waiting_jobs;
    on_host(2, jobs, Some(status_path.clone()), |host| {
        host.run(HostState::FirstVmOnly, 1);
        pick_up_first_job(&mut host.api.lock().unwrap());
        host.run(HostState::FirstVmOnly, 12);
        assert_eq!(host.slot_name(0), "running");
        assert_eq!((host.started_vms(), waiting_jobs()), (1, 1));
        host.run(HostState::Idle, 1);
        assert_eq!((host.started_vms(), waiting_jobs()), (2, 0));
    });
}

#[test]
fn should_hold_a_new_job_until_the_unit_of_a_stuck_vm_ends() {
    let jobs = vec![queued_job(100, 0), queued_job(101, 0)];
    on_host(2, jobs, None, |host| {
        let mut passed: Vec<&str> = (0..30)
            .map(|_| {
                host.run(HostState::FirstVmOnly, 1);
                assert_eq!(host.started_vms(), 1, "{}", host.slot_name(0));
                host.slot_name(0)
            })
            .collect();
        passed.dedup();
        assert_eq!(
            passed[..5],
            [
                "starting",
                "waiting_for_pickup",
                "stopping",
                "force_killing",
                "quarantined_unit"
            ]
        );

        host.storage.fail_clean.store(true, Ordering::Release);
        host.units.lock().unwrap().states.insert(
            "aegis-runner-vm@0.service".to_owned(),
            UnitActiveState::Inactive,
        );
        host.run(HostState::FirstVmOnly, 1);
        assert_eq!(
            (host.slot_name(0), host.slot_name(1), host.started_vms()),
            ("quarantined_clean", "starting", 2)
        );
    });
}

#[test]
fn should_count_each_slot_that_may_run_a_vm() {
    let deadline = Instant::now();
    let repo = RepoKey {
        owner: "example-org".to_owned(),
        name: "repo-1".to_owned(),
    };
    let runner = RunnerRef {
        repo: repo.clone(),
        runner_id: 501,
        runner_name: "aegis-vm-box-s0-1-1".to_owned(),
    };
    for (slot, counts) in [
        (SlotState::Idle, false),
        (SlotState::Cleaning { attempts: 1 }, false),
        (
            SlotState::QuarantinedClean {
                retry_at: deadline,
                attempts: 1,
            },
            false,
        ),
        (
            SlotState::Starting {
                repo,
                runner: None,
                deadline,
            },
            true,
        ),
        (
            SlotState::WaitingForPickup {
                runner: runner.clone(),
                deadline,
            },
            true,
        ),
        (
            SlotState::DeletingRunner {
                runner: runner.clone(),
                deadline,
            },
            true,
        ),
        (
            SlotState::Running {
                runner,
                busy_since: deadline,
                job: None,
                deadline,
            },
            true,
        ),
        (
            SlotState::Stopping {
                runner: None,
                queue_reaper_on_exit: false,
                deadline,
            },
            true,
        ),
        (
            SlotState::ForceKilling {
                runner: None,
                queue_reaper_on_exit: false,
                deadline,
                attempts: 1,
            },
            true,
        ),
        (
            SlotState::QuarantinedUnit {
                runner: None,
                queue_reaper_on_exit: false,
                retry_at: deadline,
                attempts: 1,
            },
            true,
        ),
        (SlotState::ShutdownStuckUnit { runner: None }, true),
    ] {
        assert_eq!(slot.may_run_vm(), counts, "{}", slot.name());
    }
}
