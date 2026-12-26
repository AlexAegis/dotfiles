use std::{sync::atomic::AtomicBool, time::Duration};

use anyhow::{Result, bail};
use github_runner::{
    clock::Clock,
    config::RepoKey,
    github::{
        http::RateLimitedError,
        model::{GitHubRunner, JitConfigResponse, WorkflowJob},
        poller::RepoPoller,
        rate_limit::RepoRateLimits,
        rest::{DeleteRunnerResult, GitHubApi, PollResult},
        runner_lookup::find_busy_slot_indices,
        visibility::RepoVisibility,
    },
    reaper::ReaperQueue,
    slot::state::{RunnerRef, SlotState},
};

use crate::mock_supervisor::{FakeClock, MockApi, MockApiState};

fn repo_key(name: &str) -> RepoKey {
    RepoKey {
        owner: "example-org".to_owned(),
        name: name.to_owned(),
    }
}

fn runner_ref(repo: &RepoKey, id: u64) -> RunnerRef {
    RunnerRef {
        repo: repo.clone(),
        runner_id: id,
        runner_name: format!("aegis-vm-box-s0-1-{id}"),
    }
}

#[test]
fn repo_rate_limits_monotonic_expiry_and_prune() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let t0 = clock.now();
    let repo1 = repo_key("repo-1");
    let repo2 = repo_key("repo-2");
    let mut limits = RepoRateLimits::default();

    assert!(!limits.is_limited(&repo1, t0));
    assert_eq!(limits.deadline(&repo1, t0), None);

    let d1 = limits.record(&repo1, t0, Duration::from_secs(60));
    assert_eq!(d1, t0 + Duration::from_secs(60));
    let d1_short = limits.record(&repo1, t0 + Duration::from_secs(5), Duration::from_secs(10));
    assert_eq!(d1_short, t0 + Duration::from_secs(60));
    limits.record(&repo2, t0, Duration::from_secs(20));

    assert!(limits.is_limited(&repo1, t0 + Duration::from_secs(59)));
    assert!(!limits.is_limited(&repo1, t0 + Duration::from_secs(60)));
    assert_eq!(limits.deadline(&repo1, t0 + Duration::from_secs(60)), None);

    limits.prune(t0 + Duration::from_secs(25));
    assert!(!limits.is_limited(&repo2, t0 + Duration::from_secs(25)));
    assert_eq!(
        limits.deadline(&repo1, t0 + Duration::from_secs(25)),
        Some(t0 + Duration::from_secs(60))
    );
}

#[test]
fn reaper_merges_enqueue_deadlines_and_defers_rate_limited_siblings() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let t0 = clock.now();
    let abort = AtomicBool::new(false);
    let repo = repo_key("repo-1");
    let mut reaper = ReaperQueue::default();
    let mut rate_limits = RepoRateLimits::default();

    reaper.enqueue(runner_ref(&repo, 88), t0);
    reaper.enqueue(runner_ref(&repo, 88), t0 + Duration::from_secs(20));
    reaper.enqueue(runner_ref(&repo, 88), t0 + Duration::from_secs(5));

    let mut api = MockApi::new(MockApiState {
        delete_result: Ok(DeleteRunnerResult::RateLimited {
            retry_after: Duration::from_secs(45),
        }),
        ..MockApiState::default()
    });
    clock.advance(Duration::from_secs(19));
    reaper.process_due(&mut api, &mut rate_limits, &clock, &abort);
    assert!(!rate_limits.is_limited(&repo, clock.now()));
    assert_eq!(api.state.lock().unwrap().deleted_ids, Vec::<u64>::new());

    reaper.enqueue(runner_ref(&repo, 89), t0 + Duration::from_secs(20));
    clock.advance(Duration::from_secs(1));
    reaper.process_due(&mut api, &mut rate_limits, &clock, &abort);
    assert_eq!(api.state.lock().unwrap().deleted_ids, vec![88]);
    assert_eq!(
        rate_limits.deadline(&repo, clock.now()),
        Some(t0 + Duration::from_secs(65))
    );

    reaper.enqueue(runner_ref(&repo, 90), t0 + Duration::from_secs(21));
    api.state.lock().unwrap().delete_result = Ok(DeleteRunnerResult::Busy422);
    clock.advance(Duration::from_secs(44));
    reaper.process_due(&mut api, &mut rate_limits, &clock, &abort);
    assert_eq!(api.state.lock().unwrap().deleted_ids, vec![88]);

    clock.advance(Duration::from_secs(1));
    reaper.process_due(&mut api, &mut rate_limits, &clock, &abort);
    assert_eq!(api.state.lock().unwrap().deleted_ids, vec![88, 88, 89, 90]);

    api.state.lock().unwrap().delete_result = Ok(DeleteRunnerResult::Deleted);
    clock.advance(Duration::from_secs(15));
    reaper.process_due(&mut api, &mut rate_limits, &clock, &abort);
    assert_eq!(
        api.state.lock().unwrap().deleted_ids,
        vec![88, 88, 89, 90, 88, 89, 90]
    );
    assert!(reaper.is_empty());
}

