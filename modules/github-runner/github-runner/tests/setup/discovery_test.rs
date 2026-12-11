use std::sync::atomic::AtomicBool;

use github_runner::setup::github_discovery::{DiscoveryError, GitHubDiscovery};

use crate::{
    fakes::{app_config, nz, repo},
    fs_store_test::test_rsa_pem,
    mock_http::{LocalMockServer, MockReply, RecordedRequest},
};

static NO_ABORT: AtomicBool = AtomicBool::new(false);

fn reply(status: u16, body: &str) -> MockReply {
    MockReply {
        status,
        headers: Vec::new(),
        body: body.to_owned(),
    }
}

fn token_exchange(req: &RecordedRequest) -> Option<MockReply> {
    (req.method == "POST" && req.target == "/app/installations/9/access_tokens").then(|| {
        reply(
            201,
            r#"{"token":"ghs_installation","expires_at":"2099-01-01T00:00:00Z"}"#,
        )
    })
}

fn bearer(req: &RecordedRequest) -> &str {
    req.headers
        .get("authorization")
        .and_then(|value| value.strip_prefix("Bearer "))
        .unwrap_or_default()
}

#[test]
fn should_list_installations_with_the_app_jwt_across_pages() {
    let server = LocalMockServer::start(Box::new(|req: &RecordedRequest| {
        let jwt = bearer(req);
        if jwt.split('.').count() != 3 {
            return reply(401, "{}");
        }
        match req.target.as_str() {
            "/app/installations?per_page=100" => MockReply {
                status: 200,
                headers: vec![(
                    "Link".to_owned(),
                    format!(
                        "<http://{}/app/installations?per_page=100&page=2>; rel=\"next\"",
                        req.headers["host"]
                    ),
                )],
                body: r#"[{"id":9,"account":{"login":"o"},"suspended_at":null,
                    "permissions":{"administration":"write","actions":"read"}}]"#
                    .to_owned(),
            },
            "/app/installations?per_page=100&page=2" => reply(
                200,
                r#"[{"id":10,"account":{"login":"p"},"suspended_at":"2026-01-01T00:00:00Z",
                    "permissions":{"administration":"write","actions":"read"}},
                   {"id":11,"account":{"login":"q"},"permissions":{"actions":"read"}},
                   {"id":12,"account":{"login":"r"},"permissions":{"administration":"write"}}]"#,
            ),
            _ => reply(404, "{}"),
        }
    }));
    let discovery = GitHubDiscovery::new(&server.base_url);
    let found = discovery
        .list_installations(nz(7), test_rsa_pem(), &NO_ABORT)
        .unwrap();
    let summary: Vec<(u64, Option<&str>)> = found
        .iter()
        .map(|item| (item.id.get(), item.problem.as_deref()))
        .collect();
    assert_eq!(
        summary,
        [
            (9, None),
            (10, Some("suspended")),
            (11, Some("missing Administration: Read and write")),
            (12, Some("missing Actions: Read-only")),
        ]
    );
}

#[test]
fn should_list_only_private_repositories_with_the_installation_token() {
    let server = LocalMockServer::start(Box::new(|req: &RecordedRequest| {
        if let Some(exchange) = token_exchange(req) {
            return exchange;
        }
        if bearer(req) != "ghs_installation" {
            return reply(401, "{}");
        }
        match req.target.as_str() {
            "/installation/repositories?per_page=100" => reply(
                200,
                r#"{"total_count":3,"repositories":[
                    {"name":"a","owner":{"login":"o"},"private":true},
                    {"name":"pub","owner":{"login":"o"},"private":false},
                    {"name":"b","owner":{"login":"o"},"private":true}]}"#,
            ),
            _ => reply(404, "{}"),
        }
    }));
    let discovery = GitHubDiscovery::new(&server.base_url);
    let repos = discovery
        .list_private_repos(nz(7), nz(9), test_rsa_pem(), &NO_ABORT)
        .unwrap();
    assert_eq!(repos, [repo("o", "a"), repo("o", "b")]);
}

