use github_runner::setup::{
    flow::{FlowExit, FlowMode, run_interactive, run_non_interactive, status_report},
    state::{HostConfigState, ServiceState, SetupStep},
    steps::RESUME_HINT,
    wizard::{SetupArgs, SetupMode, parse_setup_args},
};

use crate::fakes::{
    FakeHost, FakeState, KEY_A, KEY_B, ScriptedConsole, app_config, defaults, empty, hosts,
    pat_config, repo,
};

fn run_mode(host: &FakeHost, mode: FlowMode, console: &mut ScriptedConsole) -> FlowExit {
    let defaults = defaults();
    run_interactive(mode, &hosts(host, &defaults), console).unwrap()
}

#[test]
fn should_leave_the_disk_untouched_when_reconfigure_is_skipped_at_the_repositories() {
    let host = FakeHost::new(FakeState::configured());
    let mut console = ScriptedConsole::lines(&["", "", "", "skip"]);
    assert_eq!(
        run_mode(&host, FlowMode::Reconfigure, &mut console),
        FlowExit::Paused
    );
    assert_eq!(host.writes(), empty::<String>());
    assert_eq!(host.config(), Some(app_config(7, 9)));
}

#[test]
fn should_commit_key_and_config_together_and_restart_after_confirmation() {
    let mut current = app_config(7, 9);
    current.max_concurrent_vms = 5;
    let host = FakeHost::new(FakeState {
        config: HostConfigState::Valid(current),
        active_vms: vec!["aegis-runner-vm@0.service".to_owned()],
        ..FakeState::configured()
    });
    let mut console = ScriptedConsole::lines(&["", "/keys/b.pem", "", "2", "", "", "", "y"]);
    assert_eq!(
        run_mode(&host, FlowMode::Reconfigure, &mut console),
        FlowExit::Complete
    );
    assert_eq!(host.writes(), ["commit credential+config"]);
    let config = host.config().unwrap();
    assert_eq!(config.repos, [repo("o", "b")]);
    assert_eq!(config.max_concurrent_vms, 5);
    assert_eq!(config.hostname_tag, "oldhost");
    let state = host.state.borrow();
    assert_eq!(state.activations, [true]);
    assert!(state.discovery_keys.iter().all(|key| key == KEY_B));
    assert!(console.said("aegis-runner-vm@0.service"));
}

#[test]
fn should_pause_without_restart_when_the_restart_is_declined() {
    let host = FakeHost::new(FakeState::configured());
    let mut console = ScriptedConsole::lines(&["", "", "", "", "", "", "n"]);
    assert_eq!(
        run_mode(&host, FlowMode::Reconfigure, &mut console),
        FlowExit::Paused
    );
    assert_eq!(host.writes(), ["commit config"]);
    assert_eq!(host.state.borrow().activations, empty::<bool>());
}

#[test]
fn should_change_only_the_key_with_step_credential() {
    let host = FakeHost::new(FakeState::configured());
    let mut console = ScriptedConsole::lines(&["/keys/b.pem", "", "", "y"]);
    assert_eq!(
        run_mode(&host, FlowMode::Step(SetupStep::Credential), &mut console),
        FlowExit::Complete
    );
    assert_eq!(host.writes(), ["commit credential"]);
    assert_eq!(host.config(), Some(app_config(7, 9)));
    assert_eq!(host.state.borrow().activations, [true]);
}

#[test]
fn should_ask_before_restarting_a_healthy_service_with_step_service() {
    let host = FakeHost::new(FakeState::configured());
    let mut console = ScriptedConsole::lines(&["n"]);
    assert_eq!(
        run_mode(&host, FlowMode::Step(SetupStep::Service), &mut console),
        FlowExit::Paused
    );
    assert_eq!(host.state.borrow().activations, empty::<bool>());

    let host = FakeHost::new(FakeState::configured());
    let mut console = ScriptedConsole::lines(&["y"]);
    assert_eq!(
        run_mode(&host, FlowMode::Step(SetupStep::Service), &mut console),
        FlowExit::Complete
    );
    assert_eq!(host.state.borrow().activations, [true]);
}

#[test]
fn should_rebuild_an_existing_image_only_after_confirmation() {
    let host = FakeHost::new(FakeState::configured());
    let mut console = ScriptedConsole::lines(&[""]);
    assert_eq!(
        run_mode(&host, FlowMode::Step(SetupStep::Image), &mut console),
        FlowExit::Complete
    );
    assert_eq!(host.writes(), empty::<String>());

    let mut console = ScriptedConsole::lines(&["y"]);
    assert_eq!(
        run_mode(&host, FlowMode::Step(SetupStep::Image), &mut console),
        FlowExit::Complete
    );
    assert_eq!(host.writes(), ["image force=true"]);
}

#[test]
fn should_refuse_a_step_whose_prerequisites_are_missing() {
    let host = FakeHost::default();
    let mut console = ScriptedConsole::lines(&[]);
    assert_eq!(
        run_mode(&host, FlowMode::Step(SetupStep::Config), &mut console),
        FlowExit::Failed
    );
    assert!(console.said("needs the App ID"));
    let mut console = ScriptedConsole::lines(&[]);
    assert_eq!(
        run_mode(&host, FlowMode::Reconfigure, &mut console),
        FlowExit::Failed
    );
    assert!(console.said("no config.toml yet"));
}

