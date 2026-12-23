use std::time::Duration;

use github_runner::{
    idle::signal::HostState,
    runtime_state::StatusMode,
    slot::state::SlotState,
    tray::{
        commands::{TrayCommand, UnitCommand, command_enabled},
        observation::RunnerObservation,
        view::{JOB_SLOTS, TrayView, menu_label},
    },
};

use crate::fixtures::{Scene, each_slot_state, job, running};

fn quarantined_unit() -> SlotState {
    each_slot_state().swap_remove(8)
}

fn view(scene: Scene) -> TrayView {
    TrayView::new(&scene.observe(), 0)
}

#[test]
fn should_name_an_icon_for_each_look_and_turn_the_animated_ones() {
    let working = Scene::active(StatusMode::Active, &[running(None)]).observe();
    let names: Vec<String> = (0..9)
        .map(|frame| TrayView::new(&working, frame).icon_name())
        .collect();
    assert_eq!(
        names,
        [
            "aegis-runner-working-0",
            "aegis-runner-working-45",
            "aegis-runner-working-90",
            "aegis-runner-working-135",
            "aegis-runner-working-180",
            "aegis-runner-working-225",
            "aegis-runner-working-270",
            "aegis-runner-working-315",
            "aegis-runner-working-0",
        ]
    );
    assert!(TrayView::new(&working, 0).is_animated());
    let draining = Scene::active(StatusMode::Draining, &[]).observe();
    assert_eq!(
        TrayView::new(&draining, 3).icon_name(),
        "aegis-runner-draining-135"
    );
    let stopped = Scene::unit("inactive").observe();
    assert_eq!(TrayView::new(&stopped, 3), TrayView::new(&stopped, 0));
    assert_eq!(
        TrayView::new(&stopped, 3).icon_name(),
        "aegis-runner-stopped"
    );
    assert!(!TrayView::new(&stopped, 0).is_animated());
}

#[test]
fn should_ask_for_attention_only_for_a_failure() {
    assert!(view(Scene::unit("failed")).needs_attention());
    assert_eq!(
        view(Scene::unit("failed")).icon_name(),
        "aegis-runner-failed"
    );
    assert!(!view(Scene::unit("inactive")).needs_attention());
    assert!(!view(Scene::active(StatusMode::Active, &[running(None)])).needs_attention());
}

#[test]
fn should_summarize_the_state_in_the_header_and_the_tooltip() {
    let quarantined = quarantined_unit();
    let rows = [
        (
            Scene::active(StatusMode::Active, &[running(None), running(None)]),
            "running, 2 jobs",
        ),
        (Scene::unit("inactive"), "stopped"),
        (
            Scene::unit("activating").with_reading(|reading| {
                reading.sub_state = "auto-restart".to_owned();
                reading.n_restarts = 4;
            }),
            "failed (4 restarts), restarting after a failure",
        ),
        (
            Scene::active(StatusMode::Active, &[SlotState::Idle]).with_snapshot(|snapshot| {
                snapshot.idle.waiting_jobs = 3;
                snapshot.idle.host_busy_percent = Some(63);
            }),
            "holding, 3 jobs wait for an idle host (busy 63%)",
        ),
        (
            Scene {
                unit: Err("no answer from systemd".to_owned()),
                ..Scene::unit("active")
            },
            "unknown, no answer from systemd",
        ),
        (
            Scene::active(
                StatusMode::Active,
                &[SlotState::Idle, running(None), quarantined],
            ),
            "running, 1 job; failed, slot 2 quarantined unit",
        ),
        (
            Scene::active(StatusMode::Active, &[running(None)])
                .with_reading(|reading| reading.load_state = "not-found".to_owned()),
            "running, 1 job; unit file not-found",
        ),
        (
            Scene::unit("failed").with_reading(|reading| reading.load_state = "masked".to_owned()),
            "unknown, unit file masked; failed, the supervisor unit failed",
        ),
        (
            Scene::active(StatusMode::Active, &[SlotState::Cleaning { attempts: 2 }]),
            "failed, slot 0: 2 failed tries",
        ),
        (
            Scene::active(StatusMode::Active, &[]).with_status_age(400),
            "unknown, no status for 400 s",
        ),
        (
            Scene::unit("active").with_main_age(Some(Duration::from_mins(1))),
            "unknown, no status file",
        ),
        (
            Scene::active(StatusMode::Active, &[running(None), quarantined_unit()])
                .with_reading(|reading| reading.n_restarts = 3)
                .with_main_age(Some(Duration::from_mins(20))),
            "running (3 restarts), 1 job; failed, slot 1 quarantined unit",
        ),
    ];
    for (scene, expected) in rows {
        let shown = view(scene);
        assert_eq!(shown.summary(), expected);
        assert_eq!(shown.tooltip(), format!("<span>{expected}</span>"));
        assert_eq!(shown.header(), format!("Aegis runner: {expected}"));
    }
}

