use std::time::Duration;

use github_runner::runtime_state::StatusMode;

use crate::{
    harness::{TrayRun, WAIT},
    systemd_stand_in::SystemdState,
};

#[test]
fn should_show_unknown_while_systemd_does_not_answer_and_recover_after() {
    let run = TrayRun::start(SystemdState::active(), 0);
    run.write_status(StatusMode::Active, &[], true);
    run.wait_for_icon(WAIT, |icon| icon == "aegis-runner-idle");
    run.systemd
        .state()
        .silent_methods
        .push("ListUnitsByPatterns".to_owned());
    run.wait_for_icon(Duration::from_secs(5), |icon| {
        icon == "aegis-runner-unknown"
    });
    run.systemd.state().silent_methods.clear();
    run.wait_for_icon(Duration::from_secs(5), |icon| icon == "aegis-runner-idle");
}

#[test]
fn should_exit_with_status_1_when_the_system_bus_closes() {
    let mut run = TrayRun::start(SystemdState::active(), 0);
    run.write_status(StatusMode::Active, &[], true);
    run.wait_for_icon(WAIT, |icon| icon == "aegis-runner-idle");
    run.stop_system_bus();
    let status = run.wait_for_exit(Duration::from_secs(5));
    assert_eq!(status.code(), Some(1));
}
