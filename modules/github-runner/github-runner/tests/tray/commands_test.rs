use github_runner::{
    runtime_state::StatusMode,
    slot::state::SlotState,
    tray::{
        commands::{Planned, TrayCommand, UnitCommand, command_enabled, plan},
        launch::ChildCommand,
        observation::RunnerObservation,
    },
};

use crate::fixtures::{Scene, job, running};

const START: TrayCommand = TrayCommand::Unit(UnitCommand::Start);
const RESTART: TrayCommand = TrayCommand::Unit(UnitCommand::RestartNow);
const DRAIN: TrayCommand = TrayCommand::Unit(UnitCommand::Drain);
const STOP: TrayCommand = TrayCommand::Unit(UnitCommand::StopNow);

fn flags(observation: &RunnerObservation) -> [bool; 5] {
    [START, RESTART, DRAIN, STOP, TrayCommand::ShowLogs]
        .map(|command| command_enabled(command, observation))
}

#[test]
fn should_enable_the_unit_commands_that_apply_to_each_unit_state() {
    let rows = [
        (
            "not loaded",
            Scene::not_loaded(),
            [true, false, false, false, true],
        ),
        (
            "inactive",
            Scene::unit("inactive"),
            [true, false, false, false, true],
        ),
        (
            "failed",
            Scene::unit("failed"),
            [true, false, false, false, true],
        ),
        (
            "inactive with a job",
            Scene::unit("inactive").with_reading(|reading| reading.status.has_pending_job = true),
            [false, false, false, true, true],
        ),
        (
            "activating",
            Scene::unit("activating"),
            [false, true, false, true, true],
        ),
        (
            "active without a file",
            Scene::unit("active"),
            [false, true, false, true, true],
        ),
        (
            "active with a file",
            Scene::active(StatusMode::Active, &[]),
            [false, true, true, true, true],
        ),
        (
            "deactivating",
            Scene::unit("deactivating"),
            [false, false, false, false, true],
        ),
        (
            "unreadable",
            Scene {
                unit: Err("no answer".to_owned()),
                ..Scene::active(StatusMode::Active, &[])
            },
            [false, false, false, false, true],
        ),
    ];
    for (label, scene, expected) in rows {
        assert_eq!(flags(&scene.observe()), expected, "{label}");
    }
}

#[test]
fn should_enable_drain_only_for_an_active_supervisor_that_takes_the_drain_signal() {
    let draining = Scene::active(StatusMode::Draining, &[]).observe();
    assert!(!command_enabled(DRAIN, &draining));
    let older = Scene::active(StatusMode::Active, &[])
        .with_snapshot(|snapshot| snapshot.drain_only_signal = false)
        .observe();
    assert!(!command_enabled(DRAIN, &older));
}

#[test]
fn should_disable_start_for_an_unusable_unit_file() {
    for load in ["not-found", "masked"] {
        let scene =
            Scene::unit("inactive").with_reading(|reading| reading.load_state = load.to_owned());
        assert!(!command_enabled(START, &scene.observe()), "{load}");
    }
}

#[test]
fn should_refuse_a_disabled_command_and_plan_each_enabled_one() {
    let stopped = Scene::unit("inactive").observe();
    assert_eq!(plan(RESTART, &stopped), Planned::Refused);
    assert_eq!(plan(START, &stopped), Planned::Unit(UnitCommand::Start));
    let active = Scene::active(StatusMode::Active, &[]).observe();
    assert_eq!(plan(START, &active), Planned::Refused);
    for command in [
        UnitCommand::RestartNow,
        UnitCommand::Drain,
        UnitCommand::StopNow,
    ] {
        assert_eq!(
            plan(TrayCommand::Unit(command), &active),
            Planned::Unit(command)
        );
    }
    assert_eq!(
        plan(TrayCommand::ShowLogs, &stopped),
        Planned::Child(ChildCommand::ShowLogs)
    );
}

#[test]
fn should_open_the_page_of_the_job_that_the_slot_has() {
    let slots = [
        SlotState::Idle,
        running(Some(job("Check", Some(111)))),
        SlotState::Idle,
        SlotState::Idle,
        SlotState::Idle,
        SlotState::Idle,
    ];
    let observation = Scene::active(StatusMode::Active, &slots).observe();
    let Planned::Child(ChildCommand::OpenPage(url)) = plan(TrayCommand::OpenSlot(1), &observation)
    else {
        panic!("no page planned");
    };
    assert_eq!(
        url.as_str(),
        "https://github.com/example-owner/example-repo/actions/runs/111/job/222"
    );
    assert_eq!(
        plan(TrayCommand::OpenSlot(5), &observation),
        Planned::Refused
    );
    assert!(!command_enabled(TrayCommand::OpenSlot(5), &observation));
}
