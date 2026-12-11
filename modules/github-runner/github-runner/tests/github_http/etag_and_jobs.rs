use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use github_runner::github::{
    model::aggregate_jobs,
    rest::{DeleteRunnerResult, GitHubApi, GitHubRestClient, PollResult},
};

use crate::{
    mock_http::{FixedClock, LocalMockServer, MockReply, pat_auth, sample_repo},
    visibility::repo_visibility_reply,
};

#[test]
fn etag_304_fallbacks_and_retry_after_work_over_http() {
    let server = LocalMockServer::start(Box::new(|req| {
        match (req.method.as_str(), req.target.as_str()) {
            ("GET", "/repos/example-org/example-repo/actions/runs?per_page=30") => {
                if req.headers.get("if-none-match").map(String::as_str) == Some("\"etag-runs-1\"") {
                    MockReply {
                        status: 304,
                        headers: vec![],
                        body: String::new(),
                    }
                } else {
                    MockReply {
                        status: 200,
                        headers: vec![("ETag".to_owned(), "\"etag-runs-1\"".to_owned())],
                        body: r#"{"workflow_runs":[{"id":10,"status":"in_progress"}]}"#.to_owned(),
                    }
                }
            }
            ("GET", "/repos/example-org/example-repo/actions/runs?status=queued&per_page=30") => {
                MockReply {
                    status: 200,
                    headers: vec![],
                    body: r#"{"workflow_runs":[{"id":99,"status":"queued"}]}"#.to_owned(),
                }
            }
            (
                "GET",
                "/repos/example-org/example-repo/actions/runs?status=in_progress&per_page=30",
            ) => MockReply {
                status: 429,
                headers: vec![("Retry-After".to_owned(), "42".to_owned())],
                body: String::new(),
            },
            _ => MockReply {
                status: 404,
                headers: vec![],
                body: String::new(),
            },
        }
    }));

    let clock = FixedClock(1_700_000_000);
    let abort = AtomicBool::new(false);
    let mut client = GitHubRestClient::new(
        pat_auth(&server.base_url, "tok-secret"),
        &clock,
        &server.base_url,
    );
    let repo = sample_repo();

    assert!(matches!(
        client.poll_runs(&repo, None, &abort).unwrap(),
        PollResult::Runs(runs) if runs.len() == 1
    ));
    assert_eq!(
        client.poll_runs(&repo, None, &abort).unwrap(),
        PollResult::NotModified
    );
    assert!(matches!(
        client.poll_runs(&repo, Some("queued"), &abort).unwrap(),
        PollResult::Runs(runs) if runs[0].id == 99
    ));
    assert_eq!(
        client
            .poll_runs(&repo, Some("in_progress"), &abort)
            .unwrap(),
        PollResult::RateLimited {
            retry_after: Duration::from_secs(42),
        }
    );
}