struct SlowTwoRepoApi {
    clock: FakeClock,
    slow_repo: RepoKey,
    rl_repo: RepoKey,
    delay: Duration,
    retry_after: Duration,
    delete_slow_busy: bool,
    poll_calls: Vec<RepoKey>,
    deleted_ids: Vec<u64>,
}

impl GitHubApi for SlowTwoRepoApi {
    fn preflight(&mut self, _repo: &RepoKey, _abort: &AtomicBool) -> Result<RepoVisibility> {
        Ok(RepoVisibility::Private)
    }
    fn poll_runs(
        &mut self,
        repo: &RepoKey,
        status_filter: Option<&str>,
        _abort: &AtomicBool,
    ) -> Result<PollResult> {
        if status_filter.is_some() {
            return Ok(PollResult::Runs(Vec::new()));
        }
        self.poll_calls.push(repo.clone());
        if *repo == self.slow_repo {
            self.clock.advance(self.delay);
            return Ok(PollResult::NotModified);
        }
        if *repo == self.rl_repo {
            return Ok(PollResult::RateLimited {
                retry_after: self.retry_after,
            });
        }
        Ok(PollResult::NotModified)
    }
    fn list_run_jobs(
        &mut self,
        _repo: &RepoKey,
        _run_id: u64,
        _abort: &AtomicBool,
    ) -> Result<Vec<WorkflowJob>> {
        Ok(Vec::new())
    }
    fn list_runners(&mut self, repo: &RepoKey, _abort: &AtomicBool) -> Result<Vec<GitHubRunner>> {
        if *repo == self.slow_repo {
            self.clock.advance(self.delay);
            bail!("HTTP 500");
        }
        if *repo == self.rl_repo {
            return Err(RateLimitedError {
                retry_after: self.retry_after,
            }
            .into());
        }
        Ok(Vec::new())
    }
    fn generate_jitconfig(
        &mut self,
        _repo: &RepoKey,
        _runner_name: &str,
        _labels: &[String],
        _abort: &AtomicBool,
    ) -> Result<JitConfigResponse> {
        bail!("unused")
    }
    fn delete_runner(
        &mut self,
        repo: &RepoKey,
        runner_id: u64,
        _abort: &AtomicBool,
    ) -> Result<DeleteRunnerResult> {
        self.deleted_ids.push(runner_id);
        if *repo == self.slow_repo {
            self.clock.advance(self.delay);
            if self.delete_slow_busy {
                return Ok(DeleteRunnerResult::Busy422);
            }
            return Ok(DeleteRunnerResult::Deleted);
        }
        if *repo == self.rl_repo {
            return Ok(DeleteRunnerResult::RateLimited {
                retry_after: self.retry_after,
            });
        }
        Ok(DeleteRunnerResult::Deleted)
    }
}

#[test]
fn find_busy_slot_indices_anchors_rate_limit_to_post_http_clock() {
    let abort = AtomicBool::new(false);
    let repo1 = repo_key("repo-1");
    let repo2 = repo_key("repo-2");
    let clock = FakeClock::with_wall(1_700_000_000);
    let p0 = clock.now();
    let slots = vec![
        SlotState::WaitingForPickup {
            runner: runner_ref(&repo1, 1),
            deadline: p0 + Duration::from_secs(90),
        },
        SlotState::WaitingForPickup {
            runner: runner_ref(&repo2, 2),
            deadline: p0 + Duration::from_secs(90),
        },
    ];
    let mut limits = RepoRateLimits::default();
    let mut api = SlowTwoRepoApi {
        clock: clock.clone(),
        slow_repo: repo1.clone(),
        rl_repo: repo2.clone(),
        delay: Duration::from_secs(10),
        retry_after: Duration::from_secs(10),
        delete_slow_busy: false,
        poll_calls: Vec::new(),
        deleted_ids: Vec::new(),
    };
    let busy = find_busy_slot_indices(&slots, &mut api, &mut limits, &clock, &abort).unwrap();
    assert_eq!(busy, Vec::<usize>::new());
    assert!(!limits.is_limited(&repo1, clock.now()));
    assert_eq!(
        limits.deadline(&repo2, clock.now()),
        Some(p0 + Duration::from_secs(20))
    );
    assert!(limits.is_limited(&repo2, p0 + Duration::from_secs(19)));
    assert!(!limits.is_limited(&repo2, p0 + Duration::from_secs(20)));

    let only_limited = vec![SlotState::WaitingForPickup {
        runner: runner_ref(&repo2, 2),
        deadline: p0 + Duration::from_secs(90),
    }];
    assert!(find_busy_slot_indices(&only_limited, &mut api, &mut limits, &clock, &abort).is_none());
}

