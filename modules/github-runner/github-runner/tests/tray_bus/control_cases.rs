use std::time::{Duration, Instant};

use github_runner::runtime_state::StatusMode;

use crate::{
    harness::{TrayRun, WAIT, until},
    systemd_stand_in::SystemdState,
};

const ALLOW_INTERACTIVE_AUTH: u8 = 0x4;
const UNIT_CALLS: [&str; 4] = ["StartUnit(", "StopUnit(", "RestartUnit(", "KillUnit("];

fn unit_calls(run: &TrayRun) -> Vec<String> {
    run.systemd
        .call_texts()
        .into_iter()
        .filter(|text| UNIT_CALLS.iter().any(|start| text.starts_with(start)))
        .collect()
}

fn active_run(drain_only_signal: bool) -> TrayRun {
    let run = TrayRun::start(SystemdState::active(), 0);
    run.write_status(StatusMode::Active, &[], drain_only_signal);
    run.wait_for_icon(WAIT, |icon| icon == "aegis-runner-idle");
    run
}

fn wait_for_notice(run: &TrayRun, within: Duration, summary: &str) -> String {
    until(within, || {
        run.desktop
            .shown()
            .into_iter()
            .find(|shown| shown.summary == summary)
            .map(|shown| shown.body)
    })
}

#[test]
fn should_send_one_call_without_interactive_authorization_for_each_control() {
    let stopped = TrayRun::start(SystemdState::default(), 0);
    stopped.wait_for_icon(WAIT, |icon| icon == "aegis-runner-stopped");
    stopped.click("Start");
    until(WAIT, || (unit_calls(&stopped).len() == 1).then_some(()));
    assert_eq!(
        unit_calls(&stopped),
        ["StartUnit(aegis-runner.service, replace)"]
    );
    let run = active_run(true);
    let expected = [
        ("Restart now", "RestartUnit(aegis-runner.service, replace)"),
        ("Stop now", "StopUnit(aegis-runner.service, replace)"),
        (
            "Stop after the running jobs",
            "KillUnit(aegis-runner.service, main, 12)",
        ),
    ];
    for (count, (label, _)) in expected.iter().enumerate() {
        run.click(label);
        until(WAIT, || (unit_calls(&run).len() == count + 1).then_some(()));
    }
    assert_eq!(unit_calls(&run), expected.map(|(_, call)| call));
    for call in stopped
        .systemd
        .calls()
        .into_iter()
        .chain(run.systemd.calls())
    {
        assert_eq!(call.flags & ALLOW_INTERACTIVE_AUTH, 0, "{}", call.text);
    }
}

#[test]
fn should_notify_a_sent_drain_and_send_each_click_of_it() {
    let run = active_run(true);
    run.click("Stop after the running jobs");
    let body = wait_for_notice(&run, WAIT, "Drain sent");
    assert!(body.contains("the running jobs finish"), "{body}");
    run.click("Stop after the running jobs");
    until(WAIT, || (unit_calls(&run).len() == 2).then_some(()));
    assert_eq!(
        unit_calls(&run),
        ["KillUnit(aegis-runner.service, main, 12)"; 2]
    );
}

#[test]
fn should_refuse_a_drain_for_a_supervisor_without_the_drain_signal() {
    let run = active_run(false);
    run.click("Stop after the running jobs");
    wait_for_notice(&run, WAIT, "Stop after the running jobs not sent");
    assert_eq!(unit_calls(&run), Vec::<String>::new());
}

#[test]
fn should_notify_a_refused_call_with_its_escaped_error_and_log_its_context() {
    let run = TrayRun::start(SystemdState::default(), 0);
    run.wait_for_icon(WAIT, |icon| icon == "aegis-runner-stopped");
    run.systemd.state().next_error = Some((
        "org.freedesktop.DBus.Error.InteractiveAuthorizationRequired".to_owned(),
        "<b>&".to_owned(),
    ));
    run.click("Start");
    let body = wait_for_notice(&run, WAIT, "Start failed");
    assert_eq!(
        body,
        "org.freedesktop.DBus.Error.InteractiveAuthorizationRequired: &lt;b&gt;&amp;"
    );
    until(WAIT, || {
        run.stderr()
            .contains("systemd StartUnit(aegis-runner.service) failed")
            .then_some(())
    });
}

#[test]
fn should_notify_a_call_that_systemd_does_not_answer_within_2_s() {
    let run = active_run(true);
    run.systemd
        .state()
        .silent_methods
        .push("RestartUnit".to_owned());
    let clicked = Instant::now();
    run.click("Restart now");
    let body = wait_for_notice(&run, Duration::from_secs(5), "Restart now failed");
    assert!(
        body.starts_with("No answer from systemd within 2 s"),
        "{body}"
    );
    assert!(clicked.elapsed() < Duration::from_secs(5));
}
