use std::{
    ops::RangeInclusive,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use github_runner::{
    clock::Clock,
    github::{
        model::{GitHubRunner, WorkflowJob, WorkflowRun},
        poller::RepoPoller,
        rate_limit::RepoRateLimits,
    },
    slot::state::SlotState,
    supervisor::DrainSignals,
};
use jiff::Timestamp;
use tempfile::tempdir;

use crate::{
    idle_admission::{status, supervisor},
    lifecycle::default_resources,
    mock_supervisor::{
        FakeClock, MockApi, MockApiState, MockStorage, MockUnitsState, RecordingUnits, SharedIdle,
        test_config,
    },
};

const NOW: u64 = 1_765_500_000;
const HOUR: u64 = 3600;
const RUN_OF_OVERDUE_JOB: u64 = 100;

fn queued_job(run_id: u64) -> WorkflowJob {
    let age_hours = if run_id == RUN_OF_OVERDUE_JOB { 21 } else { 1 };
    let created = Timestamp::from_second(i64::try_from(NOW - age_hours * HOUR).unwrap()).unwrap();
    WorkflowJob {
        id: 1000 + run_id,
        status: "queued".to_owned(),
        labels: vec!["self-hosted".to_owned(), "aegis-vm".to_owned()],
        created_at: Some(created.to_string()),
        run_id: Some(run_id),
        ..Default::default()
    }
}

fn queue_runs(state: &mut MockApiState, runs: RangeInclusive<u64>) {
    for run_id in runs.clone() {
        let jobs = Ok(vec![queued_job(run_id)]);
        state.jobs_by_run.entry(run_id).or_insert(jobs);
    }
    state.runs = runs
        .rev()
        .map(|id| WorkflowRun {
            id,
            status: Some("queued".to_owned()),
        })
        .collect();
}

fn api_with_queue(runs: RangeInclusive<u64>) -> MockApi {
    let mut state = MockApiState::default();
    queue_runs(&mut state, runs);
    MockApi::new(state)
}

fn fail_reads_of_run(state: &mut MockApiState, run_id: u64) {
    state.jobs_by_run.insert(run_id, Err("HTTP 502".to_owned()));
}

fn take_overdue_job_with_the_started_vm(state: &mut MockApiState) {
    let runner_name = state.events[0].strip_prefix("jit:").unwrap().to_owned();
    let taken = WorkflowJob {
        status: "in_progress".to_owned(),
        runner_name: Some(runner_name.clone()),
        ..queued_job(RUN_OF_OVERDUE_JOB)
    };
    state
        .jobs_by_run
        .insert(RUN_OF_OVERDUE_JOB, Ok(vec![taken]));
    state.runners.push(GitHubRunner {
        id: 501,
        name: runner_name,
        status: "online".to_owned(),
        busy: true,
    });
}

struct Host {
    clock: FakeClock,
    idle: SharedIdle,
    status_path: Option<PathBuf>,
}

struct Outcome {
    slots: Vec<SlotState>,
    sleep_blocked_after_poll: Vec<bool>,
}

impl Host {
    fn new(idle: bool) -> Self {
        Self {
            clock: FakeClock::with_wall(NOW),
            idle: SharedIdle::new(idle),
            status_path: None,
        }
    }

    fn run_polls(
        &self,
        api: &mut MockApi,
        polls: usize,
        mut before_poll: impl FnMut(usize, &mut MockApiState, &SharedIdle),
    ) -> Outcome {
        let state = Arc::clone(&api.state);
        let resources = default_resources();
        let mut units = RecordingUnits::new(MockUnitsState::default());
        let units_state = Arc::clone(&units.state);
        let mut sleep_blocked_after_poll = Vec::new();
        let storage = MockStorage::default();
        let mut sup = supervisor(
            &self.clock,
            api,
            &resources,
            &mut units,
            &storage,
            &self.idle,
            self.status_path.clone(),
        );
        for poll in 0..polls {
            before_poll(poll, &mut state.lock().unwrap(), &self.idle);
            sup.step(&AtomicBool::new(false), &DrainSignals::default());
            sleep_blocked_after_poll.push(units_state.lock().unwrap().inhibited);
            self.clock.advance(Duration::from_secs(15));
        }
        Outcome {
            slots: sup.slots().to_vec(),
            sleep_blocked_after_poll,
        }
    }
}

#[test]
fn should_start_one_vm_for_the_only_overdue_job_while_busy() {
    for (queue, failing_run) in [
        (1..=200, None),
        (1..=200, Some(3)),
        (1..=200, Some(RUN_OF_OVERDUE_JOB)),
        (100..=110, Some(103)),
        (100..=110, Some(RUN_OF_OVERDUE_JOB)),
    ] {
        let mut api = api_with_queue(queue.clone());
        let state = Arc::clone(&api.state);
        let mut taken = false;
        let outcome = Host::new(false).run_polls(&mut api, 30, |_, state, _| {
            if state.jit_calls == 1 && !taken {
                taken = true;
                take_overdue_job_with_the_started_vm(state);
                if let Some(run_id) = failing_run {
                    fail_reads_of_run(state, run_id);
                }
            }
        });
        let case = format!("runs {queue:?}, failing {failing_run:?}");
        assert_eq!(state.lock().unwrap().jit_calls, 1, "{case}");
        let SlotState::Running { job, .. } = &outcome.slots[0] else {
            panic!("no running VM: {case}");
        };
        let run_of_job_fails = failing_run == Some(RUN_OF_OVERDUE_JOB);
        assert_eq!(job.is_none(), run_of_job_fails, "{case}");
    }
}

#[test]
fn should_start_no_vm_after_every_run_of_a_long_queue_was_cancelled() {
    let mut api = api_with_queue(1..=61);
    let state = Arc::clone(&api.state);
    Host::new(false).run_polls(&mut api, 8, |poll, state, idle| {
        if poll == 4 {
            for jobs in state.jobs_by_run.values_mut() {
                jobs.as_mut().unwrap()[0].status = "completed".to_owned();
            }
        }
        if poll == 5 {
            idle.idle.store(true, Ordering::Release);
        }
    });
    assert_eq!(state.lock().unwrap().jit_calls, 0);
}

fn queue_of_other_runners_except(runs_of_this_runner: &[u64]) -> MockApi {
    let api = api_with_queue(1..=60);
    for (run_id, jobs) in &mut api.state.lock().unwrap().jobs_by_run {
        if !runs_of_this_runner.contains(run_id) {
            jobs.as_mut().unwrap()[0].labels[1] = "other".to_owned();
        }
    }
    api
}

#[test]
fn should_fill_both_slots_when_the_two_jobs_are_first_read_in_different_polls() {
    let mut api = queue_of_other_runners_except(&[10, 50]);
    let state = Arc::clone(&api.state);
    Host::new(true).run_polls(&mut api, 2, |_, _, _| {});
    assert_eq!(state.lock().unwrap().jit_calls, 2);
}

#[test]
fn should_block_sleep_while_a_known_job_gets_overdue() {
    for run_id in [10, 30, 50] {
        let mut api = queue_of_other_runners_except(&[run_id]);
        let state = Arc::clone(&api.state);
        let almost_overdue = i64::try_from(NOW - 20 * HOUR + 100).unwrap();
        let created = Timestamp::from_second(almost_overdue).unwrap().to_string();
        for jobs in state.lock().unwrap().jobs_by_run.values_mut() {
            jobs.as_mut().unwrap()[0].created_at = Some(created.clone());
        }
        let outcome = Host::new(false).run_polls(&mut api, 12, |_, _, _| {});
        assert_eq!(state.lock().unwrap().jit_calls, 1);
        assert_eq!(
            outcome.sleep_blocked_after_poll[2..],
            [true; 10],
            "{run_id}"
        );
    }
}

#[test]
fn should_show_every_waiting_job_of_a_long_queue() {
    let status_dir = tempdir().unwrap();
    let status_path = status_dir.path().join("status.json");
    let host = Host {
        status_path: Some(status_path.clone()),
        ..Host::new(false)
    };
    host.run_polls(&mut api_with_queue(1..=61), 3, |_, _, _| {});
    assert_eq!(status(&status_path).idle.waiting_jobs, 61);
}

fn known_jobs_after_polls(
    api: &mut MockApi,
    waits_secs: &[u64],
    mut before_poll: impl FnMut(usize, &mut MockApiState),
) -> usize {
    let clock = FakeClock::with_wall(NOW);
    let config = test_config(&["repo-1"]);
    let repo = config.repos[0].clone();
    let mut poller = RepoPoller::new(config.repos, 15, 90, config.runner_labels, clock.now());
    for (poll, secs) in waits_secs.iter().enumerate() {
        clock.advance(Duration::from_secs(*secs));
        before_poll(poll, &mut api.state.lock().unwrap());
        poller.poll_due(
            api,
            &mut [],
            &mut RepoRateLimits::default(),
            &clock,
            &AtomicBool::new(false),
        );
    }
    poller.known_demand()[&repo].len()
}

#[test]
fn should_count_new_runs_while_a_known_run_fails() {
    let mut api = api_with_queue(1..=61);
    let known = known_jobs_after_polls(&mut api, &[15; 12], |poll, state| {
        if poll == 4 {
            fail_reads_of_run(state, 3);
        }
        if poll == 8 {
            queue_runs(state, 1..=80);
        }
    });
    assert_eq!(known, 80);
}

#[test]
fn should_count_new_runs_in_the_poll_after_a_failed_one() {
    let mut api = api_with_queue(1..=61);
    let known = known_jobs_after_polls(&mut api, &[15; 5], |poll, state| {
        if poll == 3 {
            (1..=61).for_each(|run_id| fail_reads_of_run(state, run_id));
        }
        if poll == 4 {
            state.jobs_by_run.clear();
            queue_runs(state, 1..=80);
        }
    });
    assert_eq!(known, 80);
}

#[test]
fn should_count_the_other_runs_while_one_run_fails_from_the_start() {
    for failing_run in [1, 35] {
        let mut api = api_with_queue(1..=35);
        fail_reads_of_run(&mut api.state.lock().unwrap(), failing_run);
        let known = known_jobs_after_polls(&mut api, &[15; 4], |_, _| {});
        assert_eq!(known, 34, "run {failing_run}");
    }
}

#[test]
fn should_forget_ended_runs_while_and_after_a_later_page_of_the_runs_fails() {
    for last_failed_list in [2, 3] {
        let mut api = MockApi::new(MockApiState::default());
        let known = known_jobs_after_polls(&mut api, &[90, 90, 90, 90, 15], |poll, state| {
            let ended = 40 * u64::try_from(poll.min(3)).unwrap();
            queue_runs(state, ended + 1..=ended + 40);
            state.later_pages_of_runs_fail = poll <= last_failed_list;
        });
        assert_eq!(known, 40, "last failed list: {last_failed_list}");
    }
}
