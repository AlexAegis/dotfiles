use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use github_runner::{
    config::RepoKey,
    github::{
        http::RateLimitedError,
        rest::{GitHubApi, GitHubRestClient, PollResult},
    },
};

use crate::{
    mock_http::{FixedClock, LocalMockServer, MockReply, pat_auth, sample_repo},
    visibility::repo_visibility_reply,
};

#[test]
fn rate_limit_propagation_works_for_jobs_runners_and_jit() {
    let server = LocalMockServer::start(Box::new(|req| match req.target.as_str() {
        "/repos/example-org/example-repo/actions/runs/12/jobs?filter=latest&per_page=100" => {
            MockReply {
                status: 429,
                headers: vec![("Retry-After".to_owned(), "33".to_owned())],
                body: String::new(),
            }
        }
        "/repos/example-org/example-repo/actions/runners?per_page=100" => MockReply {
            status: 429,
            headers: vec![("Retry-After".to_owned(), "27".to_owned())],
            body: String::new(),
        },
        "/repos/example-org/example-repo" => repo_visibility_reply(true),
        "/repos/example-org/example-repo/actions/runners/generate-jitconfig" => MockReply {
            status: 429,
            headers: vec![("Retry-After".to_owned(), "55".to_owned())],
            body: String::new(),
        },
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

    let job_rl = client.list_run_jobs(&repo, 12, &abort).unwrap_err();
    assert_eq!(
        job_rl.downcast_ref::<RateLimitedError>(),
        Some(&RateLimitedError {
            retry_after: Duration::from_secs(33),
        })
    );
    let runners_rl = client.list_runners(&repo, &abort).unwrap_err();
    assert_eq!(
        runners_rl.downcast_ref::<RateLimitedError>(),
        Some(&RateLimitedError {
            retry_after: Duration::from_secs(27),
        })
    );
    let jit_rl = client
        .generate_jitconfig(
            &repo,
            "aegis-vm-box-s0-1-1",
            &["self-hosted".to_owned()],
            &abort,
        )
        .unwrap_err();
    assert_eq!(
        jit_rl.downcast_ref::<RateLimitedError>(),
        Some(&RateLimitedError {
            retry_after: Duration::from_secs(55),
        })
    );
}

#[test]
fn http_403_distinguishes_zero_remaining_rate_limit_from_permission_denial() {
    let now = 1_700_000_000_u64;
    let reset = (now + 75).to_string();
    let server = LocalMockServer::start(Box::new(move |req| {
        if req.target.starts_with("/repos/example-org/rate-limited/") {
            MockReply {
                status: 403,
                headers: vec![
                    ("X-RateLimit-Remaining".to_owned(), "0".to_owned()),
                    ("X-RateLimit-Reset".to_owned(), reset.clone()),
                ],
                body: String::new(),
            }
        } else if req.target.starts_with("/repos/example-org/plain-denied/") {
            MockReply {
                status: 403,
                headers: vec![],
                body: String::new(),
            }
        } else if req.target.starts_with("/repos/example-org/remaining-10/") {
            MockReply {
                status: 403,
                headers: vec![
                    ("X-RateLimit-Remaining".to_owned(), "10".to_owned()),
                    ("X-RateLimit-Reset".to_owned(), reset.clone()),
                ],
                body: String::new(),
            }
        } else {
            MockReply {
                status: 404,
                headers: vec![],
                body: String::new(),
            }
        }
    }));

    let clock = FixedClock(now);
    let abort = AtomicBool::new(false);
    let mut client =
        GitHubRestClient::new(pat_auth(&server.base_url, "tok"), &clock, &server.base_url);
    let rl_repo = RepoKey {
        owner: "example-org".to_owned(),
        name: "rate-limited".to_owned(),
    };
    let denied_repo = RepoKey {
        owner: "example-org".to_owned(),
        name: "plain-denied".to_owned(),
    };
    let rem10_repo = RepoKey {
        owner: "example-org".to_owned(),
        name: "remaining-10".to_owned(),
    };

    assert_eq!(
        client.poll_runs(&rl_repo, None, &abort).unwrap(),
        PollResult::RateLimited {
            retry_after: Duration::from_secs(75),
        }
    );
    let jobs_rl = client.list_run_jobs(&rl_repo, 1, &abort).unwrap_err();
    assert_eq!(
        jobs_rl.downcast_ref::<RateLimitedError>(),
        Some(&RateLimitedError {
            retry_after: Duration::from_secs(75),
        })
    );

    for perm_repo in [&denied_repo, &rem10_repo] {
        let preflight_err = client.preflight(perm_repo, &abort).unwrap_err();
        assert!(preflight_err.downcast_ref::<RateLimitedError>().is_none());
        assert!(preflight_err.to_string().contains("HTTP 403"));

        let poll_err = client.poll_runs(perm_repo, None, &abort).unwrap_err();
        assert!(poll_err.downcast_ref::<RateLimitedError>().is_none());
        assert!(poll_err.to_string().contains("HTTP 403"));
    }
}

#[test]
fn pat_401_skips_retry_and_sigterm_aborts_pagination() {
    let abort = Arc::new(AtomicBool::new(false));
    let abort_in_server = Arc::clone(&abort);
    let base_holder = Arc::new(Mutex::new(String::new()));
    let base_for_handler = Arc::clone(&base_holder);

    let server = LocalMockServer::start(Box::new(move |req| {
        let base = base_for_handler.lock().unwrap().clone();
        if req.target == "/repos/example-org/example-repo/actions/runs?per_page=1" {
            MockReply {
                status: 401,
                headers: vec![],
                body: String::new(),
            }
        } else {
            abort_in_server.store(true, Ordering::Release);
            MockReply {
                status: 200,
                headers: vec![(
                    "Link".to_owned(),
                    format!(
                        "<{base}/repos/example-org/example-repo/actions/runs/5/jobs?filter=latest&per_page=100&page=2>; rel=\"next\""
                    ),
                )],
                body:
                    r#"{"jobs":[{"id":1,"status":"queued","labels":["self-hosted","aegis-vm"]}]}"#
                        .to_owned(),
            }
        }
    }));
    *base_holder.lock().unwrap() = server.base_url.clone();

    let clock = FixedClock(1_700_000_000);
    let mut pat_client =
        GitHubRestClient::new(pat_auth(&server.base_url, "tok"), &clock, &server.base_url);
    assert!(pat_client.preflight(&sample_repo(), &abort).is_err());
    let pat_401_count = server
        .request_targets()
        .iter()
        .filter(|t| t.contains("per_page=1"))
        .count();
    assert_eq!(pat_401_count, 1);

    assert!(pat_client.list_run_jobs(&sample_repo(), 5, &abort).is_err());
    assert!(
        !server
            .request_targets()
            .iter()
            .any(|t| t.contains("page=2"))
    );
}
