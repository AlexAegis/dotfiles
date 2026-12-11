#[path = "common/mock_http.rs"]
mod mock_http;

use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex, atomic::AtomicBool},
    time::{Duration, Instant},
};

use anyhow::{Result, bail};
use github_runner::{
    clock::Clock,
    config::RepoKey,
    github::{
        http::RateLimitedError,
        model::{GitHubRunner, JitConfigResponse, WorkflowJob, WorkflowRun},
        poller::RepoPoller,
        rate_limit::RepoRateLimits,
        rest::{DeleteRunnerResult, GitHubApi, GitHubRestClient, PollResult},
        visibility::RepoVisibility,
    },
    reaper::ReaperQueue,
    slot::state::{RunnerRef, SlotState},
};
use mock_http::{FixedClock, LocalMockServer, MockReply, pat_auth, sample_repo};

struct ManualClock(Mutex<Instant>);

impl ManualClock {
    fn new(start: Instant) -> Self {
        Self(Mutex::new(start))
    }
    fn set(&self, at: Instant) {
        *self.0.lock().unwrap() = at;
    }
}

impl Clock for ManualClock {
    fn now(&self) -> Instant {
        *self.0.lock().unwrap()
    }
    fn wall_unix_secs(&self) -> u64 {
        1_700_000_000
    }
    fn sleep(&self, duration: Duration) {
        *self.0.lock().unwrap() += duration;
    }
}

#[test]
fn off_origin_and_host_confusion_link_headers_are_rejected_and_etag_merges() {
    let base_holder = Arc::new(Mutex::new(String::new()));
    let base_for_handler = Arc::clone(&base_holder);
    let next_bad_link = Arc::new(Mutex::new(String::new()));
    let bad_link_bg = Arc::clone(&next_bad_link);

    let server = LocalMockServer::start(Box::new(move |req| {
        let base = base_for_handler.lock().unwrap().clone();
        match req.target.as_str() {
            "/repos/example-org/example-repo/actions/runs/50/jobs?filter=latest&per_page=100" => {
                let bad = bad_link_bg.lock().unwrap().clone();
                MockReply {
                    status: 200,
                    headers: vec![("Link".to_owned(), format!("<{bad}>; rel=\"next\""))],
                    body: r#"{"jobs":[]}"#.to_owned(),
                }
            }
            "/repos/example-org/example-repo/actions/runners?per_page=100" => {
                let bad = bad_link_bg.lock().unwrap().clone();
                MockReply {
                    status: 200,
                    headers: vec![("Link".to_owned(), format!("<{bad}>; rel=\"next\""))],
                    body: r#"{"runners":[]}"#.to_owned(),
                }
            }
            "/repos/example-org/example-repo/actions/runs/51/jobs?filter=latest&per_page=100" => {
                if req.headers.get("if-none-match").map(String::as_str) == Some("\"p1-etag\"") {
                    MockReply {
                        status: 304,
                        headers: vec![],
                        body: String::new(),
                    }
                } else {
                    MockReply {
                        status: 200,
                        headers: vec![
                            ("ETag".to_owned(), "\"p1-etag\"".to_owned()),
                            (
                                "Link".to_owned(),
                                format!(
                                    "<{base}/repos/example-org/example-repo/actions/runs/51/jobs?filter=latest&per_page=100&page=2>; rel=\"next\""
                                ),
                            ),
                        ],
                        body: r#"{"jobs":[{"id":1,"status":"completed","labels":["self-hosted","aegis-vm"]}]}"#
                            .to_owned(),
                    }
                }
            }
            "/repos/example-org/example-repo/actions/runs/51/jobs?filter=latest&per_page=100&page=2" => {
                MockReply {
                    status: 200,
                    headers: vec![],
                    body: r#"{"jobs":[{"id":2,"status":"queued","labels":["self-hosted","aegis-vm"]}]}"#
                        .to_owned(),
                }
            }
            _ => MockReply {
                status: 404,
                headers: vec![],
                body: String::new(),
            },
        }
    }));
    *base_holder.lock().unwrap() = server.base_url.clone();

    let clock = FixedClock(1_700_000_000);
    let abort = AtomicBool::new(false);
    let mut client =
        GitHubRestClient::new(pat_auth(&server.base_url, "tok"), &clock, &server.base_url);
    let repo = sample_repo();

    let bad_links = [
        "https://untrusted.example/steal?page=2".to_owned(),
        format!("{}.evil.example/steal", server.base_url),
        format!("{}@evil.example/steal", server.base_url),
        format!("{}:8443/steal", server.base_url),
        format!("{}9/steal", server.base_url),
        format!("{}//evil.example/steal", server.base_url),
        format!("{}/a\\b", server.base_url),
    ];
    for bad in bad_links {
        *next_bad_link.lock().unwrap() = bad;
        let job_err = client.list_run_jobs(&repo, 50, &abort).unwrap_err();
        assert!(job_err.to_string().contains("outside configured API base"));
        let runner_err = client.list_runners(&repo, &abort).unwrap_err();
        assert!(
            runner_err
                .to_string()
                .contains("outside configured API base")
        );
    }

    let first = client.list_run_jobs(&repo, 51, &abort).unwrap();
    assert_eq!(first.len(), 2);
    let second = client.list_run_jobs(&repo, 51, &abort).unwrap();
    assert_eq!(second.len(), 2);
    assert_eq!(second[0].id, 1);
    assert_eq!(second[1].id, 2);
    assert!(
        server
            .request_targets()
            .iter()
            .any(|t| t.contains("runs/51/jobs"))
    );
}

