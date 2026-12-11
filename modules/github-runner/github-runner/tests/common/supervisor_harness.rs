use std::{sync::atomic::AtomicBool, time::Duration};

use github_runner::{
    config::{Config, VmSizing},
    github::model::{GitHubRunner, WorkflowJob, WorkflowRun},
    host_resources::ResourceSnapshot,
    supervisor::{DrainSignals, Supervisor, SupervisorDeps, SupervisorSettings},
};

use super::mock_supervisor::{
    FakeClock, MockApi, MockResources, MockStorage, RecordingUnits, SharedIdle, test_config,
};

pub fn default_resources() -> MockResources {
    MockResources(ResourceSnapshot {
        mem_available_mib: 32_768,
        free_disk_gib: 100,
    })
}

pub fn queued_run_and_jobs(job_count: usize) -> (Vec<WorkflowRun>, Vec<WorkflowJob>) {
    let jobs = (0..job_count)
        .map(|idx| WorkflowJob {
            id: 100 + idx as u64,
            status: "queued".to_owned(),
            labels: vec!["self-hosted".to_owned(), "aegis-vm".to_owned()],
            runner_name: None,
            created_at: None,
            ..Default::default()
        })
        .collect();
    (
        vec![WorkflowRun {
            id: 1,
            status: Some("queued".to_owned()),
        }],
        jobs,
    )
}

pub fn stale_runner(id: u64) -> GitHubRunner {
    GitHubRunner {
        id,
        name: format!("aegis-vm-box-s0-1-{id}"),
        status: "offline".to_owned(),
        busy: false,
    }
}

pub fn single_slot_config() -> Config {
    let mut cfg = test_config(&["repo-1"]);
    cfg.max_concurrent_vms = 1;
    cfg
}

pub fn make_sup<'a>(
    cfg: Config,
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

pub fn step_after(
    sup: &mut Supervisor<'_>,
    clock: &FakeClock,
    secs: u64,
    sigterm: &AtomicBool,
    drain: &DrainSignals,
) {
    clock.advance(Duration::from_secs(secs));
    sup.step(sigterm, drain);
}
