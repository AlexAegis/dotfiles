use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use github_runner::{
    clock::Clock, config::RepoKey, github::model::GitHubRunner, supervisor::DrainSignals,
    systemd_units::UnitActiveState,
};

use crate::{
    idle_admission::{api_with_jobs, supervisor},
    lifecycle::default_resources,
    mock_supervisor::{FakeClock, MockStorage, MockUnitsState, RecordingUnits, SharedIdle},
    slow_github::{Host, repositories},
};

fn secs(value: f64) -> Duration {
    Duration::from_secs_f64(value)
}

fn wait_after_a_vm_that_ran_for(run_time: Duration, queued_runs: u64) -> Duration {
    let host = Host::with_slots(1);
    let repo = &repositories()[30];
    host.server().add_run(repo, 1, "aegis-vm");
    let mut taken = false;
    let mut ended = None;
    host.supervise(|server, units| {
        let Some(&first_start) = server.vm_starts.first() else {
            return true;
        };
        if !taken && host.clock.now() >= first_start + secs(15.0) {
            taken = true;
            server.start_job(repo, 1);
            (2..2 + queued_runs).for_each(|run_id| server.add_run(repo, run_id, "aegis-vm"));
        }
        if ended.is_none() && host.clock.now() >= first_start + run_time {
            ended = Some(first_start + run_time);
            server.end_job(repo, 1);
            let unit = "aegis-runner-vm@0.service".to_owned();
            units.states.insert(unit, UnitActiveState::Inactive);
        }
        server.vm_starts.len() < 2
    });
    host.wait_for_vm(1, ended.unwrap())
}

#[test]
fn should_start_the_next_vm_soon_after_the_end_of_a_vm() {
    for queued_runs in [1, 40] {
        for step in 0..20 {
            let run_time = secs(540.0 + 3.1 * f64::from(step));
            let wait = wait_after_a_vm_that_ran_for(run_time, queued_runs);
            assert!(
                wait <= secs(8.0),
                "{wait:?} after a VM of {run_time:?} with {queued_runs} queued runs"
            );
        }
    }
}

fn wait_of_a_new_run_in(repo: &RepoKey, created: Duration, host: &Host) -> Duration {
    let created = host.started + created;
    let mut is_created = false;
    host.supervise(|server, _| {
        if !is_created && host.clock.now() >= created {
            is_created = true;
            server.add_run(repo, 1, "aegis-vm");
        }
        server.vm_starts.is_empty()
    });
    host.wait_for_vm(0, created)
}

#[test]
fn should_soon_start_a_vm_for_a_new_run_of_a_repository_in_use() {
    let repo = &repositories()[30];
    for step in 0..20 {
        let host = Host::with_slots(1);
        host.server().add_run(repo, 2, "other");
        let created = secs(300.0 + 3.1 * f64::from(step));
        let wait = wait_of_a_new_run_in(repo, created, &host);
        assert!(wait <= secs(12.0), "{wait:?} for a run after {created:?}");
    }
}

#[test]
fn should_start_a_vm_for_a_quiet_repository_beside_many_long_queues() {
    let repos = repositories();
    let host = Host::with_slots(1);
    for (repo, queue) in repos.iter().zip(0..20) {
        for run in 0..5 {
            host.server().add_run(repo, 100 + 10 * queue + run, "other");
        }
    }
    let wait = wait_of_a_new_run_in(&repos[45], secs(300.0), &host);
    assert!(wait <= secs(120.0), "{wait:?}");
}

#[test]
fn should_start_only_one_vm_for_a_job_when_the_next_read_of_its_repository_comes_late() {
    let repos = repositories();
    let repo = &repos[45];
    for step in 0..10 {
        let host = Host::with_slots(2);
        for run_id in 100..160 {
            let other = &repos[run_id % 20];
            host.server().add_run(other, run_id as u64, "other");
        }
        let created = host.started + secs(300.0 + 3.1 * f64::from(step));
        let (mut is_created, mut taken) = (false, false);
        host.supervise(|server, _| {
            let now = host.clock.now();
            if !is_created && now >= created {
                is_created = true;
                server.add_run(repo, 1, "aegis-vm");
            }
            let Some(&first_start) = server.vm_starts.first() else {
                return true;
            };
            if !taken && now >= first_start + secs(15.0) {
                taken = true;
                server.start_job(repo, 1);
            }
            now < first_start + secs(180.0)
        });
        assert_eq!(host.server().vm_starts.len(), 1, "job after {created:?}");
    }
}

