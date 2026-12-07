use std::{
    collections::BTreeMap,
    sync::{Arc, atomic::AtomicBool},
    time::Duration,
};

use github_runner::{
    config::RepoKey,
    github::rest::DeleteRunnerResult,
    slot::state::{SlotDeadlines, SlotState},
    supervisor::SupervisorSettings,
};

use crate::{
    harness::{
        default_resources, make_sup, queued_run_and_jobs, single_slot_config, stale_runner,
        step_after,
    },
    mock_supervisor::{
        FakeClock, MockApi, MockApiState, MockStorage, MockUnitsState, RecordingUnits, test_config,
    },
};

fn repo_key(name: &str) -> RepoKey {
    RepoKey {
        owner: "example-org".to_owned(),
        name: name.to_owned(),
    }
}

#[test]
fn slow_list_runners_anchors_rate_limit_to_post_http_clock_for_same_step_reaper_and_poller() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let sigterm = AtomicBool::new(false);
    let sigusr1 = AtomicBool::new(false);
    let repo1 = repo_key("repo-1");
    let repo2 = repo_key("repo-2");
    let mut api = MockApi::new(MockApiState {
        clock: Some(clock.clone()),
        runners_by_repo: BTreeMap::from([
            (repo1.clone(), Vec::new()),
            (repo2.clone(), vec![stale_runner(999)]),
        ]),
        delete_result: Ok(DeleteRunnerResult::Busy422),
        ..MockApiState::default()
    });
    let api_state = Arc::clone(&api.state);
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let storage = MockStorage::default();
    let settings = SupervisorSettings {
        stale_scan_interval: Duration::from_secs(15),
        ..SupervisorSettings::default()
    };
    let mut sup = make_sup(
        test_config(&["repo-1", "repo-2"]),
        settings,
        &clock,
        &mut api,
        &resources,
        &mut units,
        &storage,
    );

    sup.startup(&sigterm).unwrap();
    sup.step(&sigterm, &sigusr1);
    step_after(&mut sup, &clock, 7, &sigterm, &sigusr1);
    {
        let a = api_state.lock().unwrap();
        assert_eq!(a.deleted_ids, vec![999]);
        let r2_polls = a.polled_repos.iter().filter(|r| **r == repo2).count();
        assert_eq!(r2_polls, 1);
    }

    {
        let mut a = api_state.lock().unwrap();
        a.list_runners_delays
            .insert(repo1.clone(), Duration::from_secs(10));
        a.list_runners_errors.insert(repo1, "HTTP 500".to_owned());
        a.list_runners_rate_limits
            .insert(repo2.clone(), Duration::from_secs(10));
        a.delete_result = Ok(DeleteRunnerResult::Deleted);
    }
    step_after(&mut sup, &clock, 18, &sigterm, &sigusr1);
    {
        let a = api_state.lock().unwrap();
        assert_eq!(a.deleted_ids, vec![999]);
        let r2_polls = a.polled_repos.iter().filter(|r| **r == repo2).count();
        assert_eq!(r2_polls, 1);
    }

    {
        let mut a = api_state.lock().unwrap();
        a.list_runners_delays.clear();
        a.list_runners_errors.clear();
        a.list_runners_rate_limits.clear();
    }
    step_after(&mut sup, &clock, 9, &sigterm, &sigusr1);
    {
        let a = api_state.lock().unwrap();
        assert_eq!(a.deleted_ids, vec![999]);
        let r2_polls = a.polled_repos.iter().filter(|r| **r == repo2).count();
        assert_eq!(r2_polls, 1);
    }

    step_after(&mut sup, &clock, 1, &sigterm, &sigusr1);
    {
        let a = api_state.lock().unwrap();
        assert_eq!(a.deleted_ids, vec![999, 999]);
        let r2_polls = a.polled_repos.iter().filter(|r| **r == repo2).count();
        assert_eq!(r2_polls, 2);
    }
}

