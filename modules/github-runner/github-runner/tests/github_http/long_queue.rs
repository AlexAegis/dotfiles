use std::{
    collections::BTreeMap,
    ops::Range,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use github_runner::{
    clock::Clock,
    github::{
        poller::RepoPoller,
        queued_demand::QueuedDemand,
        rate_limit::RepoRateLimits,
        rest::{GitHubApi, GitHubRestClient, IncompleteRunsError, PollResult},
    },
};
use jiff::Timestamp;

use crate::{
    fake_clock::FakeClock,
    mock_http::{FixedClock, LocalMockServer, MockReply, RecordedRequest, pat_auth, sample_repo},
};

const NOW: u64 = 1_765_500_000;
const HOUR: u64 = 3600;
const RUNS_PATH: &str = "/repos/example-org/example-repo/actions/runs";
const LARGEST_PAGE: usize = 40;
const STUCK_RUNS: Range<u64> = 100..120;
const WAITING_RUNS: Range<u64> = 1000..1070;
const COMPLETED_RUNS: Range<u64> = 2000..2005;

fn runs_newest_first() -> impl Iterator<Item = (u64, &'static str)> {
    let completed = COMPLETED_RUNS.map(|id| (id, "completed"));
    let queued = STUCK_RUNS.chain(WAITING_RUNS).map(|id| (id, "queued"));
    queued.chain(completed).rev()
}

fn json_reply(headers: Vec<(String, String)>, body: String) -> MockReply {
    MockReply {
        status: 200,
        headers,
        body,
    }
}

fn failed_reply(status: u16, headers: Vec<(String, String)>) -> MockReply {
    MockReply {
        status,
        headers,
        body: String::new(),
    }
}

fn run_page_reply(req: &RecordedRequest, query: &str) -> MockReply {
    let params: BTreeMap<&str, &str> = query
        .split('&')
        .filter_map(|param| param.split_once('='))
        .collect();
    let page_size = params["per_page"]
        .parse::<usize>()
        .unwrap()
        .min(LARGEST_PAGE);
    let page: usize = params.get("page").map_or(1, |page| page.parse().unwrap());
    let listed: Vec<_> = runs_newest_first()
        .filter(|(_, status)| params.get("status").is_none_or(|wanted| wanted == status))
        .collect();
    let headers = if listed.len() > page * page_size {
        let first_page_query = query.split("&page=").next().unwrap();
        vec![(
            "Link".to_owned(),
            format!(
                "<http://{}{RUNS_PATH}?{first_page_query}&page={}>; rel=\"next\"",
                req.headers["host"],
                page + 1
            ),
        )]
    } else {
        vec![]
    };
    let page_runs: Vec<String> = listed
        .iter()
        .skip((page - 1) * page_size)
        .take(page_size)
        .map(|(id, status)| format!(r#"{{"id":{id},"status":"{status}"}}"#))
        .collect();
    json_reply(
        headers,
        format!(r#"{{"workflow_runs":[{}]}}"#, page_runs.join(",")),
    )
}

fn jobs_reply(run_id: u64) -> MockReply {
    if STUCK_RUNS.contains(&run_id) {
        return json_reply(vec![], r#"{"jobs":[]}"#.to_owned());
    }
    let age_secs = 21 * HOUR - (run_id - WAITING_RUNS.start) * 600;
    let created = Timestamp::from_second(i64::try_from(NOW - age_secs).unwrap()).unwrap();
    json_reply(
        vec![],
        format!(
            r#"{{"jobs":[{{"id":{run_id},"status":"queued","labels":["self-hosted","aegis-vm"],"created_at":"{created}"}}]}}"#
        ),
    )
}

fn paging_github(req: &RecordedRequest) -> MockReply {
    let (path, query) = req.target.split_once('?').unwrap();
    if path == RUNS_PATH {
        return run_page_reply(req, query);
    }
    let run_id = path
        .strip_prefix(RUNS_PATH)
        .and_then(|rest| rest.strip_prefix('/'))
        .and_then(|rest| rest.strip_suffix("/jobs"))
        .unwrap();
    jobs_reply(run_id.parse().unwrap())
}

fn github_with_failed_second_page(status: u16, headers: Vec<(String, String)>) -> LocalMockServer {
    LocalMockServer::start(Box::new(move |req| {
        if req.target.contains("&page=2") {
            failed_reply(status, headers.clone())
        } else {
            paging_github(req)
        }
    }))
}

fn poll_queued_runs(server: &LocalMockServer, abort: &AtomicBool) -> anyhow::Result<PollResult> {
    let clock = FixedClock(NOW);
    GitHubRestClient::new(pat_auth(&server.base_url, "tok"), &clock, &server.base_url).poll_runs(
        &sample_repo(),
        Some("queued"),
        abort,
    )
}

#[test]
fn should_read_every_page_of_the_queued_runs() {
    let server = LocalMockServer::start(Box::new(paging_github));
    let PollResult::Runs(runs) = poll_queued_runs(&server, &AtomicBool::new(false)).unwrap() else {
        panic!("no list of runs");
    };
    let ids: Vec<u64> = runs.iter().rev().map(|run| run.id).collect();
    let expected: Vec<u64> = STUCK_RUNS.chain(WAITING_RUNS).collect();
    assert_eq!(ids, expected);
}

#[test]
fn should_name_the_error_of_a_later_page_and_keep_the_runs_before_it() {
    let server = github_with_failed_second_page(503, vec![]);
    let error = poll_queued_runs(&server, &AtomicBool::new(false)).unwrap_err();
    assert!(error.to_string().contains("HTTP 503"), "{error}");
    let incomplete: IncompleteRunsError = error.downcast().unwrap();
    assert_eq!(incomplete.runs.len(), LARGEST_PAGE);
}

#[test]
fn should_fail_when_the_first_page_fails() {
    let server = LocalMockServer::start(Box::new(|_| failed_reply(503, vec![])));
    assert!(poll_queued_runs(&server, &AtomicBool::new(false)).is_err());
}

#[test]
fn should_report_a_rate_limit_on_a_later_page_in_place_of_a_part_of_the_runs() {
    let retry_after = vec![("Retry-After".to_owned(), "42".to_owned())];
    let server = github_with_failed_second_page(429, retry_after);
    assert_eq!(
        poll_queued_runs(&server, &AtomicBool::new(false)).unwrap(),
        PollResult::RateLimited {
            retry_after: Duration::from_secs(42),
        }
    );
}

#[test]
fn should_stop_between_two_pages_on_sigterm() {
    let abort = Arc::new(AtomicBool::new(false));
    let abort_in_server = Arc::clone(&abort);
    let server = LocalMockServer::start(Box::new(move |req| {
        abort_in_server.store(true, Ordering::Release);
        paging_github(req)
    }));
    assert!(poll_queued_runs(&server, &abort).is_err());
    assert_eq!(server.request_targets().len(), 1);
}

fn known_after_polls(server: &LocalMockServer, waits_secs: &[u64]) -> Vec<QueuedDemand> {
    let clock = FakeClock::with_wall(NOW);
    let mut client =
        GitHubRestClient::new(pat_auth(&server.base_url, "tok"), &clock, &server.base_url);
    let labels = vec!["self-hosted".to_owned(), "aegis-vm".to_owned()];
    let mut poller = RepoPoller::new(vec![sample_repo()], 15, 90, labels, clock.now());
    waits_secs
        .iter()
        .map(|secs| {
            clock.advance(Duration::from_secs(*secs));
            poller.poll_due(
                &mut client,
                &mut [],
                &mut RepoRateLimits::default(),
                &clock,
                &AtomicBool::new(false),
            );
            poller.known_demand()[&sample_repo()].clone()
        })
        .collect()
}

fn job_requests(server: &LocalMockServer) -> usize {
    let targets = server.request_targets();
    targets
        .iter()
        .filter(|target| target.contains("/jobs?"))
        .count()
}

#[test]
fn should_know_a_long_queue_after_three_polls_of_30_runs() {
    let server = LocalMockServer::start(Box::new(paging_github));
    let known = known_after_polls(&server, &[0, 15, 15, 15]);
    let known_jobs: Vec<usize> = known.iter().map(QueuedDemand::len).collect();
    assert_eq!(known_jobs, [30, 50, 70, 70]);
    assert_eq!(known[2].age_secs(0, NOW), Some(21 * HOUR));
    assert_eq!(job_requests(&server), 4 * 30);
}

#[test]
fn should_use_the_first_page_while_a_later_page_fails() {
    let server = github_with_failed_second_page(503, vec![]);
    let known = known_after_polls(&server, &[0, 15]);
    assert_eq!(known[1].len(), LARGEST_PAGE);
}

#[test]
fn should_keep_the_first_page_when_the_next_lists_fail() {
    let lists_fail = AtomicBool::new(false);
    let server = LocalMockServer::start(Box::new(move |req| {
        if req.target.contains("&page=2") {
            lists_fail.store(true, Ordering::Release);
        }
        if req.target.contains("status=") && lists_fail.load(Ordering::Acquire) {
            return failed_reply(503, vec![]);
        }
        paging_github(req)
    }));
    let known = known_after_polls(&server, &[0, 15, 90]);
    let known_jobs: Vec<usize> = known.iter().map(QueuedDemand::len).collect();
    assert_eq!(known_jobs, [30, LARGEST_PAGE, LARGEST_PAGE]);
}

#[test]
fn should_keep_a_known_queue_when_a_later_page_fails() {
    let list_was_complete = AtomicBool::new(false);
    let server = LocalMockServer::start(Box::new(move |req| {
        let later_page = req.target.contains("&page=");
        if later_page && list_was_complete.load(Ordering::Acquire) {
            return failed_reply(503, vec![]);
        }
        if req.target.contains("&page=3") {
            list_was_complete.store(true, Ordering::Release);
        }
        paging_github(req)
    }));
    let known = known_after_polls(&server, &[0, 15, 15, 90]);
    assert_eq!(known[3].len(), 70);
    let second_pages = server.request_targets();
    let second_pages = second_pages
        .iter()
        .filter(|target| target.contains("&page=2"));
    assert_eq!(second_pages.count(), 2);
}
