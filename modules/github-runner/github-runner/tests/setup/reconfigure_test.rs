use github_runner::{
    config::AuthConfig,
    setup::{
        flow::{FlowExit, FlowMode, run_interactive},
        github_discovery::DiscoveryError,
        state::{DraftFile, ServiceState, SetupStep},
    },
};

use crate::fakes::{
    FakeHost, FakeState, KEY_A, KEY_B, ScriptedConsole, defaults, empty, hosts, nz,
};

fn run_mode(host: &FakeHost, mode: FlowMode, console: &mut ScriptedConsole) -> FlowExit {
    let defaults = defaults();
    run_interactive(mode, &hosts(host, &defaults), console).unwrap()
}

fn rejected_once() -> FakeHost {
    let mut state = FakeState::configured();
    state
        .installation_errors
        .push_back(DiscoveryError::Rejected("HTTP 404".to_owned()));
    FakeHost::new(state)
}

fn app_id_of(host: &FakeHost) -> u64 {
    match host.config().unwrap().auth {
        AuthConfig::GithubApp { app_id, .. } => app_id,
        AuthConfig::Pat { .. } => 0,
    }
}

fn count_prompts(console: &ScriptedConsole, prefix: &str) -> usize {
    console
        .prompts
        .iter()
        .filter(|prompt| prompt.starts_with(prefix))
        .count()
}

#[test]
fn should_commit_the_new_app_with_its_key_after_a_credential_redo() {
    let host = rejected_once();
    let mut console = ScriptedConsole::lines(&[
        "8",
        "/keys/b.pem",
        "credential",
        "/keys/b.pem",
        "",
        "",
        "",
        "",
        "n",
        "y",
    ]);
    assert_eq!(
        run_mode(&host, FlowMode::Reconfigure, &mut console),
        FlowExit::Complete
    );
    assert_eq!(app_id_of(&host), 8);
    assert_eq!(host.state.borrow().credential.as_deref(), Some(KEY_B));
    assert_eq!(host.writes(), ["commit credential+config"]);
    assert_eq!(count_prompts(&console, "GitHub App ID"), 1);
    assert_eq!(host.state.borrow().activations, [true]);
}

#[test]
fn should_run_the_cascade_once_after_an_app_id_redo() {
    let host = rejected_once();
    let mut console = ScriptedConsole::lines(&[
        "8",
        "/keys/b.pem",
        "app-id",
        "8",
        "/keys/b.pem",
        "",
        "",
        "",
        "",
        "n",
        "y",
    ]);
    assert_eq!(
        run_mode(&host, FlowMode::Reconfigure, &mut console),
        FlowExit::Complete
    );
    assert_eq!(count_prompts(&console, "GitHub App ID"), 2);
    assert_eq!(host.writes(), ["commit credential+config"]);
    assert_eq!(app_id_of(&host), 8);
    assert_eq!(console.remaining(), 0);
}

#[test]
fn should_offer_the_restart_again_when_setup_resumes_after_a_declined_restart() {
    let host = FakeHost::new(FakeState::configured());
    let mut console = ScriptedConsole::lines(&["", "", "", "2", "", "", "n"]);
    assert_eq!(
        run_mode(&host, FlowMode::Reconfigure, &mut console),
        FlowExit::Paused
    );
    assert_eq!(host.state.borrow().service, ServiceState::Outdated);
    let mut resume = ScriptedConsole::lines(&["y"]);
    assert_eq!(
        run_mode(&host, FlowMode::Default, &mut resume),
        FlowExit::Complete
    );
    assert_eq!(host.state.borrow().activations, [true]);
    assert!(resume.said("changed after aegis-runner.service started"));
}

#[test]
fn should_require_a_new_key_when_the_stored_key_is_invalid() {
    let host = FakeHost::new(FakeState {
        credential: Some(b"garbage".to_vec()),
        ..FakeState::configured()
    });
    let mut console = ScriptedConsole::lines(&["", "/keys/a.pem", "", "n", "y"]);
    assert_eq!(
        run_mode(&host, FlowMode::Default, &mut console),
        FlowExit::Complete
    );
    assert!(!console.prompts[0].contains("Enter keeps"));
    assert_eq!(host.state.borrow().credential.as_deref(), Some(KEY_A));
    assert_eq!(host.writes(), ["commit credential"]);
}

