use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex, MutexGuard, atomic::AtomicBool},
    time::{Duration, Instant},
};

use anyhow::Result;
use github_runner::{
    clock::Clock,
    config::{Config, RepoKey, VmSizing},
    github::{
        model::{GitHubRunner, JitConfigResponse, WorkflowJob, WorkflowRun},
        rest::{DeleteRunnerResult, GitHubApi, PollResult},
        visibility::RepoVisibility,
    },
    supervisor::{DrainSignals, Supervisor, SupervisorDeps, SupervisorSettings},
};

use crate::{
    lifecycle::default_resources,
    mock_supervisor::{
        FakeClock, MockStorage, MockUnitsState, RecordingUnits, SharedIdle, test_config,
    },
};

const REPLY_TIME: Duration = Duration::from_millis(300);
const REPOSITORIES: usize = 50;

fn config(repo_count: usize, slots: usize) -> Config {
    let names: Vec<String> = (0..repo_count).map(|idx| format!("repo-{idx}")).collect();
    let mut config = test_config(&names.iter().map(String::as_str).collect::<Vec<_>>());
    config.max_concurrent_vms = slots;
    config
}

pub fn repositories() -> Vec<RepoKey> {
    config(REPOSITORIES, 1).repos
}

#[derive(Default)]
pub struct Server {
    runs: BTreeMap<RepoKey, Vec<WorkflowRun>>,
    jobs: BTreeMap<u64, WorkflowJob>,
    changed_lists: BTreeSet<RepoKey>,
    changed_jobs: BTreeSet<u64>,
    pub runners: BTreeMap<RepoKey, Vec<GitHubRunner>>,
    pub vm_starts: Vec<Instant>,
    pub runner_deletions: Vec<Instant>,
    /// The replies that count against the rate limit: all but those with the status 304.
    pub counted_replies: usize,
}

impl Server {
    pub fn add_run(&mut self, repo: &RepoKey, run_id: u64, runner_label: &str) {
        self.runs
            .entry(repo.clone())
            .or_default()
            .push(WorkflowRun {
                id: run_id,
                status: Some("queued".to_owned()),
            });
        let job = WorkflowJob {
            id: 1000 + run_id,
            status: "queued".to_owned(),
            labels: vec!["self-hosted".to_owned(), runner_label.to_owned()],
            created_at: Some("2025-12-12T00:00:00Z".to_owned()),
            run_id: Some(run_id),
            ..Default::default()
        };
        self.jobs.insert(run_id, job);
        self.changed_lists.insert(repo.clone());
        self.changed_jobs.insert(run_id);
    }

    pub fn change_jobs(&mut self, run_id: u64) {
        self.changed_jobs.insert(run_id);
    }

    /// The newest runner of the repository takes the job of the run.
    pub fn start_job(&mut self, repo: &RepoKey, run_id: u64) {
        let runner = self.runners.get_mut(repo).unwrap().last_mut().unwrap();
        runner.busy = true;
        let name = runner.name.clone();
        self.set_status(repo, run_id, "in_progress", Some(name));
    }

    pub fn end_job(&mut self, repo: &RepoKey, run_id: u64) {
        self.runners.remove(repo);
        self.set_status(repo, run_id, "completed", None);
    }

    fn set_status(&mut self, repo: &RepoKey, run_id: u64, status: &str, runner: Option<String>) {
        let runs = self.runs.get_mut(repo).unwrap();
        let run = runs.iter_mut().find(|run| run.id == run_id).unwrap();
        run.status = Some(status.to_owned());
        let job = self.jobs.get_mut(&run_id).unwrap();
        status.clone_into(&mut job.status);
        job.runner_name = runner;
        self.changed_lists.insert(repo.clone());
        self.changed_jobs.insert(run_id);
    }
}

/// GitHub with a time of `REPLY_TIME` for each reply.
struct SlowGitHub {
    clock: FakeClock,
    server: Arc<Mutex<Server>>,
}

impl SlowGitHub {
    fn reply(&self) -> MutexGuard<'_, Server> {
        self.clock.advance(REPLY_TIME);
        let mut server = self.server.lock().unwrap();
        server.counted_replies += 1;
        server
    }
}

impl GitHubApi for SlowGitHub {
    fn preflight(&mut self, _repo: &RepoKey, _abort: &AtomicBool) -> Result<RepoVisibility> {
        Ok(RepoVisibility::Private)
    }

