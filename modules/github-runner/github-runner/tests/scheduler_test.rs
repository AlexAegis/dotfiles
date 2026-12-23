use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

use github_runner::{
    config::RepoKey,
    host_resources::ResourceSnapshot,
    scheduler::{
        AdmissionDecision, AdmissionLimits, JobDemand, Scheduler, check_admission, net_demand,
    },
    slot::state::{RunnerRef, RunningJob, SlotState, SupervisorMode},
};

fn repo(name: &str) -> RepoKey {
    RepoKey {
        owner: "example-org".to_owned(),
        name: name.to_owned(),
    }
}

fn on_an_idle_host(queued: &BTreeMap<RepoKey, usize>) -> JobDemand {
    JobDemand {
        queued: queued.clone(),
        overdue: BTreeMap::new(),
        free_vms: usize::MAX,
    }
}

fn default_limits() -> AdmissionLimits {
    AdmissionLimits {
        vm_ram_mib: 10_240,
        host_reserve_mib: 4096,
        min_free_disk_gib: 25,
    }
}

#[test]
fn admission_enforces_memory_and_disk_floors() {
    let limits = default_limits();
    assert_eq!(
        check_admission(
            ResourceSnapshot {
                mem_available_mib: 14_336,
                free_disk_gib: 25,
            },
            limits
        ),
        AdmissionDecision::Allowed
    );
    assert_eq!(
        check_admission(
            ResourceSnapshot {
                mem_available_mib: 14_335,
                free_disk_gib: 50,
            },
            limits
        ),
        AdmissionDecision::LowMemory {
            available_mib: 14_335,
            required_mib: 14_336,
        }
    );
    assert_eq!(
        check_admission(
            ResourceSnapshot {
                mem_available_mib: 32_768,
                free_disk_gib: 24,
            },
            limits
        ),
        AdmissionDecision::LowDisk {
            free_gib: 24,
            required_gib: 25,
        }
    );
}

#[test]
fn scheduler_rotates_repos_round_robin_and_caps_by_projected_memory() {
    let repos = vec![repo("alpha"), repo("beta"), repo("gamma")];
    let mut queued = BTreeMap::new();
    queued.insert(repo("alpha"), 2);
    queued.insert(repo("beta"), 2);
    queued.insert(repo("gamma"), 2);

    let mut scheduler = Scheduler::default();
    let slots = vec![SlotState::Idle, SlotState::Idle];
    let now = Instant::now();

    let first = scheduler.plan_assignments(
        SupervisorMode::Active,
        &repos,
        &on_an_idle_host(&queued),
        &slots,
        ResourceSnapshot {
            mem_available_mib: 30_000,
            free_disk_gib: 80,
        },
        default_limits(),
        now,
    );
    assert_eq!(first, vec![(0, repo("alpha")), (1, repo("beta"))]);

    let second = scheduler.plan_assignments(
        SupervisorMode::Active,
        &repos,
        &on_an_idle_host(&queued),
        &slots,
        ResourceSnapshot {
            mem_available_mib: 30_000,
            free_disk_gib: 80,
        },
        default_limits(),
        now,
    );
    assert_eq!(second, vec![(0, repo("gamma")), (1, repo("alpha"))]);

    let single_fit = scheduler.plan_assignments(
        SupervisorMode::Active,
        &repos,
        &on_an_idle_host(&queued),
        &slots,
        ResourceSnapshot {
            mem_available_mib: 16_000,
            free_disk_gib: 80,
        },
        default_limits(),
        now,
    );
    assert_eq!(single_fit, vec![(0, repo("beta"))]);
}