#[test]
fn should_name_no_failure_for_a_stopped_unit_with_an_old_restart_count() {
    let stopped = view(
        Scene::unit("inactive")
            .with_reading(|reading| reading.n_restarts = 2)
            .with_main_age(Some(Duration::from_mins(5))),
    );
    assert!(!stopped.header().contains("failed"), "{}", stopped.header());
}

#[test]
fn should_keep_an_entry_for_each_of_the_64_slots_and_show_only_the_jobs() {
    let shown = view(Scene::active(
        StatusMode::Active,
        &[SlotState::Idle, running(Some(job("Check", Some(111))))],
    ));
    let items = shown.job_items();
    assert_eq!(items.len(), JOB_SLOTS);
    assert_eq!(JOB_SLOTS, 64);
    assert!(!items[0].visible);
    assert!(items[1].visible);
    assert_eq!(items[1].label, "example-owner/example-repo: Check");
    assert!(items[2..].iter().all(|item| !item.visible));
    assert_eq!(shown.job_count(), 1);
    assert_eq!(shown.jobs_label(), "Active jobs (1)");
    assert!(shown.enabled(TrayCommand::OpenSlot(1)));
    assert!(!shown.enabled(TrayCommand::OpenSlot(0)));
    assert!(!shown.enabled(TrayCommand::OpenSlot(JOB_SLOTS)));
}

#[test]
fn should_name_the_jobs_that_a_restart_or_a_stop_cancels() {
    let one = view(Scene::active(StatusMode::Active, &[running(None)]));
    assert_eq!(
        one.label(TrayCommand::Unit(UnitCommand::RestartNow)),
        "Restart now (cancels 1 job)"
    );
    assert_eq!(
        one.label(TrayCommand::Unit(UnitCommand::StopNow)),
        "Stop now (cancels 1 job)"
    );
    assert_eq!(
        one.label(TrayCommand::Unit(UnitCommand::Drain)),
        "Stop after the running jobs"
    );
    let two = view(Scene::active(
        StatusMode::Active,
        &[running(None), running(None)],
    ));
    assert_eq!(
        two.label(TrayCommand::Unit(UnitCommand::StopNow)),
        "Stop now (cancels 2 jobs)"
    );
    let none = view(Scene::active(StatusMode::Active, &[SlotState::Idle]));
    assert_eq!(
        none.label(TrayCommand::Unit(UnitCommand::StopNow)),
        "Stop now"
    );
    assert_eq!(none.label(TrayCommand::ShowLogs), "Show the log");
}

#[test]
fn should_take_the_menu_flags_from_the_command_rule() {
    let scenes = [
        Scene::unit("inactive"),
        Scene::not_loaded(),
        Scene::active(
            StatusMode::Active,
            &[
                SlotState::Idle,
                running(Some(job("Check", Some(111)))),
                running(None),
                quarantined_unit(),
                running(None),
            ],
        )
        .with_snapshot(|snapshot| snapshot.slots[4].repo = Some("not a repo".to_owned())),
    ];
    for scene in scenes {
        let observation: RunnerObservation = scene.observe();
        let shown = TrayView::new(&observation, 0);
        let commands = UnitCommand::ALL
            .into_iter()
            .map(TrayCommand::Unit)
            .chain([TrayCommand::ShowLogs])
            .chain((0..=JOB_SLOTS).map(TrayCommand::OpenSlot));
        for command in commands {
            assert_eq!(
                shown.enabled(command),
                command_enabled(command, &observation),
                "{command:?}"
            );
        }
    }
}

#[test]
fn should_double_each_underscore_of_every_menu_label() {
    assert_eq!(menu_label("a_b__c"), "a__b____c");
    let shown = view(
        Scene::active(
            StatusMode::Active,
            &[running(Some(job("lint_all", Some(1))))],
        )
        .with_snapshot(|snapshot| snapshot.slots[0].repo = Some("my_org/my_repo".to_owned())),
    );
    assert_eq!(shown.job_items()[0].label, "my__org/my__repo: lint__all");
    let stuck = view(Scene::active(
        StatusMode::Active,
        &[SlotState::ShutdownStuckUnit { runner: None }],
    ));
    assert_eq!(
        stuck.header(),
        "Aegis runner: failed, slot 0 shutdown stuck unit"
    );
    let unknown = view(Scene {
        unit: Err("x_y".to_owned()),
        ..Scene::unit("active")
    });
    assert_eq!(unknown.header(), "Aegis runner: unknown, x__y");
    assert_eq!(unknown.summary(), "unknown, x_y");
}