#[test]
fn should_delete_an_old_runner_of_the_last_repository_soon_after_the_start() {
    let host = Host::with_slots(1);
    let old_runner = GitHubRunner {
        id: 7,
        name: "aegis-vm-box-s0-1-1".to_owned(),
        status: "offline".to_owned(),
        busy: false,
    };
    let last = repositories().pop().unwrap();
    host.server().runners.insert(last, vec![old_runner]);
    host.supervise(|server, _| server.runner_deletions.is_empty());
    let deleted = *host.server().runner_deletions.first().expect("no deletion");
    let wait = deleted - host.started;
    assert!(wait <= secs(60.0), "{wait:?}");
}

#[test]
fn should_send_less_than_half_of_the_requests_that_github_allows() {
    const ALLOWED_IN_HALF_AN_HOUR: usize = 2500;
    let host = Host::with_slots(1);
    for (repo, run_id) in repositories().iter().zip(1..=4) {
        host.server().add_run(repo, run_id, "other");
    }
    let mut next_change = host.started;
    host.supervise(|server, _| {
        if host.clock.now() >= next_change {
            next_change += secs(5.0);
            (1..=4).for_each(|run_id| server.change_jobs(run_id));
        }
        true
    });
    let counted = host.server().counted_replies;
    assert!(counted < ALLOWED_IN_HALF_AN_HOUR / 2, "{counted}");
}

#[test]
fn should_not_multiply_counted_job_reads_on_active_repositories_with_fast_step_updates() {
    let host = Host::with_repos_and_slots(4, 1);
    let repos = host.repos();
    for (repo, run_id) in repos.iter().zip(1..=4) {
        host.server().add_run(repo, run_id, "other");
    }
    let mut next_change = host.started;
    host.supervise(|server, _| {
        if host.clock.now() >= next_change {
            next_change += secs(5.0);
            (1..=4).for_each(|run_id| server.change_jobs(run_id));
        }
        true
    });
    let counted = host.server().counted_replies;
    assert!(counted <= 800, "{counted}");
}

#[test]
fn should_start_a_vm_soon_after_startup_for_a_job_on_the_last_repository() {
    use std::collections::BTreeMap;

    use crate::mock_supervisor::{MockApi, MockApiState, test_config};
    use github_runner::{
        config::VmSizing,
        github::model::{WorkflowJob, WorkflowRun},
        slot::state::SlotState,
        supervisor::{Supervisor, SupervisorDeps, SupervisorSettings},
    };

    let clock = FakeClock::with_wall(1_765_500_000);
    let started = clock.now();
    let (sigterm, drain) = (AtomicBool::new(false), DrainSignals::default());
    let names: Vec<String> = (0..50).map(|idx| format!("repo-{idx}")).collect();
    let mut cfg = test_config(&names.iter().map(String::as_str).collect::<Vec<_>>());
    cfg.max_concurrent_vms = 1;
    cfg.poll_interval_secs = 15;
    let last = cfg.repos[49].clone();
    let mut api = MockApi::new(MockApiState {
        runs_by_repo: BTreeMap::from([(
            last.clone(),
            vec![WorkflowRun {
                id: 1,
                status: Some("queued".to_owned()),
            }],
        )]),
        jobs: vec![WorkflowJob {
            id: 1001,
            status: "queued".to_owned(),
            labels: vec!["self-hosted".to_owned(), "aegis-vm".to_owned()],
            created_at: Some("2025-12-12T00:00:00Z".to_owned()),
            run_id: Some(1),
            ..Default::default()
        }],
        ..MockApiState::default()
    });
    let api_state = std::sync::Arc::clone(&api.state);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let storage = MockStorage::default();
    let mut sup = Supervisor::new(
        cfg,
        VmSizing::default(),
        SupervisorSettings::default(),
        SupervisorDeps {
            clock: &clock,
            api: &mut api,
            resources: &resources,
            units: &mut units,
            storage: &storage,
            idle: Box::new(SharedIdle::idle()),
        },
    );
    while clock.now() < started + secs(60.0) && api_state.lock().unwrap().jit_calls == 0 {
        sup.step(&sigterm, &drain);
        clock.sleep(sup.pause());
    }
    assert_eq!(api_state.lock().unwrap().jit_calls, 1);
    assert!(matches!(
        &sup.slots()[0],
        SlotState::Starting { repo, .. } if repo == &last
    ));
    let wait = clock.now() - started;
    assert!(wait <= secs(16.0), "{wait:?}");
}

#[test]
fn should_pause_unless_a_repository_waits_for_its_read_outside_a_drain() {
    let clock = FakeClock::with_wall(1_765_500_000);
    let (sigterm, drain) = (AtomicBool::new(false), DrainSignals::default());
    let mut api = api_with_jobs(Vec::new());
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let storage = MockStorage::default();
    let idle = SharedIdle::idle();
    let mut sup = supervisor(
        &clock, &mut api, &resources, &mut units, &storage, &idle, None,
    );
    assert_eq!(sup.pause(), Duration::ZERO);
    sup.step(&sigterm, &drain);
    assert_eq!(sup.pause(), secs(1.0));
    clock.advance(secs(15.0));
    assert_eq!(sup.pause(), Duration::ZERO);
    drain.drain_only.store(true, Ordering::Release);
    sup.step(&sigterm, &drain);
    assert_eq!(sup.pause(), secs(1.0));
}

