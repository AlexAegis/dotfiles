#[path = "common/mock_http.rs"]
mod mock_http;

use std::{
    collections::BTreeMap,
    process::Command,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use github_runner::{
    config::AuthConfig,
    github::{
        auth::{GitHubAuth, SecretString, parse_rfc3339_utc_secs, redact_secrets},
        model::{
            WorkflowJob, WorkflowRun, aggregate_jobs, format_runner_name, is_managed_runner_name,
            labels_match, parse_next_link,
        },
        rest::{GitHubApi, GitHubRestClient, PollResult},
    },
    slot::state::RunningJob,
};
use mock_http::{FixedClock, LocalMockServer, MockReply, pat_auth, sample_repo};

fn generate_test_rsa_pem() -> Vec<u8> {
    let key_out = Command::new("openssl")
        .args([
            "genpkey",
            "-algorithm",
            "RSA",
            "-pkeyopt",
            "rsa_keygen_bits:2048",
        ])
        .output()
        .expect("openssl must generate ephemeral test RSA key");
    assert!(key_out.status.success());
    key_out.stdout
}

#[test]
fn github_app_401_refreshes_token_and_sigterm_aborts_after_exchange() {
    let abort = Arc::new(AtomicBool::new(false));
    let abort_in_server = Arc::clone(&abort);
    let app_runs_calls = Arc::new(AtomicUsize::new(0));
    let app_runs_calls_bg = Arc::clone(&app_runs_calls);

    let server = LocalMockServer::start(Box::new(move |req| {
        assert!(req.headers.contains_key("authorization"));
        if req.target == "/app/installations/55/access_tokens" {
            let token_num = app_runs_calls_bg.load(Ordering::Acquire);
            if token_num >= 2 {
                abort_in_server.store(true, Ordering::Release);
            }
            MockReply {
                status: 201,
                headers: vec![],
                body: format!(
                    r#"{{"token":"ghs_ephemeral_{token_num}","expires_at":"2099-01-01T00:00:00Z"}}"#
                ),
            }
        } else {
            let n = app_runs_calls_bg.fetch_add(1, Ordering::AcqRel);
            if n == 0 {
                MockReply {
                    status: 401,
                    headers: vec![],
                    body: String::new(),
                }
            } else {
                MockReply {
                    status: 200,
                    headers: vec![],
                    body: r#"{"workflow_runs":[]}"#.to_owned(),
                }
            }
        }
    }));

    let key_pem = generate_test_rsa_pem();
    let app_cfg = AuthConfig::GithubApp {
        app_id: 12,
        installation_id: 55,
        credential_name: "github-auth".to_owned(),
    };
    let clock = FixedClock(1_700_000_000);
    let mut client = GitHubRestClient::new(
        GitHubAuth::from_bytes(&app_cfg, &key_pem, &server.base_url).unwrap(),
        &clock,
        &server.base_url,
    );
    assert_eq!(
        client.poll_runs(&sample_repo(), None, &abort).unwrap(),
        PollResult::Runs(Vec::new())
    );
    assert_eq!(app_runs_calls.load(Ordering::Acquire), 2);

    let mut aborting_client = GitHubRestClient::new(
        GitHubAuth::from_bytes(&app_cfg, &key_pem, &server.base_url).unwrap(),
        &clock,
        &server.base_url,
    );
    assert!(
        aborting_client
            .poll_runs(&sample_repo(), None, &abort)
            .is_err()
    );
    assert_eq!(app_runs_calls.load(Ordering::Acquire), 2);
    assert!(
        server
            .request_targets()
            .iter()
            .any(|t| t.contains("/app/installations/55/access_tokens"))
    );
    let _pat = pat_auth(&server.base_url, "unused-pat-check");
}

#[test]
fn models_rfc3339_runner_names_labels_and_secret_redaction() {
    let runner_labels = vec![
        "self-hosted".to_owned(),
        "linux".to_owned(),
        "x64".to_owned(),
        "aegis-vm".to_owned(),
    ];
    assert!(labels_match(
        &["SELF-HOSTED".to_owned(), "AEGIS-VM".to_owned()],
        &runner_labels
    ));
    assert!(!labels_match(
        &["self-hosted".to_owned(), "linux".to_owned()],
        &runner_labels
    ));
    assert!(!labels_match(
        &[
            "self-hosted".to_owned(),
            "aegis-vm".to_owned(),
            "gpu".to_owned()
        ],
        &runner_labels
    ));
    assert_eq!(
        parse_next_link(
            r#"<https://api.github.com/a?page=2>; rel="next", <https://api.github.com/a?page=9>; rel="last""#
        ),
        Some("https://api.github.com/a?page=2".to_owned())
    );

    assert_eq!(parse_rfc3339_utc_secs("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(
        parse_rfc3339_utc_secs("2024-02-29T12:34:56Z"),
        Some(1_709_210_096)
    );
    assert_eq!(
        parse_rfc3339_utc_secs("2024-02-29T12:34:56.789Z"),
        Some(1_709_210_096)
    );
    assert_eq!(parse_rfc3339_utc_secs("2024-02-29T12:34:56+01:00"), None);
    assert_eq!(parse_rfc3339_utc_secs("2024-13-01T00:00:00Z"), None);
    assert_eq!(parse_rfc3339_utc_secs("1969-12-31T23:59:59Z"), None);
    assert_eq!(
        parse_rfc3339_utc_secs("999999999999999999-01-01T00:00:00Z"),
        None
    );
    assert_eq!(parse_rfc3339_utc_secs("10000-01-01T00:00:00Z"), None);
    assert!(parse_rfc3339_utc_secs("9999-12-31T23:59:59Z").is_some());

    let generated = format_runner_name("box", 0, 0x1a2b, 3);
    assert_eq!(generated, "aegis-vm-box-s0-1a2b-3");
    assert!(is_managed_runner_name(&generated, "box"));
    assert!(!is_managed_runner_name("aegis-vm-box-2-s0-1a2b-3", "box"));
    assert!(!is_managed_runner_name(
        &format_runner_name("box-s0", 0, 0x1a2b, 3),
        "box"
    ));
    assert!(!is_managed_runner_name(
        &format_runner_name("box-s0-dead", 0, 0x1a2b, 3),
        "box"
    ));
    assert!(!is_managed_runner_name("aegis-vm-box-s0-nothex-1", "box"));
    assert!(!is_managed_runner_name("aegis-vm-box-s0-", "box"));
    assert!(!is_managed_runner_name("aegis-vm-box-sab-1", "box"));
    assert!(
        !WorkflowRun {
            id: 1,
            status: None
        }
        .is_active()
    );

    let secret = SecretString::new("ghp_very_secret_token".to_owned());
    assert_eq!(format!("{secret:?}"), "<redacted>");
    assert_eq!(format!("{secret}"), "<redacted>");
    assert_eq!(
        redact_secrets(
            "error with ghp_very_secret_token inside",
            &[secret.expose()]
        ),
        "error with <redacted> inside"
    );
    let jobs = vec![
        WorkflowJob {
            id: 1,
            status: "queued".to_owned(),
            labels: vec!["self-hosted".to_owned(), "aegis-vm".to_owned()],
            runner_name: None,
            created_at: None,
            ..Default::default()
        },
        WorkflowJob {
            id: 1,
            status: "queued".to_owned(),
            labels: vec!["self-hosted".to_owned(), "aegis-vm".to_owned()],
            runner_name: None,
            created_at: None,
            ..Default::default()
        },
    ];
    assert_eq!(aggregate_jobs(&jobs, &runner_labels).queued.len(), 1);
}

#[test]
fn should_keep_the_cleaned_name_and_the_run_of_each_job_that_names_a_runner() {
    let job = |id: u64, status: &str, runner_name: &str| WorkflowJob {
        id,
        status: status.to_owned(),
        runner_name: Some(runner_name.to_owned()),
        ..Default::default()
    };
    let jobs = vec![
        WorkflowJob {
            run_id: Some(9),
            name: Some("  build\u{202e}\u{1b}[2J  linux ".to_owned()),
            ..job(1, "in_progress", "aegis-vm-box-s0-1-1")
        },
        job(2, "completed", "aegis-vm-box-s1-1-2"),
        job(3, "queued", "aegis-vm-box-s2-1-3"),
        job(4, "in_progress", ""),
    ];
    let snapshot = aggregate_jobs(&jobs, &["self-hosted".to_owned(), "aegis-vm".to_owned()]);
    assert_eq!(
        snapshot.non_queued_jobs,
        BTreeMap::from([
            (
                "aegis-vm-box-s0-1-1".to_owned(),
                RunningJob {
                    job_id: 1,
                    run_id: Some(9),
                    name: "build?[2J linux".to_owned(),
                },
            ),
            (
                "aegis-vm-box-s1-1-2".to_owned(),
                RunningJob {
                    job_id: 2,
                    run_id: None,
                    name: String::new(),
                },
            ),
        ])
    );
}

#[test]
fn github_app_accepts_pkcs1_rsa_private_key_and_exchanges_token() {
    let key_out = Command::new("openssl")
        .args(["genrsa", "-traditional", "2048"])
        .output()
        .expect("openssl must generate ephemeral PKCS#1 RSA key");
    assert!(key_out.status.success());
    let pem_text = String::from_utf8(key_out.stdout.clone()).expect("PEM must be UTF-8");
    assert!(
        pem_text.contains("BEGIN RSA PRIVATE KEY"),
        "expected PKCS#1 RSA PEM header"
    );

    let server = LocalMockServer::start(Box::new(|req| {
        if req.target == "/app/installations/77/access_tokens" {
            let auth = req
                .headers
                .get("authorization")
                .expect("token exchange must send JWT");
            let jwt = auth.strip_prefix("Bearer ").expect("must use Bearer JWT");
            assert_eq!(jwt.split('.').count(), 3);
            MockReply {
                status: 201,
                headers: vec![],
                body: r#"{"token":"ghs_pkcs1_token","expires_at":"2099-01-01T00:00:00Z"}"#
                    .to_owned(),
            }
        } else {
            assert_eq!(
                req.headers.get("authorization").map(String::as_str),
                Some("Bearer ghs_pkcs1_token")
            );
            MockReply {
                status: 200,
                headers: vec![],
                body: r#"{"workflow_runs":[]}"#.to_owned(),
            }
        }
    }));

    let app_cfg = AuthConfig::GithubApp {
        app_id: 34,
        installation_id: 77,
        credential_name: "github-auth".to_owned(),
    };
    let clock = FixedClock(1_700_000_000);
    let abort = AtomicBool::new(false);
    let mut client = GitHubRestClient::new(
        GitHubAuth::from_bytes(&app_cfg, &key_out.stdout, &server.base_url)
            .expect("PKCS#1 RSA PEM must load"),
        &clock,
        &server.base_url,
    );
    assert_eq!(
        client.poll_runs(&sample_repo(), None, &abort).unwrap(),
        PollResult::Runs(Vec::new())
    );
    assert!(
        server
            .request_targets()
            .iter()
            .any(|t| t.starts_with("POST /app/installations/77/access_tokens "))
    );
}
