use std::{io, os::unix::process::ExitStatusExt, process::ExitStatus, sync::Arc};

use anyhow::Context;
use github_runner::tray::{
    children::{ChildEnd, ChildOutcome},
    commands::{TrayCommand, UnitCommand},
    launch::ChildCommand,
    notice::{call_failed, child_failed, drain_sent, refused},
    view::TrayView,
};
use zbus::{Message, message::Flags};

use crate::fixtures::Scene;

#[test]
fn should_name_the_plain_summary_in_the_body_of_a_refused_click() {
    let observation = Scene {
        unit: Err("a & b".to_owned()),
        ..Scene::unit("active")
    }
    .observe();
    let notice = refused(
        TrayCommand::Unit(UnitCommand::Drain),
        &TrayView::new(&observation, 0),
    );
    assert_eq!(notice.summary, "Stop after the running jobs not sent");
    assert_eq!(
        notice.body,
        "The state changed since the menu showed the item. Now: unknown, a & b"
    );
}

fn method_error() -> zbus::Error {
    let call = Message::method_call("/org/freedesktop/systemd1", "StartUnit")
        .unwrap()
        .with_flags(Flags::NoAutoStart)
        .unwrap()
        .build(&())
        .unwrap();
    let reply = Message::error(
        &call.header(),
        "org.freedesktop.DBus.Error.InteractiveAuthorizationRequired",
    )
    .unwrap()
    .build(&("Interactive authentication required.",))
    .unwrap();
    zbus::Error::from(reply)
}

#[test]
fn should_name_the_error_of_a_failed_unit_call() {
    let timed_out = zbus::Error::InputOutput(Arc::new(io::Error::from(io::ErrorKind::TimedOut)));
    let rows = [
        (
            anyhow::Error::from(method_error()),
            "org.freedesktop.DBus.Error.InteractiveAuthorizationRequired: Interactive authentication required.",
        ),
        (
            anyhow::Error::from(timed_out),
            "No answer from systemd within 2 s; systemd can still run the call.",
        ),
        (anyhow::anyhow!("socket gone"), "socket gone"),
    ];
    for (error, expected) in rows {
        let notice = call_failed(UnitCommand::Start, &error);
        assert_eq!(notice.summary, "Start failed");
        assert_eq!(notice.body, expected);
        let wrapped = Err::<(), _>(error)
            .context("systemd StartUnit(aegis-runner.service) failed")
            .unwrap_err();
        let notice = call_failed(UnitCommand::Start, &wrapped);
        if expected == "socket gone" {
            assert_eq!(
                notice.body,
                "systemd StartUnit(aegis-runner.service) failed: socket gone"
            );
        } else {
            assert_eq!(notice.body, expected);
        }
    }
}

fn end(outcome: ChildOutcome) -> ChildEnd {
    ChildEnd {
        command: ChildCommand::ShowLogs,
        outcome,
    }
}

#[test]
fn should_report_each_child_that_did_not_exit_with_status_0() {
    let hint = "journalctl --user -u aegis-runner-tray.service shows its output";
    assert_eq!(
        child_failed(&end(ChildOutcome::Exited(ExitStatus::from_raw(0)))),
        None
    );
    let failed = child_failed(&end(ChildOutcome::Exited(ExitStatus::from_raw(256)))).unwrap();
    assert_eq!(failed.summary, "Show the log failed");
    assert_eq!(failed.body, format!("exit status: 1; {hint}"));
    let signal = child_failed(&end(ChildOutcome::Exited(ExitStatus::from_raw(15)))).unwrap();
    assert_eq!(signal.body, format!("signal: 15 (SIGTERM); {hint}"));
    let timed_out = child_failed(&end(ChildOutcome::TimedOut)).unwrap();
    assert_eq!(timed_out.body, format!("no end within 10 s; {hint}"));
}

#[test]
fn should_say_that_the_running_jobs_finish_after_a_drain() {
    let notice = drain_sent();
    assert_eq!(notice.summary, "Drain sent");
    assert_eq!(
        notice.body,
        "The supervisor drains at the end of its current step; the running jobs finish."
    );
}
