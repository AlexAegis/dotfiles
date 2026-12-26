use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use anyhow::{Result, anyhow, bail};
use github_runner::{
    config::RepoKey,
    github::{
        http::RateLimitedError,
        model::{GitHubRunner, JitConfigResponse, WorkflowJob, WorkflowRun},
        rest::{DeleteRunnerResult, GitHubApi, IncompleteRunsError, PollResult},
        visibility::{RepoVisibility, RepositoryNotPrivateError},
    },
};

use super::FakeClock;

pub struct MockApiState {
    pub clock: Option<FakeClock>,
    pub polled_repos: Vec<RepoKey>,
    pub trigger_sigterm_on_first_poll: Option<Arc<AtomicBool>>,
    pub trigger_sigusr1_on_first_poll: Option<Arc<AtomicBool>>,
    pub clear_idle_on_first_poll: Option<Arc<AtomicBool>>,
    pub raise_flag_on_jit: Option<Arc<AtomicBool>>,
    pub preflight_fail: bool,
    pub public_repos: BTreeSet<RepoKey>,
    pub runs: Vec<WorkflowRun>,
    pub runs_by_repo: BTreeMap<RepoKey, Vec<WorkflowRun>>,
    pub later_pages_of_runs_fail: bool,
    pub jobs: Vec<WorkflowJob>,
    pub jobs_by_run: BTreeMap<u64, Result<Vec<WorkflowJob>, String>>,
    pub runners: Vec<GitHubRunner>,
    pub runners_by_repo: BTreeMap<RepoKey, Vec<GitHubRunner>>,
    pub delete_result: Result<DeleteRunnerResult, String>,
    pub delete_delay: Option<Duration>,
    pub deleted_ids: Vec<u64>,
    pub deleted_by_repo: Vec<(RepoKey, u64)>,
    pub jit_calls: usize,
    pub jit_fail: bool,
    pub jit_delay: Option<Duration>,
    pub jit_rate_limit: Option<Duration>,
    pub poll_error: Option<String>,
    pub poll_delays: BTreeMap<RepoKey, Duration>,
    pub poll_rate_limit: Option<Duration>,
    pub poll_rate_limits: BTreeMap<RepoKey, Duration>,
    pub fallback_rate_limits: BTreeMap<RepoKey, Duration>,
    pub jobs_delay: Option<Duration>,
    pub jobs_rate_limit: Option<Duration>,
    pub list_runners_delays: BTreeMap<RepoKey, Duration>,
    pub list_runners_errors: BTreeMap<RepoKey, String>,
    pub list_runners_rate_limits: BTreeMap<RepoKey, Duration>,
    pub list_runners_log: Option<Arc<Mutex<Vec<RepoKey>>>>,
    pub events: Vec<String>,
}

impl Default for MockApiState {
    fn default() -> Self {
        Self {
            clock: None,
            polled_repos: Vec::new(),
            trigger_sigterm_on_first_poll: None,
            trigger_sigusr1_on_first_poll: None,
            clear_idle_on_first_poll: None,
            raise_flag_on_jit: None,
            preflight_fail: false,
            public_repos: BTreeSet::new(),
            runs: Vec::new(),
            runs_by_repo: BTreeMap::new(),
            later_pages_of_runs_fail: false,
            jobs: Vec::new(),
            jobs_by_run: BTreeMap::new(),
            runners: Vec::new(),
            runners_by_repo: BTreeMap::new(),
            delete_result: Ok(DeleteRunnerResult::Deleted),
            delete_delay: None,
            deleted_ids: Vec::new(),
            deleted_by_repo: Vec::new(),
            jit_calls: 0,
            jit_fail: false,
            jit_delay: None,
            jit_rate_limit: None,
            poll_error: None,
            poll_delays: BTreeMap::new(),
            poll_rate_limit: None,
            poll_rate_limits: BTreeMap::new(),
            fallback_rate_limits: BTreeMap::new(),
            jobs_delay: None,
            jobs_rate_limit: None,
            list_runners_delays: BTreeMap::new(),
            list_runners_errors: BTreeMap::new(),
            list_runners_rate_limits: BTreeMap::new(),
            list_runners_log: None,
            events: Vec::new(),
        }
    }
}

pub struct MockApi {
    pub state: Arc<Mutex<MockApiState>>,
}

impl MockApi {
    pub fn new(state: MockApiState) -> Self {
        Self {
            state: Arc::new(Mutex::new(state)),
        }
    }
}

fn advance_if_set(clock: Option<&FakeClock>, delay: Option<Duration>) {
    if let (Some(clk), Some(delta)) = (clock, delay) {
        clk.advance(delta);
    }
}

impl GitHubApi for MockApi {
    fn preflight(&mut self, repo: &RepoKey, _abort: &AtomicBool) -> Result<RepoVisibility> {
        let guard = self.state.lock().unwrap();
        if guard.preflight_fail {
            bail!("HTTP 403 Forbidden");
        }
        Ok(if guard.public_repos.contains(repo) {
            RepoVisibility::Public
        } else {
            RepoVisibility::Private
        })
    }