#[test]
fn should_refuse_app_steps_on_a_pat_host_but_run_the_service_step() {
    let pat_host = || {
        FakeHost::new(FakeState {
            config: HostConfigState::Valid(pat_config()),
            credential: Some(b"ghp_token".to_vec()),
            ..FakeState::configured()
        })
    };
    for mode in [
        FlowMode::Reconfigure,
        FlowMode::Step(SetupStep::AppId),
        FlowMode::Step(SetupStep::Credential),
        FlowMode::Step(SetupStep::InstallationId),
        FlowMode::Step(SetupStep::Config),
    ] {
        let host = pat_host();
        let mut console = ScriptedConsole::lines(&[]);
        assert_eq!(
            run_mode(&host, mode, &mut console),
            FlowExit::Failed,
            "{mode:?}"
        );
        assert!(console.said("auth.kind is pat"), "{mode:?}");
        assert_eq!(host.writes(), empty::<String>(), "{mode:?}");
    }
    let host = pat_host();
    let mut console = ScriptedConsole::lines(&["y"]);
    assert_eq!(
        run_mode(&host, FlowMode::Step(SetupStep::Service), &mut console),
        FlowExit::Complete
    );
}

#[test]
fn should_fail_on_a_pat_host_without_a_usable_credential() {
    let host = FakeHost::new(FakeState {
        config: HostConfigState::Valid(pat_config()),
        credential: None,
        ..FakeState::configured()
    });
    let mut console = ScriptedConsole::lines(&[]);
    assert_eq!(
        run_mode(&host, FlowMode::Default, &mut console),
        FlowExit::Failed
    );
    assert!(console.said("PAT credential is not usable"));
}

#[test]
fn should_print_the_resume_hint_without_prompts_when_non_interactive_and_pending() {
    let host = FakeHost::new(FakeState::with_draft(Some(7), None));
    let defaults = defaults();
    let mut console = ScriptedConsole::lines(&[]);
    let exit = run_non_interactive(&hosts(&host, &defaults), &mut console).unwrap();
    assert_eq!(exit, FlowExit::Paused);
    assert_eq!(console.prompts, empty::<String>());
    assert!(console.said(RESUME_HINT));
    assert_eq!(host.writes(), empty::<String>());
}

#[test]
fn should_not_repair_or_remove_anything_when_non_interactive() {
    let host = FakeHost::new(FakeState {
        drift: vec!["/etc/aegis-runner/config.toml".to_owned()],
        ..FakeState::configured()
    });
    let defaults = defaults();
    let mut console = ScriptedConsole::lines(&[]);
    let exit = run_non_interactive(&hosts(&host, &defaults), &mut console).unwrap();
    assert_eq!(exit, FlowExit::Complete);
    assert_eq!(host.writes(), empty::<String>());
}

#[test]
fn should_fail_non_interactive_when_the_service_does_not_get_ready() {
    let host = FakeHost::new(FakeState {
        service: ServiceState::Starting,
        ready_result: false,
        ..FakeState::configured()
    });
    let defaults = defaults();
    let mut console = ScriptedConsole::lines(&[]);
    let exit = run_non_interactive(&hosts(&host, &defaults), &mut console).unwrap();
    assert_eq!(exit, FlowExit::Failed);
    assert!(console.said("journalctl -u aegis-runner.service"));
    assert_eq!(host.state.borrow().activations, empty::<bool>());
}

#[test]
fn should_mark_each_step_in_the_status_report() {
    let host = FakeHost::new(FakeState {
        credential: Some(KEY_A.to_vec()),
        ..FakeState::with_draft(Some(7), None)
    });
    let defaults = defaults();
    let mut console = ScriptedConsole::lines(&[]);
    let exit = status_report(&hosts(&host, &defaults), &mut console).unwrap();
    assert_eq!(exit, FlowExit::Paused);
    let lines: Vec<&str> = console.output.iter().map(String::as_str).collect();
    assert!(
        lines
            .iter()
            .any(|l| l.contains("[done]") && l.contains("app-id"))
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains("[done]") && l.contains("credential"))
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains("[next]") && l.contains("installation-id"))
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains("[pending]") && l.contains("service"))
    );
    assert_eq!(host.writes(), empty::<String>());

    let host = FakeHost::new(FakeState {
        drift: vec!["/etc/credstore.encrypted/aegis-runner-github".to_owned()],
        service: ServiceState::Starting,
        ..FakeState::configured()
    });
    let mut console = ScriptedConsole::lines(&[]);
    status_report(&hosts(&host, &defaults), &mut console).unwrap();
    assert!(console.said("[drift]"));
    assert!(console.said("[starting]"));
    assert_eq!(host.state.borrow().activations, empty::<bool>());

    let host = FakeHost::new(FakeState {
        service: ServiceState::Outdated,
        ..FakeState::configured()
    });
    let mut console = ScriptedConsole::lines(&[]);
    status_report(&hosts(&host, &defaults), &mut console).unwrap();
    assert!(
        console
            .output
            .iter()
            .any(|l| l.contains("[restart]") && l.contains("service"))
    );
}

#[test]
fn should_parse_the_setup_flags() {
    let parse = |args: &[&str]| parse_setup_args(args.iter().map(|arg| (*arg).to_owned()));
    let ok = |mode, non_interactive| {
        Ok(SetupArgs {
            mode,
            non_interactive,
        })
    };
    assert_eq!(parse(&[]), ok(SetupMode::Default, false));
    assert_eq!(parse(&["--non-interactive"]), ok(SetupMode::Default, true));
    assert_eq!(
        parse(&["--status", "--non-interactive"]),
        ok(SetupMode::Status, true)
    );
    assert_eq!(
        parse(&["--step", "installation-id"]),
        ok(SetupMode::Step(SetupStep::InstallationId), false)
    );
    for bad in [
        &["--status", "--reconfigure"][..],
        &["--step"],
        &["--step", "nope"],
        &["--non-interactive", "--step", "image"],
        &["--non-interactive", "--reset-draft"],
        &["--lock", "/tmp/x"],
    ] {
        assert!(parse(bad).is_err(), "{bad:?}");
    }
}
