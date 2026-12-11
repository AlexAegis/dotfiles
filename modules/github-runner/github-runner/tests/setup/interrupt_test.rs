use std::sync::atomic::AtomicBool;

use github_runner::setup::{
    flow::{FlowExit, FlowMode, run_interactive, run_non_interactive},
    state::{ServiceState, SetupDefaults},
    steps::{RESUME_HINT, SetupHosts},
};

use crate::fakes::{FakeHost, FakeState, ScriptedConsole, defaults, empty};

fn never_ready(service: ServiceState) -> FakeHost {
    FakeHost::new(FakeState {
        service,
        ready_result: false,
        ..FakeState::configured()
    })
}

fn interrupted_hosts<'a>(
    host: &'a FakeHost,
    defaults: &'a SetupDefaults,
    abort: &'a AtomicBool,
) -> SetupHosts<'a> {
    SetupHosts {
        store: host,
        runtime: host,
        discovery: host,
        defaults,
        abort,
    }
}

#[test]
fn should_pause_when_interrupted_while_waiting_for_a_starting_service() {
    let host = never_ready(ServiceState::Starting);
    let defaults = defaults();
    let abort = AtomicBool::new(true);
    let mut console = ScriptedConsole::lines(&[]);
    let exit = run_interactive(
        FlowMode::Default,
        &interrupted_hosts(&host, &defaults, &abort),
        &mut console,
    )
    .unwrap();
    assert_eq!(exit, FlowExit::Paused);
    assert!(console.said(RESUME_HINT));
    assert_eq!(host.state.borrow().activations, empty::<bool>());
}

#[test]
fn should_pause_when_interrupted_while_waiting_after_the_start() {
    let host = never_ready(ServiceState::NeedsActivation { running: false });
    let defaults = defaults();
    let abort = AtomicBool::new(true);
    let mut console = ScriptedConsole::lines(&[]);
    let exit = run_interactive(
        FlowMode::Default,
        &interrupted_hosts(&host, &defaults, &abort),
        &mut console,
    )
    .unwrap();
    assert_eq!(exit, FlowExit::Paused);
    assert_eq!(host.state.borrow().activations, [false]);
}

#[test]
fn should_pause_without_a_terminal_when_interrupted_while_waiting() {
    let host = never_ready(ServiceState::Starting);
    let defaults = defaults();
    let abort = AtomicBool::new(true);
    let mut console = ScriptedConsole::lines(&[]);
    let exit =
        run_non_interactive(&interrupted_hosts(&host, &defaults, &abort), &mut console).unwrap();
    assert_eq!(exit, FlowExit::Paused);
    assert!(console.said(RESUME_HINT));
}
