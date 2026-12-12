use std::time::Duration;

use github_runner::{
    runtime_state::StatusMode,
    slot::state::SlotState,
    tray::look::{FailReason, RunnerLook, UnknownReason, failure, look},
};

use crate::fixtures::{Scene, each_slot_state, running};

fn stuck(slot: usize, state: &str) -> RunnerLook {
    RunnerLook::Failed(FailReason::SlotStuck {
        slot,
        state: state.to_owned(),
    })
}

fn quarantined() -> SlotState {
    each_slot_state().swap_remove(8)
}

fn check(rows: Vec<(&str, Scene, RunnerLook)>) {
    for (label, scene, expected) in rows {
        assert_eq!(look(&scene.observe()), expected, "{label}");
    }
}

#[test]
fn should_show_each_row_of_the_look_table() {
    let idle = || Scene::active(StatusMode::Active, &[SlotState::Idle]);
    check(vec![
        (
            "unreadable unit",
            Scene {
                unit: Err("no answer".to_owned()),
                ..idle()
            },
            RunnerLook::Unknown(UnknownReason::UnitUnreadable),
        ),
        (
            "unknown active state",
            Scene::unit("refreshing"),
            RunnerLook::Unknown(UnknownReason::UnknownActiveState),
        ),
        ("not loaded", Scene::not_loaded(), RunnerLook::Stopped),
        ("inactive", Scene::unit("inactive"), RunnerLook::Stopped),
        (
            "inactive with a job",
            Scene::unit("inactive").with_reading(|reading| reading.status.has_pending_job = true),
            RunnerLook::Busy,
        ),
        (
            "failed unit",
            Scene::unit("failed"),
            RunnerLook::Failed(FailReason::UnitFailed),
        ),
        (
            "deactivating",
            Scene::unit("deactivating"),
            RunnerLook::Draining,
        ),
        (
            "mode draining",
            Scene::active(StatusMode::Draining, &[]),
            RunnerLook::Draining,
        ),
        (
            "mode shutting down",
            Scene::active(StatusMode::ShuttingDown, &[]),
            RunnerLook::Draining,
        ),
        (
            "running slot",
            Scene::active(StatusMode::Active, &[running(None)]),
            RunnerLook::Working,
        ),
        (
            "quarantined slot",
            Scene::active(StatusMode::Active, &[quarantined()]),
            stuck(0, "quarantined_unit"),
        ),
        ("activating", Scene::unit("activating"), RunnerLook::Busy),
        (
            "mode starting",
            Scene::active(StatusMode::Starting, &[]),
            RunnerLook::Busy,
        ),
        (
            "waiting jobs",
            idle().with_snapshot(|snapshot| snapshot.idle.waiting_jobs = 3),
            RunnerLook::Holding,
        ),
        ("idle", idle(), RunnerLook::Idle),
    ]);
}

#[test]
fn should_show_each_slot_state_alone_with_its_look() {
    let expected = [
        RunnerLook::Idle,
        RunnerLook::Busy,
        RunnerLook::Busy,
        RunnerLook::Busy,
        RunnerLook::Working,
        RunnerLook::Busy,
        RunnerLook::Busy,
        RunnerLook::Busy,
        stuck(0, "quarantined_unit"),
        stuck(0, "quarantined_clean"),
        stuck(0, "shutdown_stuck_unit"),
    ];
    for (state, expected) in each_slot_state().into_iter().zip(expected) {
        let name = state.name();
        let scene = Scene::active(StatusMode::Active, &[state]);
        assert_eq!(look(&scene.observe()), expected, "{name}");
    }
}

#[test]
fn should_show_a_stale_status_file_as_unknown_before_draining_and_starting() {
    let stale = RunnerLook::Unknown(UnknownReason::StaleStatus);
    let aged = |mode, secs| Scene::active(mode, &[running(None)]).with_status_age(secs);
    check(vec![
        ("299 s", aged(StatusMode::Active, 299), RunnerLook::Working),
        ("300 s", aged(StatusMode::Active, 300), RunnerLook::Working),
        ("301 s", aged(StatusMode::Active, 301), stale.clone()),
        (
            "301 s starting",
            aged(StatusMode::Starting, 301),
            stale.clone(),
        ),
        ("301 s draining", aged(StatusMode::Draining, 301), stale),
    ]);
}