#[test]
fn should_classify_auth_failures_as_rejected() {
    let server = LocalMockServer::start(Box::new(|req: &RecordedRequest| {
        match req.target.as_str() {
            "/app/installations?per_page=100" => reply(401, "{}"),
            _ => reply(404, r#"{"message":"Not Found"}"#),
        }
    }));
    let discovery = GitHubDiscovery::new(&server.base_url);
    let err = discovery
        .list_installations(nz(7), test_rsa_pem(), &NO_ABORT)
        .unwrap_err();
    assert!(
        matches!(&err, DiscoveryError::Rejected(reason) if reason.contains("HTTP 401")),
        "{err}"
    );
    let err = discovery
        .list_private_repos(nz(7), nz(9), test_rsa_pem(), &NO_ABORT)
        .unwrap_err();
    assert!(
        matches!(&err, DiscoveryError::Rejected(reason) if reason.contains("HTTP 404")),
        "{err}"
    );
    let err = discovery
        .list_installations(nz(7), b"not a key", &NO_ABORT)
        .unwrap_err();
    assert!(matches!(err, DiscoveryError::Rejected(_)), "{err}");
}

#[test]
fn should_classify_rate_limits_errors_and_foreign_links_as_unavailable() {
    let server = LocalMockServer::start(Box::new(|req: &RecordedRequest| {
        match req.target.as_str() {
            "/app/installations?per_page=100" => MockReply {
                status: 403,
                headers: vec![("Retry-After".to_owned(), "30".to_owned())],
                body: "{}".to_owned(),
            },
            "/installation/repositories?per_page=100" => MockReply {
                status: 200,
                headers: vec![(
                    "Link".to_owned(),
                    "<http://evil.invalid/installation/repositories?page=2>; rel=\"next\""
                        .to_owned(),
                )],
                body: r#"{"repositories":[]}"#.to_owned(),
            },
            _ => token_exchange(req).unwrap_or_else(|| reply(503, "{}")),
        }
    }));
    let discovery = GitHubDiscovery::new(&server.base_url);
    let err = discovery
        .list_installations(nz(7), test_rsa_pem(), &NO_ABORT)
        .unwrap_err();
    assert!(
        matches!(&err, DiscoveryError::Unavailable(inner) if inner.to_string().contains("retry after 30s")),
        "{err}"
    );
    let err = discovery
        .list_private_repos(nz(7), nz(9), test_rsa_pem(), &NO_ABORT)
        .unwrap_err();
    assert!(matches!(err, DiscoveryError::Unavailable(_)), "{err}");

    let offline = GitHubDiscovery::new("http://127.0.0.1:1");
    let err = offline
        .list_installations(nz(7), test_rsa_pem(), &NO_ABORT)
        .unwrap_err();
    assert!(matches!(err, DiscoveryError::Unavailable(_)), "{err}");
}

#[test]
fn should_refuse_public_repositories_and_run_the_preflight() {
    let server = LocalMockServer::start(Box::new(|req: &RecordedRequest| {
        if let Some(exchange) = token_exchange(req) {
            return exchange;
        }
        match req.target.as_str() {
            "/repos/o/a" => reply(200, r#"{"private":true}"#),
            "/repos/o/pub" => reply(200, r#"{"private":false}"#),
            "/repos/o/a/actions/runs?per_page=1" => reply(200, r#"{"workflow_runs":[]}"#),
            "/repos/o/a/actions/runners?per_page=1" => reply(200, r#"{"runners":[]}"#),
            _ => reply(404, "{}"),
        }
    }));
    let discovery = GitHubDiscovery::new(&server.base_url);
    let config = app_config(7, 9);
    discovery
        .verify_repos_and_preflight(&config, test_rsa_pem(), &NO_ABORT)
        .unwrap();
    let targets = server.request_targets();
    assert!(
        targets
            .iter()
            .any(|t| t.starts_with("GET /repos/o/a/actions/runners"))
    );

    let mut public = config;
    public.repos.push(repo("o", "pub"));
    let err = discovery
        .verify_repos_and_preflight(&public, test_rsa_pem(), &NO_ABORT)
        .unwrap_err();
    assert!(
        matches!(&err, DiscoveryError::Rejected(reason) if reason.contains("o/pub is public")),
        "{err}"
    );
}
