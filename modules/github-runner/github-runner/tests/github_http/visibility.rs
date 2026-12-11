use std::{sync::atomic::AtomicBool, time::Duration};

use github_runner::{
    config::RepoKey,
    github::{
        http::RateLimitedError,
        rest::{GitHubApi, GitHubRestClient},
        visibility::{RepoVisibility, RepositoryNotPrivateError},
    },
};

use crate::mock_http::{FixedClock, LocalMockServer, MockReply, pat_auth, sample_repo};

const JIT_PATH: &str = "/actions/runners/generate-jitconfig";

pub fn repo_visibility_reply(private: bool) -> MockReply {
    MockReply {
        status: 200,
        headers: vec![],
        body: format!(r#"{{"private":{private}}}"#),
    }
}

fn repo(name: &str) -> RepoKey {
    RepoKey {
        owner: "example-org".to_owned(),
        name: name.to_owned(),
    }
}

fn reply(status: u16, headers: &[(&str, &str)], body: &str) -> MockReply {
    MockReply {
        status,
        headers: headers
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect(),
        body: body.to_owned(),
    }
}

fn jit_reply() -> MockReply {
    reply(
        201,
        &[],
        r#"{"runner":{"id":7,"name":"aegis-vm-box-s0-1-1","status":"offline","busy":false},"encoded_jit_config":"jit"}"#,
    )
}

fn visibility_server() -> LocalMockServer {
    LocalMockServer::start(Box::new(|req| {
        let target = req.target.as_str();
        if target.ends_with(JIT_PATH) {
            return jit_reply();
        }
        match target {
            "/repos/example-org/example-repo" => repo_visibility_reply(true),
            "/repos/example-org/open" => repo_visibility_reply(false),
            "/repos/example-org/limited" => reply(429, &[("Retry-After", "31")], ""),
            "/repos/example-org/denied" => reply(403, &[], ""),
            "/repos/example-org/no-field" => reply(200, &[], r#"{"name":"no-field"}"#),
            _ if target.contains("?per_page=1") => reply(200, &[], "{}"),
            _ => reply(404, &[], ""),
        }
    }))
}

fn mint(client: &mut GitHubRestClient<'_>, repo: &RepoKey) -> anyhow::Result<()> {
    let labels = ["self-hosted".to_owned()];
    client
        .generate_jitconfig(
            repo,
            "aegis-vm-box-s0-1-1",
            &labels,
            &AtomicBool::new(false),
        )
        .map(drop)
}

fn jit_requests(server: &LocalMockServer) -> usize {
    server
        .request_targets()
        .iter()
        .filter(|target| target.contains(JIT_PATH))
        .count()
}

#[test]
fn should_read_the_visibility_before_it_mints_for_a_private_repository() {
    let server = visibility_server();
    let clock = FixedClock(1_700_000_000);
    let mut client =
        GitHubRestClient::new(pat_auth(&server.base_url, "tok"), &clock, &server.base_url);
    mint(&mut client, &sample_repo()).unwrap();
    let targets = server.request_targets();
    assert_eq!(targets.len(), 2, "{targets:?}");
    assert!(targets[0].starts_with("GET /repos/example-org/example-repo "));
    assert!(targets[1].starts_with(&format!("POST /repos/example-org/example-repo{JIT_PATH} ")));
}

#[test]
fn should_send_no_mint_request_for_a_public_repository() {
    let server = visibility_server();
    let clock = FixedClock(1_700_000_000);
    let mut client =
        GitHubRestClient::new(pat_auth(&server.base_url, "tok"), &clock, &server.base_url);
    let err = mint(&mut client, &repo("open")).unwrap_err();
    assert_eq!(
        err.downcast_ref::<RepositoryNotPrivateError>(),
        Some(&RepositoryNotPrivateError { repo: repo("open") })
    );
    assert_eq!(jit_requests(&server), 0);
}

#[test]
fn should_report_a_rate_limited_visibility_read_as_a_rate_limit() {
    let server = visibility_server();
    let clock = FixedClock(1_700_000_000);
    let mut client =
        GitHubRestClient::new(pat_auth(&server.base_url, "tok"), &clock, &server.base_url);
    let err = mint(&mut client, &repo("limited")).unwrap_err();
    assert_eq!(
        err.downcast_ref::<RateLimitedError>(),
        Some(&RateLimitedError {
            retry_after: Duration::from_secs(31),
        })
    );
    assert_eq!(jit_requests(&server), 0);
}

#[test]
fn should_refuse_to_mint_when_the_visibility_is_unknown() {
    let server = visibility_server();
    let clock = FixedClock(1_700_000_000);
    let mut client =
        GitHubRestClient::new(pat_auth(&server.base_url, "tok"), &clock, &server.base_url);
    for (name, expected) in [
        ("denied", "HTTP 403"),
        ("missing", "HTTP 404"),
        ("no-field", "failed to parse the visibility"),
    ] {
        let err = mint(&mut client, &repo(name)).unwrap_err();
        assert!(err.downcast_ref::<RateLimitedError>().is_none(), "{name}");
        assert!(
            err.downcast_ref::<RepositoryNotPrivateError>().is_none(),
            "{name}"
        );
        assert!(format!("{err:#}").contains(expected), "{name}: {err:#}");
    }
    assert_eq!(jit_requests(&server), 0);
}

#[test]
fn should_return_the_visibility_from_the_preflight() {
    let server = visibility_server();
    let clock = FixedClock(1_700_000_000);
    let abort = AtomicBool::new(false);
    let mut client =
        GitHubRestClient::new(pat_auth(&server.base_url, "tok"), &clock, &server.base_url);
    assert_eq!(
        client.preflight(&sample_repo(), &abort).unwrap(),
        RepoVisibility::Private
    );
    assert_eq!(
        client.preflight(&repo("open"), &abort).unwrap(),
        RepoVisibility::Public
    );
    assert!(client.preflight(&repo("denied"), &abort).is_err());
}