#[test]
fn should_spin_above_a_process_failure_and_below_a_unit_failure() {
    let restarted = |age| {
        Scene::active(StatusMode::Active, &[running(None)])
            .with_reading(|reading| reading.n_restarts = 1)
            .with_main_age(Some(age))
    };
    check(vec![
        (
            "running beside quarantined",
            Scene::active(StatusMode::Active, &[running(None), quarantined()]),
            RunnerLook::Working,
        ),
        (
            "running after a restart",
            restarted(Duration::from_mins(5)),
            RunnerLook::Working,
        ),
        (
            "draining with a running slot",
            Scene::active(StatusMode::Draining, &[running(None)]),
            RunnerLook::Draining,
        ),
        (
            "cleaning after a failed try",
            Scene::active(StatusMode::Active, &[SlotState::Cleaning { attempts: 1 }]),
            RunnerLook::Failed(FailReason::SlotFailures {
                slot: 0,
                failures: 1,
            }),
        ),
        (
            "activating in auto-restart",
            Scene::unit("activating")
                .with_reading(|reading| reading.sub_state = "auto-restart".to_owned()),
            RunnerLook::Failed(FailReason::AutoRestart),
        ),
        (
            "auto-restart-queued with a running slot",
            Scene::active(StatusMode::Active, &[running(None)])
                .with_reading(|reading| reading.sub_state = "auto-restart-queued".to_owned()),
            RunnerLook::Failed(FailReason::AutoRestart),
        ),
    ]);
}

#[test]
fn should_show_an_unusable_unit_file_as_unknown_only_without_a_process() {
    let gone = |state: &str, load: &'static str| {
        Scene::unit(state).with_reading(move |reading| reading.load_state = load.to_owned())
    };
    let unusable = RunnerLook::Unknown(UnknownReason::UnusableUnitFile);
    check(vec![
        (
            "inactive not-found",
            gone("inactive", "not-found"),
            unusable.clone(),
        ),
        (
            "inactive masked",
            gone("inactive", "masked"),
            unusable.clone(),
        ),
        (
            "failed not-found",
            gone("failed", "not-found"),
            unusable.clone(),
        ),
        ("failed masked", gone("failed", "masked"), unusable),
        (
            "active not-found with a running slot",
            Scene::active(StatusMode::Active, &[running(None)])
                .with_reading(|reading| reading.load_state = "not-found".to_owned()),
            RunnerLook::Working,
        ),
    ]);
}

#[test]
fn should_wait_30_s_for_the_first_status_file() {
    let young = |age| Scene::unit("active").with_main_age(age);
    let no_status = RunnerLook::Unknown(UnknownReason::NoTrustedStatus);
    check(vec![
        (
            "29 s",
            young(Some(Duration::from_secs(29))),
            RunnerLook::Busy,
        ),
        (
            "30 s",
            young(Some(Duration::from_secs(30))),
            no_status.clone(),
        ),
        (
            "31 s",
            young(Some(Duration::from_secs(31))),
            no_status.clone(),
        ),
        ("no start stamp", young(None), no_status),
    ]);
}

#[test]
fn should_count_a_recent_restart_as_a_failure_only_with_a_main_process() {
    let restarts = |count, age| {
        Scene::active(StatusMode::Active, &[SlotState::Idle])
            .with_reading(move |reading| reading.n_restarts = count)
            .with_main_age(age)
    };
    let recent = RunnerLook::Failed(FailReason::RecentRestart);
    check(vec![
        (
            "14 min",
            restarts(3, Some(Duration::from_mins(14))),
            recent.clone(),
        ),
        (
            "15 min",
            restarts(3, Some(Duration::from_mins(15))),
            RunnerLook::Idle,
        ),
        (
            "16 min",
            restarts(3, Some(Duration::from_mins(16))),
            RunnerLook::Idle,
        ),
        ("no start stamp", restarts(2, None), RunnerLook::Idle),
        (
            "activating without a main process",
            Scene::unit("activating")
                .with_reading(|reading| {
                    reading.status.main_pid = 0;
                    reading.n_restarts = 2;
                })
                .with_main_age(Some(Duration::from_mins(5))),
            RunnerLook::Busy,
        ),
        (
            "stopped with a count from before",
            Scene::unit("inactive")
                .with_reading(|reading| reading.n_restarts = 2)
                .with_main_age(Some(Duration::from_mins(5))),
            RunnerLook::Stopped,
        ),
    ]);
}

#[test]
fn should_name_each_failure_reason() {
    let reasons = [
        (Scene::unit("failed"), Some(FailReason::UnitFailed)),
        (
            Scene::active(StatusMode::Active, &[SlotState::Idle, quarantined()]),
            Some(FailReason::SlotStuck {
                slot: 1,
                state: "quarantined_unit".to_owned(),
            }),
        ),
        (
            Scene::active(StatusMode::Active, &[SlotState::Cleaning { attempts: 0 }]),
            None,
        ),
        (Scene::not_loaded(), None),
    ];
    for (scene, expected) in reasons {
        assert_eq!(failure(&scene.observe()), expected);
    }
}