#[derive(Default)]
struct ScriptedApi {
    regular_reply: Option<PollResult>,
    queued_reply: Option<PollResult>,
    in_progress_reply: Option<PollResult>,
    jobs_by_run: BTreeMap<u64, Result<Vec<WorkflowJob>, JobFailure>>,
    polled_job_runs: Vec<u64>,
    delete_outcome: Option<DeleteRunnerResult>,
    deleted_ids: Vec<u64>,
}

enum JobFailure {
    Transient,
    RateLimited(Duration),
}

impl GitHubApi for ScriptedApi {
    fn preflight(&mut self, _repo: &RepoKey, _abort: &AtomicBool) -> Result<RepoVisibility> {
        Ok(RepoVisibility::Private)
    }

    fn poll_runs(
        &mut self,
        _repo: &RepoKey,
        status_filter: Option<&str>,
        _abort: &AtomicBool,
    ) -> Result<PollResult> {
        let reply = match status_filter {
            None => self.regular_reply.clone(),
            Some("queued") => self.queued_reply.clone(),
            Some("in_progress") => self.in_progress_reply.clone(),
            _ => None,
        };
        Ok(reply.unwrap_or(PollResult::NotModified))
    }

    fn list_run_jobs(
        &mut self,
        _repo: &RepoKey,
        run_id: u64,
        _abort: &AtomicBool,
    ) -> Result<Vec<WorkflowJob>> {
        self.polled_job_runs.push(run_id);
        match self.jobs_by_run.get(&run_id) {
            Some(Ok(jobs)) => Ok(jobs.clone()),
            Some(Err(JobFailure::Transient)) => bail!("transient HTTP 502"),
            Some(Err(JobFailure::RateLimited(retry_after))) => Err(RateLimitedError {
                retry_after: *retry_after,
            }
            .into()),
            None => Ok(Vec::new()),
        }
    }

    fn list_runners(&mut self, _repo: &RepoKey, _abort: &AtomicBool) -> Result<Vec<GitHubRunner>> {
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
        _repo: &RepoKey,
        runner_id: u64,
        _abort: &AtomicBool,
    ) -> Result<DeleteRunnerResult> {
        self.deleted_ids.push(runner_id);
        Ok(self.delete_outcome.unwrap_or(DeleteRunnerResult::Deleted))
    }
}

#[test]
fn reaper_retries_on_busy_and_honors_rate_limit_retry_after() {
    let t0 = Instant::now();
    let clock = ManualClock::new(t0);
    let abort = AtomicBool::new(false);
    let mut reaper = ReaperQueue::default();
    let mut rate_limits = RepoRateLimits::default();
    reaper.enqueue(runner_ref(&sample_repo(), 88), t0);

    let mut api = ScriptedApi {
        delete_outcome: Some(DeleteRunnerResult::Busy422),
        ..ScriptedApi::default()
    };
    reaper.process_due(&mut api, &mut rate_limits, &clock, &abort);
    assert_eq!(reaper.len(), 1);
    assert_eq!(api.deleted_ids.len(), 1);

    api.delete_outcome = Some(DeleteRunnerResult::RateLimited {
        retry_after: Duration::from_secs(45),
    });
    clock.set(t0 + Duration::from_secs(15));
    reaper.process_due(&mut api, &mut rate_limits, &clock, &abort);
    assert_eq!(api.deleted_ids.len(), 2);

    api.delete_outcome = Some(DeleteRunnerResult::Deleted);
    clock.set(t0 + Duration::from_secs(59));
    reaper.process_due(&mut api, &mut rate_limits, &clock, &abort);
    assert_eq!(api.deleted_ids.len(), 2);
    assert_eq!(reaper.len(), 1);

    clock.set(t0 + Duration::from_secs(60));
    reaper.process_due(&mut api, &mut rate_limits, &clock, &abort);
    assert_eq!(api.deleted_ids.len(), 3);
    assert!(reaper.is_empty());
}

fn runner_ref(repo: &RepoKey, id: u64) -> RunnerRef {
    RunnerRef {
        repo: repo.clone(),
        runner_id: id,
        runner_name: format!("aegis-vm-box-s0-1-{id}"),
    }
}

