use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

use github_runner::{
    config::RepoKey,
    host_resources::ResourceSnapshot,
    scheduler::{AdmissionLimits, JobDemand, Scheduler},
    slot::state::{SlotState, SupervisorMode},
};

fn repo(name: &str) -> RepoKey {
    RepoKey {
        owner: "example-org".to_owned(),
        name: name.to_owned(),
    }
}

/// The repositories that get a VM. Each entry of `jobs` names a repository, its
/// queued jobs and the overdue ones among them.
fn planned(jobs: &[(&str, usize, usize)], free_vms: usize, slots: &[SlotState]) -> Vec<RepoKey> {
    let count = |of: fn(&(&str, usize, usize)) -> usize| -> BTreeMap<RepoKey, usize> {
        jobs.iter().map(|job| (repo(job.0), of(job))).collect()
    };
    let repos: Vec<RepoKey> = jobs.iter().map(|job| repo(job.0)).collect();
    Scheduler::default()
        .plan_assignments(
            SupervisorMode::Active,
            &repos,
            &JobDemand {
                queued: count(|job| job.1),
                overdue: count(|job| job.2),
                read_at: BTreeMap::new(),
                free_vms,
            },
            slots,
            ResourceSnapshot {
                mem_available_mib: 65_536,
                free_disk_gib: 100,
            },
            AdmissionLimits {
                vm_ram_mib: 10_240,
                host_reserve_mib: 4096,
                min_free_disk_gib: 25,
            },
        )
        .into_iter()
        .map(|(_, repo)| repo)
        .collect()
}

const IDLE: SlotState = SlotState::Idle;

fn starting(name: &str) -> SlotState {
    SlotState::Starting {
        repo: repo(name),
        runner: None,
        deadline: Instant::now() + Duration::from_secs(60),
    }
}

#[test]
fn should_start_overdue_jobs_first_and_count_them_as_started_vms() {
    let jobs = [("alpha", 1, 0), ("beta", 1, 0), ("gamma", 2, 2)];
    let slots = [IDLE, IDLE, IDLE];
    let both_overdue = vec![repo("gamma"), repo("gamma")];
    assert_eq!(planned(&jobs, 0, &slots), both_overdue);
    assert_eq!(planned(&jobs, 1, &slots), both_overdue);
    assert_eq!(planned(&jobs, 2, &slots), both_overdue);
    assert_eq!(
        planned(&jobs, 3, &slots),
        vec![repo("gamma"), repo("gamma"), repo("alpha")]
    );
}

#[test]
fn should_start_an_overdue_job_only_once() {
    let slots = [IDLE, IDLE];
    assert_eq!(planned(&[("alpha", 1, 1)], 2, &slots), vec![repo("alpha")]);
}

#[test]
fn should_not_start_an_overdue_job_again_that_a_starting_vm_covers() {
    let slots = [starting("alpha"), IDLE];
    assert_eq!(planned(&[("alpha", 2, 1)], 0, &slots), vec![]);
    assert_eq!(planned(&[("alpha", 2, 1)], 1, &slots), vec![repo("alpha")]);
}

#[test]
fn should_not_start_an_overdue_job_that_an_earlier_filter_held_back() {
    let jobs = [("alpha", 0, 2), ("beta", 1, 0)];
    assert_eq!(planned(&jobs, 1, &[IDLE]), vec![repo("beta")]);
}

#[test]
fn should_start_new_jobs_only_up_to_the_free_vms() {
    let jobs = [("alpha", 2, 0), ("beta", 1, 0)];
    let slots = [IDLE, IDLE, IDLE];
    assert_eq!(planned(&jobs, 0, &slots), vec![]);
    assert_eq!(planned(&jobs, 1, &slots), vec![repo("alpha")]);
    assert_eq!(planned(&jobs, 2, &slots), vec![repo("alpha"), repo("beta")]);
}