    fn poll_runs(
        &mut self,
        repo: &RepoKey,
        status_filter: Option<&str>,
        _abort: &AtomicBool,
    ) -> Result<PollResult> {
        let mut server = self.reply();
        let mut runs = server.runs.get(repo).cloned().unwrap_or_default();
        if status_filter.is_some() {
            runs.retain(|run| run.status.as_deref() == status_filter);
        } else if !server.changed_lists.remove(repo) {
            server.counted_replies -= 1;
            return Ok(PollResult::NotModified);
        }
        Ok(PollResult::Runs(runs))
    }

    fn list_run_jobs(
        &mut self,
        _repo: &RepoKey,
        run_id: u64,
        _abort: &AtomicBool,
    ) -> Result<Vec<WorkflowJob>> {
        let mut server = self.reply();
        if !server.changed_jobs.remove(&run_id) {
            server.counted_replies -= 1;
        }
        Ok(vec![server.jobs[&run_id].clone()])
    }

    fn list_runners(&mut self, repo: &RepoKey, _abort: &AtomicBool) -> Result<Vec<GitHubRunner>> {
        let server = self.reply();
        Ok(server.runners.get(repo).cloned().unwrap_or_default())
    }

    fn generate_jitconfig(
        &mut self,
        repo: &RepoKey,
        runner_name: &str,
        _labels: &[String],
        _abort: &AtomicBool,
    ) -> Result<JitConfigResponse> {
        let now = self.clock.now();
        let mut server = self.reply();
        server.vm_starts.push(now);
        let runner = GitHubRunner {
            id: 500 + server.vm_starts.len() as u64,
            name: runner_name.to_owned(),
            status: "offline".to_owned(),
            busy: false,
        };
        let of_repo = server.runners.entry(repo.clone()).or_default();
        of_repo.push(runner.clone());
        Ok(JitConfigResponse {
            runner,
            encoded_jit_config: "jit-payload".to_owned(),
        })
    }

    fn delete_runner(
        &mut self,
        _repo: &RepoKey,
        _runner_id: u64,
        _abort: &AtomicBool,
    ) -> Result<DeleteRunnerResult> {
        let now = self.clock.now();
        self.reply().runner_deletions.push(now);
        Ok(DeleteRunnerResult::Deleted)
    }
}

pub struct Host {
    pub clock: FakeClock,
    pub started: Instant,
    repo_count: usize,
    slots: usize,
    server: Arc<Mutex<Server>>,
}

impl Host {
    pub fn with_slots(slots: usize) -> Self {
        Self::with_repos_and_slots(REPOSITORIES, slots)
    }

    pub fn with_repos_and_slots(repo_count: usize, slots: usize) -> Self {
        let clock = FakeClock::with_wall(1_765_500_000);
        Self {
            started: clock.now(),
            clock,
            repo_count,
            slots,
            server: Arc::default(),
        }
    }

    pub fn repos(&self) -> Vec<RepoKey> {
        config(self.repo_count, self.slots).repos
    }

    pub fn server(&self) -> MutexGuard<'_, Server> {
        self.server.lock().unwrap()
    }

    /// Runs the supervisor for at most half an hour. `between_steps` changes the world and returns
    /// whether the test goes on.
    pub fn supervise(
        &self,
        mut between_steps: impl FnMut(&mut Server, &mut MockUnitsState) -> bool,
    ) {
        let mut api = SlowGitHub {
            clock: self.clock.clone(),
            server: Arc::clone(&self.server),
        };
        let resources = default_resources();
        let mut units = RecordingUnits::new(MockUnitsState::default());
        let units_state = Arc::clone(&units.state);
        let storage = MockStorage::default();
        let mut sup = Supervisor::new(
            config(self.repo_count, self.slots),
            VmSizing::default(),
            SupervisorSettings::default(),
            SupervisorDeps {
                clock: &self.clock,
                api: &mut api,
                resources: &resources,
                units: &mut units,
                storage: &storage,
                idle: Box::new(SharedIdle::idle()),
            },
        );
        let (sigterm, drain) = (AtomicBool::new(false), DrainSignals::default());
        sup.startup(&sigterm).unwrap();
        let end = self.started + Duration::from_mins(30);
        while self.clock.now() < end
            && between_steps(&mut self.server(), &mut units_state.lock().unwrap())
        {
            sup.step(&sigterm, &drain);
            self.clock.sleep(sup.pause());
        }
    }

    /// The time from `event` to the start of VM `number`.
    pub fn wait_for_vm(&self, number: usize, event: Instant) -> Duration {
        *self.server().vm_starts.get(number).expect("no VM started") - event
    }
}