#[test]
fn reaper_process_due_anchors_rate_limit_and_backoff_to_post_http_clock() {
    let abort = AtomicBool::new(false);
    let repo1 = repo_key("repo-1");
    let repo2 = repo_key("repo-2");
    let clock = FakeClock::with_wall(1_700_000_000);
    let r0 = clock.now();
    let mut reaper = ReaperQueue::default();
    reaper.enqueue(runner_ref(&repo1, 11), r0);
    reaper.enqueue(runner_ref(&repo2, 12), r0);
    let mut limits = RepoRateLimits::default();
    let mut api = SlowTwoRepoApi {
        clock: clock.clone(),
        slow_repo: repo1,
        rl_repo: repo2.clone(),
        delay: Duration::from_secs(10),
        retry_after: Duration::from_secs(10),
        delete_slow_busy: true,
        poll_calls: Vec::new(),
        deleted_ids: Vec::new(),
    };
    reaper.process_due(&mut api, &mut limits, &clock, &abort);
    assert_eq!(api.deleted_ids, vec![11, 12]);
    assert_eq!(
        limits.deadline(&repo2, clock.now()),
        Some(r0 + Duration::from_secs(20))
    );
    clock.advance(Duration::from_secs(9));
    reaper.process_due(&mut api, &mut limits, &clock, &abort);
    assert_eq!(api.deleted_ids, vec![11, 12]);
    clock.advance(Duration::from_secs(1));
    reaper.process_due(&mut api, &mut limits, &clock, &abort);
    assert_eq!(api.deleted_ids, vec![11, 12, 12]);
    clock.advance(Duration::from_secs(4));
    reaper.process_due(&mut api, &mut limits, &clock, &abort);
    assert_eq!(api.deleted_ids, vec![11, 12, 12]);
    clock.advance(Duration::from_secs(1));
    reaper.process_due(&mut api, &mut limits, &clock, &abort);
    assert_eq!(api.deleted_ids, vec![11, 12, 12, 11, 12]);
}

#[test]
fn poller_poll_due_anchors_rate_limit_and_next_poll_to_post_http_clock() {
    let abort = AtomicBool::new(false);
    let repo1 = repo_key("repo-1");
    let repo2 = repo_key("repo-2");
    let clock = FakeClock::with_wall(1_700_000_000);
    let l0 = clock.now();
    let mut poller = RepoPoller::new(
        vec![repo1.clone(), repo2.clone()],
        15,
        90,
        vec!["self-hosted".to_owned(), "aegis-vm".to_owned()],
        l0,
    );
    clock.advance(Duration::from_secs(7));
    let mut slots = vec![SlotState::Idle];
    let mut limits = RepoRateLimits::default();
    let mut api = SlowTwoRepoApi {
        clock: clock.clone(),
        slow_repo: repo1.clone(),
        rl_repo: repo2.clone(),
        delay: Duration::from_secs(10),
        retry_after: Duration::from_secs(10),
        delete_slow_busy: false,
        poll_calls: Vec::new(),
        deleted_ids: Vec::new(),
    };
    poller.poll_due(&mut api, &mut slots, &mut limits, &clock, &abort);
    assert_eq!(api.poll_calls, vec![repo1.clone()]);
    poller.poll_due(&mut api, &mut slots, &mut limits, &clock, &abort);
    assert_eq!(api.poll_calls, vec![repo1.clone(), repo2.clone()]);
    assert_eq!(
        limits.deadline(&repo2, clock.now()),
        Some(l0 + Duration::from_secs(27))
    );
    clock.advance(Duration::from_secs(9));
    poller.poll_due(&mut api, &mut slots, &mut limits, &clock, &abort);
    assert_eq!(api.poll_calls, vec![repo1.clone(), repo2.clone()]);
    clock.advance(Duration::from_secs(1));
    poller.poll_due(&mut api, &mut slots, &mut limits, &clock, &abort);
    assert_eq!(
        api.poll_calls,
        vec![repo1.clone(), repo2.clone(), repo2.clone()]
    );
    clock.advance(Duration::from_secs(4));
    poller.poll_due(&mut api, &mut slots, &mut limits, &clock, &abort);
    assert_eq!(
        api.poll_calls,
        vec![repo1.clone(), repo2.clone(), repo2.clone()]
    );
    clock.advance(Duration::from_secs(1));
    poller.poll_due(&mut api, &mut slots, &mut limits, &clock, &abort);
    poller.poll_due(&mut api, &mut slots, &mut limits, &clock, &abort);
    assert_eq!(
        api.poll_calls,
        vec![repo1.clone(), repo2.clone(), repo2.clone(), repo1, repo2]
    );
}