#[test]
fn should_give_the_tooltip_as_rich_text_and_the_header_as_plain_text() {
    let rows = [
        ("a & b", "<span>unknown, a &amp; b</span>"),
        ("<b>&</b>", "<span>unknown, &lt;b&gt;&amp;&lt;/b&gt;</span>"),
    ];
    for (error, tooltip) in rows {
        let shown = view(Scene {
            unit: Err(error.to_owned()),
            ..Scene::unit("active")
        });
        assert_eq!(shown.tooltip(), tooltip);
        assert_eq!(shown.summary(), format!("unknown, {error}"));
        assert_eq!(shown.header(), format!("Aegis runner: unknown, {error}"));
    }
}

#[test]
fn should_show_host_state_and_busy_percent_while_holding() {
    let states = [
        HostState::Measuring,
        HostState::Unreadable,
        HostState::Busy,
        HostState::FirstVmOnly,
        HostState::CpuPeak,
        HostState::Idle,
    ];
    for state in states {
        let (with_percent, without_percent) = match state {
            HostState::Measuring => (
                "holding, 1 job waits for an idle host (measuring, busy 15%)",
                "holding, 1 job waits for an idle host (measuring)",
            ),
            HostState::Unreadable => (
                "holding, 1 job waits for an idle host (unreadable, busy 15%)",
                "holding, 1 job waits for an idle host (unreadable)",
            ),
            HostState::Busy => (
                "holding, 1 job waits for an idle host (busy 15%)",
                "holding, 1 job waits for an idle host (busy)",
            ),
            HostState::FirstVmOnly => (
                "holding, 1 job waits for an idle host (first VM only, busy 15%)",
                "holding, 1 job waits for an idle host (first VM only)",
            ),
            HostState::CpuPeak => (
                "holding, 1 job waits for an idle host (CPU peak, busy 15%)",
                "holding, 1 job waits for an idle host (CPU peak)",
            ),
            HostState::Idle => (
                "holding, 1 job waits for an idle host (idle, busy 15%)",
                "holding, 1 job waits for an idle host (idle)",
            ),
        };
        for (busy_percent, expected) in [(Some(15), with_percent), (None, without_percent)] {
            let shown = view(
                Scene::active(StatusMode::Active, &[SlotState::Idle]).with_snapshot(|snapshot| {
                    snapshot.idle.waiting_jobs = 1;
                    snapshot.idle.host_state = state.as_str().to_owned();
                    snapshot.idle.host_busy_percent = busy_percent;
                }),
            );
            assert_eq!(shown.summary(), expected);
            assert_eq!(shown.tooltip(), format!("<span>{expected}</span>"));
            assert_eq!(shown.header(), format!("Aegis runner: {expected}"));
        }
    }

    let extra_rows = [
        (
            "",
            Some(63),
            3,
            "holding, 3 jobs wait for an idle host (busy 63%)",
        ),
        ("", None, 1, "holding, 1 job waits for an idle host"),
        ("   ", None, 1, "holding, 1 job waits for an idle host"),
        (
            "___",
            Some(15),
            1,
            "holding, 1 job waits for an idle host (busy 15%)",
        ),
        ("___", None, 1, "holding, 1 job waits for an idle host"),
        (
            "_busy_",
            Some(15),
            1,
            "holding, 1 job waits for an idle host (busy 15%)",
        ),
        (
            "thermal_limit",
            Some(20),
            2,
            "holding, 2 jobs wait for an idle host (thermal limit, busy 20%)",
        ),
    ];
    for (host_state, busy_percent, waiting_jobs, expected) in extra_rows {
        let shown = view(
            Scene::active(StatusMode::Active, &[SlotState::Idle]).with_snapshot(|snapshot| {
                snapshot.idle.waiting_jobs = waiting_jobs;
                snapshot.idle.host_state = host_state.to_owned();
                snapshot.idle.host_busy_percent = busy_percent;
            }),
        );
        assert_eq!(shown.summary(), expected);
        assert_eq!(shown.tooltip(), format!("<span>{expected}</span>"));
        assert_eq!(shown.header(), format!("Aegis runner: {expected}"));
    }
}