    fn poll_runs(
        &mut self,
        repo: &RepoKey,
        status_filter: Option<&str>,
        _abort: &AtomicBool,
    ) -> Result<PollResult> {
        let mut guard = self.state.lock().unwrap();
        if status_filter.is_some() {
            if let Some(&retry_after) = guard.fallback_rate_limits.get(repo) {
                return Ok(PollResult::RateLimited { retry_after });
            }
            if let Some(msg) = &guard.poll_error {
                bail!("{msg}");
            }
            let runs = guard
                .runs_by_repo
                .get(repo)
                .cloned()
                .unwrap_or_else(|| guard.runs.clone());
            if guard.later_pages_of_runs_fail {
                let cause = anyhow!("HTTP 503");
                return Err(IncompleteRunsError { runs, cause }.into());
            }
            return Ok(PollResult::Runs(runs));
        }
        guard.polled_repos.push(repo.clone());
        advance_if_set(guard.clock.as_ref(), guard.poll_delays.get(repo).copied());
        if let Some(flag) = &guard.trigger_sigterm_on_first_poll {
            flag.store(true, Ordering::Release);
        }
        if let Some(flag) = guard.trigger_sigusr1_on_first_poll.take() {
            flag.store(true, Ordering::Release);
        }
        if let Some(flag) = guard.clear_idle_on_first_poll.take() {
            flag.store(false, Ordering::Release);
        }
        if let Some(msg) = &guard.poll_error {
            bail!("{msg}");
        }
        if let Some(&retry_after) = guard.poll_rate_limits.get(repo) {
            return Ok(PollResult::RateLimited { retry_after });
        }
        if let Some(retry_after) = guard.poll_rate_limit {
            return Ok(PollResult::RateLimited { retry_after });
        }
        Ok(PollResult::Runs(
            guard
                .runs_by_repo
                .get(repo)
                .cloned()
                .unwrap_or_else(|| guard.runs.clone()),
        ))
    }

    fn list_run_jobs(
        &mut self,
        _repo: &RepoKey,
        run_id: u64,
        _abort: &AtomicBool,
    ) -> Result<Vec<WorkflowJob>> {
        let guard = self.state.lock().unwrap();
        advance_if_set(guard.clock.as_ref(), guard.jobs_delay);
        if let Some(retry_after) = guard.jobs_rate_limit {
            return Err(RateLimitedError { retry_after }.into());
        }
        if let Some(entry) = guard.jobs_by_run.get(&run_id) {
            return match entry {
                Ok(jobs) => Ok(jobs.clone()),
                Err(msg) => bail!("{msg}"),
            };
        }
        Ok(guard.jobs.clone())
    }

    fn list_runners(&mut self, repo: &RepoKey, _abort: &AtomicBool) -> Result<Vec<GitHubRunner>> {
        let guard = self.state.lock().unwrap();
        if let Some(log) = &guard.list_runners_log {
            log.lock().unwrap().push(repo.clone());
        }
        advance_if_set(
            guard.clock.as_ref(),
            guard.list_runners_delays.get(repo).copied(),
        );
        if let Some(msg) = guard.list_runners_errors.get(repo) {
            bail!("{msg}");
        }
        if let Some(&retry_after) = guard.list_runners_rate_limits.get(repo) {
            return Err(RateLimitedError { retry_after }.into());
        }
        Ok(guard
            .runners_by_repo
            .get(repo)
            .cloned()
            .unwrap_or_else(|| guard.runners.clone()))
    }

    fn generate_jitconfig(
        &mut self,
        repo: &RepoKey,
        runner_name: &str,
        _labels: &[String],
        _abort: &AtomicBool,
    ) -> Result<JitConfigResponse> {
        let mut guard = self.state.lock().unwrap();
        if guard.public_repos.contains(repo) {
            guard.events.push(format!("jit_public:{repo}"));
            return Err(RepositoryNotPrivateError { repo: repo.clone() }.into());
        }
        guard.jit_calls += 1;
        advance_if_set(guard.clock.as_ref(), guard.jit_delay);
        if let Some(retry_after) = guard.jit_rate_limit {
            guard.events.push("jit_rl".to_owned());
            return Err(RateLimitedError { retry_after }.into());
        }
        if guard.jit_fail {
            guard.events.push("jit_err".to_owned());
            bail!("HTTP 500");
        }
        guard.events.push(format!("jit:{runner_name}"));
        if let Some(flag) = &guard.raise_flag_on_jit {
            flag.store(true, Ordering::Release);
        }
        let id = 500 + guard.jit_calls as u64;
        Ok(JitConfigResponse {
            runner: GitHubRunner {
                id,
                name: runner_name.to_owned(),
                status: "offline".to_owned(),
                busy: false,
            },
            encoded_jit_config: "jit-payload".to_owned(),
        })
    }

    fn delete_runner(
        &mut self,
        repo: &RepoKey,
        runner_id: u64,
        _abort: &AtomicBool,
    ) -> Result<DeleteRunnerResult> {
        let mut guard = self.state.lock().unwrap();
        advance_if_set(guard.clock.as_ref(), guard.delete_delay);
        guard.deleted_ids.push(runner_id);
        guard.deleted_by_repo.push((repo.clone(), runner_id));
        guard.events.push(format!("delete:{runner_id}"));
        match &guard.delete_result {
            Ok(outcome) => Ok(*outcome),
            Err(msg) => bail!("{msg}"),
        }
    }
}
