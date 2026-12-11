use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex, atomic::AtomicBool},
    time::Duration,
};

use github_runner::{config::RepoKey, supervisor::DrainSignals};

use crate::{
    lifecycle::{default_resources, make_sup, queued_run_and_job},
    mock_supervisor::{
        FakeClock, MockApi, MockApiState, MockStorage, MockUnitsState, RecordingUnits, test_config,
    },
};

fn repo(name: &str) -> RepoKey {
    RepoKey {
        owner: "example-org".to_owned(),
        name: name.to_owned(),
    }
}

fn api_with_public_repo_1() -> MockApi {
    let (runs, jobs) = queued_run_and_job();
    MockApi::new(MockApiState {
        runs,
        jobs,
        public_repos: BTreeSet::from([repo("repo-1")]),
        ..MockApiState::default()
    })
}

fn polls_of(state: &Arc<Mutex<MockApiState>>, name: &str) -> usize {
    let guard = state.lock().unwrap();
    guard.polled_repos.iter().filter(|r| r.name == name).count()
}

fn refused_mints(state: &Arc<Mutex<MockApiState>>) -> usize {
    let guard = state.lock().unwrap();
    guard
        .events
        .iter()
        .filter(|event| event.starts_with("jit_public:"))
        .count()
}

#[test]
fn should_stop_serving_a_repository_that_turned_public_and_serve_the_private_one() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let drain = DrainSignals::default();
    let mut api = api_with_public_repo_1();
    let api_state = Arc::clone(&api.state);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let storage = MockStorage::default();
    let mut sup = make_sup(
        test_config(&["repo-1", "repo-2"]),
        &clock,
        &mut api,
        &resources,
        &mut units,
        &storage,
    );
    for _ in 0..80 {
        sup.step(&sigterm, &drain);
        clock.advance(Duration::from_secs(15));
    }
    assert_eq!(refused_mints(&api_state), 1);
    assert_eq!(polls_of(&api_state, "repo-1"), 1);
    assert!(polls_of(&api_state, "repo-2") > 1);
    assert!(api_state.lock().unwrap().jit_calls >= 1);
}

#[test]
fn should_skip_a_public_repository_at_startup_and_serve_the_others() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let drain = DrainSignals::default();
    let mut api = api_with_public_repo_1();
    let api_state = Arc::clone(&api.state);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let storage = MockStorage::default();
    let mut sup = make_sup(
        test_config(&["repo-1", "repo-2"]),
        &clock,
        &mut api,
        &resources,
        &mut units,
        &storage,
    );
    sup.startup(&sigterm).unwrap();
    for _ in 0..4 {
        sup.step(&sigterm, &drain);
        clock.advance(Duration::from_secs(15));
    }
    assert_eq!(polls_of(&api_state, "repo-1"), 0);
    assert_eq!(refused_mints(&api_state), 0);
    assert!(api_state.lock().unwrap().jit_calls >= 1);
}

#[test]
fn should_refuse_a_public_repository_once_when_several_slots_take_its_jobs() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let drain = DrainSignals::default();
    let mut api = api_with_public_repo_1();
    let api_state = Arc::clone(&api.state);
    {
        let mut guard = api_state.lock().unwrap();
        let mut second = guard.jobs[0].clone();
        second.id += 1;
        guard.jobs.push(second);
    }
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let storage = MockStorage::default();
    let mut sup = make_sup(
        test_config(&["repo-1"]),
        &clock,
        &mut api,
        &resources,
        &mut units,
        &storage,
    );
    for _ in 0..20 {
        sup.step(&sigterm, &drain);
        clock.advance(Duration::from_secs(15));
    }
    assert_eq!(refused_mints(&api_state), 1);
}