#[test]
fn jobs_pagination_jitconfig_and_delete_races_work_over_http() {
    let base_holder = Arc::new(Mutex::new(String::new()));
    let base_for_handler = Arc::clone(&base_holder);
    let server = LocalMockServer::start(Box::new(move |req| {
        let base = base_for_handler.lock().unwrap().clone();
        match (req.method.as_str(), req.target.as_str()) {
            (
                "GET",
                "/repos/example-org/example-repo/actions/runs/10/jobs?filter=latest&per_page=100",
            ) => MockReply {
                status: 200,
                headers: vec![
                    ("ETag".to_owned(), "\"etag-j1\"".to_owned()),
                    (
                        "Link".to_owned(),
                        format!(
                            "<{base}/repos/example-org/example-repo/actions/runs/10/jobs?filter=latest&per_page=100&page=2>; rel=\"next\""
                        ),
                    ),
                ],
                body: r#"{"jobs":[{"id":1,"status":"queued","labels":["Self-Hosted","LINUX","x64","AEGIS-VM"]}]}"#
                    .to_owned(),
            },
            (
                "GET",
                "/repos/example-org/example-repo/actions/runs/10/jobs?filter=latest&per_page=100&page=2",
            ) => MockReply {
                status: 200,
                headers: vec![("ETag".to_owned(), "\"etag-j2\"".to_owned())],
                body: r#"{"jobs":[{"id":2,"status":"queued","labels":["self-hosted","aegis-vm"]}]}"#
                    .to_owned(),
            },
            ("GET", "/repos/example-org/example-repo") => repo_visibility_reply(true),
            ("POST", "/repos/example-org/example-repo/actions/runners/generate-jitconfig") => {
                assert!(req.body.contains("\"runner_group_id\":1"));
                MockReply {
                    status: 201,
                    headers: vec![],
                    body: r#"{"runner":{"id":77,"name":"aegis-vm-box-s0-1-1","status":"offline","busy":false},"encoded_jit_config":"super-secret-jit"}"#
                        .to_owned(),
                }
            }
            ("DELETE", "/repos/example-org/example-repo/actions/runners/77") => MockReply {
                status: 422,
                headers: vec![],
                body: String::new(),
            },
            ("DELETE", "/repos/example-org/example-repo/actions/runners/78") => MockReply {
                status: 503,
                headers: vec![],
                body: String::new(),
            },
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
    let mut client = GitHubRestClient::new(
        pat_auth(&server.base_url, "tok-secret"),
        &clock,
        &server.base_url,
    );
    let repo = sample_repo();
    let runner_labels = vec![
        "self-hosted".to_owned(),
        "linux".to_owned(),
        "x64".to_owned(),
        "aegis-vm".to_owned(),
    ];

    let jobs = client.list_run_jobs(&repo, 10, &abort).unwrap();
    assert_eq!(jobs.len(), 2);
    assert_eq!(
        aggregate_jobs(&jobs, &runner_labels).queued_matching_jobs,
        2
    );

    let jit = client
        .generate_jitconfig(&repo, "aegis-vm-box-s0-1-1", &runner_labels, &abort)
        .unwrap();
    assert!(!format!("{jit:?}").contains("super-secret-jit"));
    assert_eq!(
        client.delete_runner(&repo, 77, &abort).unwrap(),
        DeleteRunnerResult::Busy422
    );
    assert!(client.delete_runner(&repo, 78, &abort).is_err());
    assert_eq!(
        client.delete_runner(&repo, 79, &abort).unwrap(),
        DeleteRunnerResult::NotFound
    );
}

#[test]
fn etag_eviction_clears_cached_etags_for_runs_and_jobs() {
    let runs_calls = Arc::new(AtomicUsize::new(0));
    let runs_calls_bg = Arc::clone(&runs_calls);
    let runs_saw_inm = Arc::new(AtomicBool::new(false));
    let runs_saw_inm_bg = Arc::clone(&runs_saw_inm);
    let run11_calls = Arc::new(AtomicUsize::new(0));
    let run11_calls_bg = Arc::clone(&run11_calls);
    let run11_saw_inm = Arc::new(AtomicBool::new(false));
    let run11_saw_inm_bg = Arc::clone(&run11_saw_inm);

    let server = LocalMockServer::start(Box::new(move |req| match req.target.as_str() {
        "/repos/example-org/example-repo/actions/runs?per_page=30" => {
            let n = runs_calls_bg.fetch_add(1, Ordering::AcqRel);
            if n == 0 {
                MockReply {
                    status: 200,
                    headers: vec![("ETag".to_owned(), "\"etag-bad\"".to_owned())],
                    body: "{truncated".to_owned(),
                }
            } else if n == 1 {
                if req.headers.contains_key("if-none-match") {
                    runs_saw_inm_bg.store(true, Ordering::Release);
                }
                MockReply {
                    status: 200,
                    headers: vec![("ETag".to_owned(), "\"etag-runs\"".to_owned())],
                    body: r#"{"workflow_runs":[]}"#.to_owned(),
                }
            } else {
                if n >= 3 && req.headers.contains_key("if-none-match") {
                    runs_saw_inm_bg.store(true, Ordering::Release);
                }
                MockReply {
                    status: 200,
                    headers: vec![],
                    body: r#"{"workflow_runs":[]}"#.to_owned(),
                }
            }
        }
        "/repos/example-org/example-repo/actions/runs/11/jobs?filter=latest&per_page=100" => {
            let n = run11_calls_bg.fetch_add(1, Ordering::AcqRel);
            if n == 0 {
                MockReply {
                    status: 200,
                    headers: vec![("ETag".to_owned(), "\"etag-r11\"".to_owned())],
                    body: r#"{"jobs":[]}"#.to_owned(),
                }
            } else {
                if n >= 2 && req.headers.contains_key("if-none-match") {
                    run11_saw_inm_bg.store(true, Ordering::Release);
                }
                MockReply {
                    status: 200,
                    headers: vec![],
                    body: r#"{"jobs":[]}"#.to_owned(),
                }
            }
        }
        _ => MockReply {
            status: 404,
            headers: vec![],
            body: String::new(),
        },
    }));

    let clock = FixedClock(1_700_000_000);
    let abort = AtomicBool::new(false);
    let mut client =
        GitHubRestClient::new(pat_auth(&server.base_url, "tok"), &clock, &server.base_url);
    let repo = sample_repo();

    assert!(client.poll_runs(&repo, None, &abort).is_err());
    for _ in 0..3 {
        client.poll_runs(&repo, None, &abort).unwrap();
        client.list_run_jobs(&repo, 11, &abort).unwrap();
    }
    assert!(!runs_saw_inm.load(Ordering::Acquire));
    assert!(!run11_saw_inm.load(Ordering::Acquire));
}