#[test]
fn lag_grace_blocks_duplicate_vm_briefly_then_releases_unmatched_slot() {
    let t0 = Instant::now();
    let lag_grace = Duration::from_secs(30);
    let repos = vec![repo("alpha")];
    let mut raw = BTreeMap::new();
    raw.insert(repo("alpha"), 1);

    let mut running_slot = SlotState::Running {
        runner: RunnerRef {
            repo: repo("alpha"),
            runner_id: 7,
            runner_name: "aegis-vm-box-s0-1".to_owned(),
        },
        busy_since: t0,
        job: None,
        deadline: t0 + Duration::from_mins(365),
    };

    let during_grace = net_demand(
        &repos,
        &raw,
        std::slice::from_ref(&running_slot),
        t0 + Duration::from_secs(29),
        lag_grace,
    );
    assert!(during_grace.is_empty());

    let after_grace = net_demand(
        &repos,
        &raw,
        std::slice::from_ref(&running_slot),
        t0 + Duration::from_secs(30),
        lag_grace,
    );
    assert_eq!(after_grace.get(&repo("alpha")), Some(&1));

    running_slot.observe_job(
        "aegis-vm-box-s0-1",
        &RunningJob {
            job_id: 100,
            run_id: Some(1),
            name: "build".to_owned(),
        },
    );
    let after_observed = net_demand(
        &repos,
        &raw,
        std::slice::from_ref(&running_slot),
        t0 + Duration::from_secs(5),
        lag_grace,
    );
    assert_eq!(after_observed.get(&repo("alpha")), Some(&1));
}

#[test]
fn scheduler_refuses_assignments_in_draining_or_shutting_down() {
    let repos = vec![repo("alpha")];
    let mut queued = BTreeMap::new();
    queued.insert(repo("alpha"), 3);
    let slots = vec![SlotState::Idle];
    let resources = ResourceSnapshot {
        mem_available_mib: 32_768,
        free_disk_gib: 100,
    };
    let mut scheduler = Scheduler::default();
    let now = Instant::now();

    for mode in [SupervisorMode::Draining, SupervisorMode::ShuttingDown] {
        let planned = scheduler.plan_assignments(
            mode,
            &repos,
            &on_an_idle_host(&queued),
            &slots,
            resources,
            default_limits(),
            now,
        );
        assert_eq!(planned, Vec::new());
    }
}

#[test]
fn scheduler_deducts_uncommitted_ram_for_starting_and_waiting_slots() {
    let repos = vec![repo("alpha"), repo("beta")];
    let mut queued = BTreeMap::new();
    queued.insert(repo("beta"), 1);
    let now = Instant::now();
    let tight = ResourceSnapshot {
        mem_available_mib: 16_000,
        free_disk_gib: 80,
    };
    let roomy = ResourceSnapshot {
        mem_available_mib: 26_000,
        free_disk_gib: 80,
    };
    let runner = RunnerRef {
        repo: repo("alpha"),
        runner_id: 11,
        runner_name: "aegis-vm-box-s0-1-1".to_owned(),
    };

    let starting_slots = vec![
        SlotState::Starting {
            repo: repo("alpha"),
            runner: None,
            deadline: now + Duration::from_secs(60),
        },
        SlotState::Idle,
    ];
    let waiting_slots = vec![
        SlotState::WaitingForPickup {
            runner: runner.clone(),
            deadline: now + Duration::from_secs(90),
        },
        SlotState::Idle,
    ];
    let running_slots = vec![
        SlotState::Running {
            runner,
            busy_since: now,
            job: Some(RunningJob {
                job_id: 100,
                run_id: None,
                name: String::new(),
            }),
            deadline: now + Duration::from_mins(365),
        },
        SlotState::Idle,
    ];

    let mut scheduler = Scheduler::default();
    assert_eq!(
        scheduler.plan_assignments(
            SupervisorMode::Active,
            &repos,
            &on_an_idle_host(&queued),
            &starting_slots,
            tight,
            default_limits(),
            now,
        ),
        Vec::new()
    );
    assert_eq!(
        scheduler.plan_assignments(
            SupervisorMode::Active,
            &repos,
            &on_an_idle_host(&queued),
            &waiting_slots,
            tight,
            default_limits(),
            now,
        ),
        Vec::new()
    );
    assert_eq!(
        scheduler.plan_assignments(
            SupervisorMode::Active,
            &repos,
            &on_an_idle_host(&queued),
            &starting_slots,
            roomy,
            default_limits(),
            now,
        ),
        vec![(1, repo("beta"))]
    );
    assert_eq!(
        scheduler.plan_assignments(
            SupervisorMode::Active,
            &repos,
            &on_an_idle_host(&queued),
            &running_slots,
            tight,
            default_limits(),
            now,
        ),
        vec![(1, repo("beta"))]
    );
}