#[test]
fn poller_tracks_fallback_and_recent_runs_separately_and_backs_off_on_job_rate_limit() {
    let t0 = Instant::now();
    let clock = ManualClock::new(t0);
    let abort = AtomicBool::new(false);
    let repo = sample_repo();
    let labels = vec![
        "self-hosted".to_owned(),
        "linux".to_owned(),
        "x64".to_owned(),
        "aegis-vm".to_owned(),
    ];
    let mut poller = RepoPoller::new(vec![repo.clone()], 15, 90, labels, t0);
    let mut slots = vec![SlotState::Idle];
    let mut rate_limits = RepoRateLimits::default();

    let matching_job = WorkflowJob {
        id: 501,
        status: "queued".to_owned(),
        labels: vec!["self-hosted".to_owned(), "aegis-vm".to_owned()],
        runner_name: None,
        created_at: None,
        ..Default::default()
    };
    let mut api = ScriptedApi {
        regular_reply: Some(PollResult::Runs(vec![WorkflowRun {
            id: 100,
            status: Some("in_progress".to_owned()),
        }])),
        queued_reply: Some(PollResult::Runs(vec![WorkflowRun {
            id: 5,
            status: Some("queued".to_owned()),
        }])),
        in_progress_reply: Some(PollResult::Runs(Vec::new())),
        ..ScriptedApi::default()
    };
    api.jobs_by_run.insert(5, Ok(vec![matching_job]));
    api.jobs_by_run.insert(100, Ok(Vec::new()));

    poller.poll_due(&mut api, &mut slots, &mut rate_limits, &clock, &abort);
    assert_eq!(api.polled_job_runs, vec![5, 100]);
    assert_eq!(poller.queued_counts(&rate_limits, t0).get(&repo), Some(&1));

    api.polled_job_runs.clear();
    api.regular_reply = Some(PollResult::Runs(vec![WorkflowRun {
        id: 101,
        status: Some("in_progress".to_owned()),
    }]));
    api.jobs_by_run.insert(101, Ok(Vec::new()));
    let t15 = t0 + Duration::from_secs(15);
    clock.set(t15);
    poller.poll_due(&mut api, &mut slots, &mut rate_limits, &clock, &abort);
    assert_eq!(api.polled_job_runs, vec![5, 101]);
    assert_eq!(poller.queued_counts(&rate_limits, t15).get(&repo), Some(&1));

    api.polled_job_runs.clear();
    api.regular_reply = Some(PollResult::NotModified);
    api.jobs_by_run.insert(5, Err(JobFailure::Transient));
    let t30 = t0 + Duration::from_secs(30);
    clock.set(t30);
    poller.poll_due(&mut api, &mut slots, &mut rate_limits, &clock, &abort);
    assert_eq!(poller.queued_counts(&rate_limits, t30).get(&repo), Some(&1));

    api.polled_job_runs.clear();
    api.jobs_by_run
        .insert(5, Err(JobFailure::RateLimited(Duration::from_secs(50))));
    let t45 = t0 + Duration::from_secs(45);
    clock.set(t45);
    poller.poll_due(&mut api, &mut slots, &mut rate_limits, &clock, &abort);
    assert_eq!(
        rate_limits.deadline(&repo, t45),
        Some(t0 + Duration::from_secs(95))
    );
    assert_eq!(poller.queued_counts(&rate_limits, t45).get(&repo), Some(&0));

    api.polled_job_runs.clear();
    let t94 = t0 + Duration::from_secs(94);
    clock.set(t94);
    poller.poll_due(&mut api, &mut slots, &mut rate_limits, &clock, &abort);
    assert_eq!(api.polled_job_runs, Vec::<u64>::new());
    assert_eq!(poller.queued_counts(&rate_limits, t94).get(&repo), Some(&0));

    api.regular_reply = Some(PollResult::NotModified);
    api.jobs_by_run.insert(5, Err(JobFailure::Transient));
    let t95 = t0 + Duration::from_secs(95);
    clock.set(t95);
    poller.poll_due(&mut api, &mut slots, &mut rate_limits, &clock, &abort);
    assert_eq!(poller.queued_counts(&rate_limits, t95).get(&repo), Some(&0));

    api.polled_job_runs.clear();
    api.regular_reply = Some(PollResult::Runs(Vec::new()));
    api.queued_reply = Some(PollResult::Runs(Vec::new()));
    api.in_progress_reply = Some(PollResult::Runs(Vec::new()));
    let after_fallback = t0 + Duration::from_secs(185);
    clock.set(after_fallback);
    poller.poll_due(&mut api, &mut slots, &mut rate_limits, &clock, &abort);
    assert_eq!(api.polled_job_runs, Vec::<u64>::new());
    assert_eq!(
        poller
            .queued_counts(&rate_limits, after_fallback)
            .get(&repo),
        Some(&0)
    );

    api.regular_reply = Some(PollResult::NotModified);
    let t200 = t0 + Duration::from_secs(200);
    clock.set(t200);
    poller.poll_due(&mut api, &mut slots, &mut rate_limits, &clock, &abort);
    assert_eq!(api.polled_job_runs, Vec::<u64>::new());
}