#[test]
fn should_pause_after_slow_job_reads_and_after_poll_error_while_fallback_is_due() {
    use crate::mock_supervisor::{MockApi, MockApiState, test_config};
    use github_runner::{
        config::VmSizing,
        github::model::{WorkflowJob, WorkflowRun},
        supervisor::{Supervisor, SupervisorDeps, SupervisorSettings},
    };

    let clock = FakeClock::with_wall(1_765_500_000);
    let (sigterm, drain) = (AtomicBool::new(false), DrainSignals::default());
    let mut cfg = test_config(&["repo-1"]);
    cfg.poll_interval_secs = 5;
    cfg.max_concurrent_vms = 3;
    let runs: Vec<WorkflowRun> = (1..=6)
        .map(|id| WorkflowRun {
            id,
            status: Some("in_progress".to_owned()),
        })
        .collect();
    let jobs = vec![WorkflowJob {
        id: 1,
        status: "in_progress".to_owned(),
        labels: vec!["self-hosted".to_owned(), "other".to_owned()],
        ..Default::default()
    }];
    let mut api = MockApi::new(MockApiState {
        clock: Some(clock.clone()),
        runs,
        jobs,
        jobs_delay: Some(Duration::from_millis(300)),
        ..MockApiState::default()
    });
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let storage = MockStorage::default();
    let mut sup = Supervisor::new(
        cfg,
        VmSizing::default(),
        SupervisorSettings::default(),
        SupervisorDeps {
            clock: &clock,
            api: &mut api,
            resources: &resources,
            units: &mut units,
            storage: &storage,
            idle: Box::new(SharedIdle::idle()),
        },
    );
    sup.step(&sigterm, &drain);
    assert_eq!(sup.pause(), secs(1.0));

    let err_clock = FakeClock::with_wall(1_765_500_000);
    let mut err_api = MockApi::new(MockApiState {
        poll_error: Some("HTTP 502".to_owned()),
        ..MockApiState::default()
    });
    let mut err_units = RecordingUnits::new(MockUnitsState::default());
    let mut err_sup = Supervisor::new(
        test_config(&["repo-1"]),
        VmSizing::default(),
        SupervisorSettings::default(),
        SupervisorDeps {
            clock: &err_clock,
            api: &mut err_api,
            resources: &resources,
            units: &mut err_units,
            storage: &storage,
            idle: Box::new(SharedIdle::idle()),
        },
    );
    err_sup.step(&sigterm, &drain);
    assert_eq!(err_sup.pause(), secs(1.0));
}

#[test]
fn should_pause_after_slow_job_reads_exceeding_fallback_interval() {
    use crate::mock_supervisor::{MockApi, MockApiState, test_config};
    use github_runner::{
        config::VmSizing,
        github::model::{WorkflowJob, WorkflowRun},
        supervisor::{Supervisor, SupervisorDeps, SupervisorSettings},
    };

    let clock = FakeClock::with_wall(1_765_500_000);
    let (sigterm, drain) = (AtomicBool::new(false), DrainSignals::default());
    let mut cfg = test_config(&["repo-1"]);
    cfg.poll_interval_secs = 60;
    cfg.queued_fallback_secs = 15;
    cfg.max_concurrent_vms = 1;
    let runs: Vec<WorkflowRun> = (1..=2)
        .map(|id| WorkflowRun {
            id,
            status: Some("in_progress".to_owned()),
        })
        .collect();
    let jobs = vec![WorkflowJob {
        id: 1,
        status: "in_progress".to_owned(),
        labels: vec!["self-hosted".to_owned(), "other".to_owned()],
        ..Default::default()
    }];
    let mut api = MockApi::new(MockApiState {
        clock: Some(clock.clone()),
        runs,
        jobs,
        jobs_delay: Some(Duration::from_secs(8)),
        ..MockApiState::default()
    });
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let storage = MockStorage::default();
    let mut sup = Supervisor::new(
        cfg,
        VmSizing::default(),
        SupervisorSettings::default(),
        SupervisorDeps {
            clock: &clock,
            api: &mut api,
            resources: &resources,
            units: &mut units,
            storage: &storage,
            idle: Box::new(SharedIdle::idle()),
        },
    );
    sup.step(&sigterm, &drain);
    assert_eq!(sup.pause(), secs(1.0));
}