#[test]
fn slow_jit_and_delete_actions_anchor_rate_limit_to_post_http_clock() {
    let sigterm = AtomicBool::new(false);
    let sigusr1 = AtomicBool::new(false);
    let resources = default_resources();

    let jit_clock = FakeClock::with_wall(1_700_000_000);
    let (runs, jobs) = queued_run_and_jobs(1);
    let mut jit_api = MockApi::new(MockApiState {
        clock: Some(jit_clock.clone()),
        runs: runs.clone(),
        jobs: jobs.clone(),
        jit_delay: Some(Duration::from_secs(10)),
        jit_rate_limit: Some(Duration::from_secs(10)),
        ..MockApiState::default()
    });
    let jit_state = Arc::clone(&jit_api.state);
    let mut jit_units = RecordingUnits::new(MockUnitsState::default());
    let jit_storage = MockStorage::default();
    let mut jit_sup = make_sup(
        single_slot_config(),
        SupervisorSettings::default(),
        &jit_clock,
        &mut jit_api,
        &resources,
        &mut jit_units,
        &jit_storage,
    );
    jit_sup.step(&sigterm, &sigusr1);
    assert_eq!(jit_state.lock().unwrap().jit_calls, 1);

    {
        let mut a = jit_state.lock().unwrap();
        a.jit_delay = None;
        a.jit_rate_limit = None;
    }
    step_after(&mut jit_sup, &jit_clock, 9, &sigterm, &sigusr1);
    assert_eq!(jit_state.lock().unwrap().jit_calls, 1);
    assert_eq!(jit_state.lock().unwrap().polled_repos.len(), 1);

    step_after(&mut jit_sup, &jit_clock, 1, &sigterm, &sigusr1);
    assert_eq!(jit_state.lock().unwrap().polled_repos.len(), 2);
    assert_eq!(jit_state.lock().unwrap().jit_calls, 2);

    let del_clock = FakeClock::with_wall(1_700_000_000);
    let mut del_api = MockApi::new(MockApiState {
        clock: Some(del_clock.clone()),
        runs,
        jobs,
        runners: vec![stale_runner(999)],
        delete_result: Ok(DeleteRunnerResult::Busy422),
        ..MockApiState::default()
    });
    let del_state = Arc::clone(&del_api.state);
    let mut del_units = RecordingUnits::new(MockUnitsState::default());
    let del_storage = MockStorage::default();
    let settings = SupervisorSettings {
        deadlines: SlotDeadlines {
            pickup: Duration::from_secs(10),
            ..SlotDeadlines::default()
        },
        ..SupervisorSettings::default()
    };
    let mut del_sup = make_sup(
        single_slot_config(),
        settings,
        &del_clock,
        &mut del_api,
        &resources,
        &mut del_units,
        &del_storage,
    );
    del_sup.startup(&sigterm).unwrap();
    del_sup.step(&sigterm, &sigusr1);
    step_after(&mut del_sup, &del_clock, 5, &sigterm, &sigusr1);
    assert!(matches!(
        del_sup.slots()[0],
        SlotState::WaitingForPickup { .. }
    ));

    {
        let mut a = del_state.lock().unwrap();
        a.delete_delay = Some(Duration::from_secs(10));
        a.delete_result = Ok(DeleteRunnerResult::RateLimited {
            retry_after: Duration::from_secs(10),
        });
    }
    step_after(&mut del_sup, &del_clock, 10, &sigterm, &sigusr1);
    assert_eq!(del_state.lock().unwrap().deleted_ids, vec![999, 501]);

    {
        let mut a = del_state.lock().unwrap();
        a.delete_delay = None;
        a.delete_result = Ok(DeleteRunnerResult::Deleted);
    }
    step_after(&mut del_sup, &del_clock, 9, &sigterm, &sigusr1);
    assert_eq!(del_state.lock().unwrap().deleted_ids, vec![999, 501]);

    step_after(&mut del_sup, &del_clock, 1, &sigterm, &sigusr1);
    assert_eq!(
        del_state.lock().unwrap().deleted_ids,
        vec![999, 501, 501, 999]
    );
}