#[test]
fn should_write_nothing_when_step_credential_keeps_the_current_key() {
    let host = FakeHost::new(FakeState::configured());
    let mut console = ScriptedConsole::lines(&[""]);
    assert_eq!(
        run_mode(&host, FlowMode::Step(SetupStep::Credential), &mut console),
        FlowExit::Complete
    );
    assert_eq!(host.writes(), empty::<String>());
    assert!(console.said("Nothing changed"));
}

#[test]
fn should_ask_for_the_key_of_a_new_app_id_when_a_key_is_stored_without_a_draft() {
    let host = FakeHost::new(FakeState {
        credential: Some(KEY_A.to_vec()),
        ..FakeState::default()
    });
    let mut console = ScriptedConsole::lines(&["8", "/keys/b.pem", "n"]);
    assert_eq!(
        run_mode(&host, FlowMode::Default, &mut console),
        FlowExit::Paused
    );
    assert!(console.said("Keep it only if it belongs to App 8"));
    assert_eq!(host.state.borrow().credential.as_deref(), Some(KEY_B));
    let DraftFile::Valid(draft) = host.draft() else {
        panic!("no draft");
    };
    assert_eq!(draft.app_id, Some(nz(8)));
}

#[test]
fn should_refuse_step_installation_id_on_a_config_with_an_invalid_key() {
    let host = FakeHost::new(FakeState {
        credential: Some(b"garbage".to_vec()),
        ..FakeState::configured()
    });
    let mut console = ScriptedConsole::lines(&[]);
    assert_eq!(
        run_mode(
            &host,
            FlowMode::Step(SetupStep::InstallationId),
            &mut console
        ),
        FlowExit::Failed
    );
    assert!(console.said("needs a valid private key first"));
    assert_eq!(host.writes(), empty::<String>());
}

#[test]
fn should_enable_a_running_disabled_service_without_a_restart() {
    let host = FakeHost::new(FakeState {
        service: ServiceState::NeedsActivation { running: true },
        active_vms: vec!["aegis-runner-vm@0.service".to_owned()],
        ..FakeState::configured()
    });
    let mut console = ScriptedConsole::lines(&[]);
    assert_eq!(
        run_mode(&host, FlowMode::Default, &mut console),
        FlowExit::Complete
    );
    assert_eq!(host.state.borrow().activations, [false]);
    assert_eq!(console.prompts, empty::<String>());
}

#[test]
fn should_keep_the_staged_values_after_a_redo_from_the_repository_lookup() {
    let mut state = FakeState::configured();
    state
        .repo_errors
        .push_back(DiscoveryError::Rejected("HTTP 403".to_owned()));
    let host = FakeHost::new(state);
    let mut console = ScriptedConsole::lines(&[
        "8",
        "/keys/b.pem",
        "",
        "installation-id",
        "",
        "",
        "",
        "",
        "n",
        "y",
    ]);
    assert_eq!(
        run_mode(&host, FlowMode::Reconfigure, &mut console),
        FlowExit::Complete
    );
    assert_eq!(count_prompts(&console, "Installation ID"), 2);
    assert_eq!(app_id_of(&host), 8);
    assert_eq!(host.state.borrow().credential.as_deref(), Some(KEY_B));
    assert_eq!(host.writes(), ["commit credential+config"]);
}

#[test]
fn should_complete_a_step_before_config_toml_while_an_old_service_runs() {
    let host = FakeHost::new(FakeState {
        credential: Some(KEY_A.to_vec()),
        service: ServiceState::Healthy,
        ..FakeState::with_draft(Some(7), None)
    });
    let mut console = ScriptedConsole::lines(&["/keys/b.pem", "n"]);
    assert_eq!(
        run_mode(&host, FlowMode::Step(SetupStep::Credential), &mut console),
        FlowExit::Complete
    );
    assert_eq!(host.state.borrow().credential.as_deref(), Some(KEY_B));
    assert_eq!(host.state.borrow().activations, empty::<bool>());
}
