use github_runner::setup::{
    flow::{FlowExit, FlowMode, run_interactive},
    github_discovery::DiscoveryError,
    host::ImageBuild,
    prompt::PromptAnswer,
    state::{DraftFile, HostConfigState, ServiceState},
    steps::RESUME_HINT,
};

use crate::fakes::{
    FakeHost, FakeState, KEY_A, KEY_B, ScriptedConsole, app_config, defaults, empty, hosts, nz,
    repo,
};

fn run(host: &FakeHost, console: &mut ScriptedConsole) -> FlowExit {
    let defaults = defaults();
    run_interactive(FlowMode::Default, &hosts(host, &defaults), console).unwrap()
}

#[test]
fn should_complete_all_six_steps_on_a_fresh_host_with_the_defaults() {
    let host = FakeHost::default();
    let mut console = ScriptedConsole::lines(&["", "/keys/a.pem", "", "", "", "", ""]);
    assert_eq!(run(&host, &mut console), FlowExit::Complete);
    let config = host.config().expect("config written");
    assert_eq!(config, {
        let mut expected = app_config(7, 9);
        expected.hostname_tag = "testhost".to_owned();
        expected.repos = vec![repo("o", "a"), repo("o", "b")];
        expected
    });
    assert_eq!(host.draft(), DraftFile::Missing);
    assert_eq!(
        host.writes(),
        [
            "draft",
            "commit credential",
            "draft",
            "commit config",
            "remove draft",
            "image force=false"
        ]
    );
    assert_eq!(host.state.borrow().activations, [false]);
    assert_eq!(console.remaining(), 0);
    assert!(console.said("aegis-runner setup: complete"));
}

#[test]
fn should_pause_without_writes_when_the_app_id_prompt_is_skipped() {
    let host = FakeHost::default();
    let mut console = ScriptedConsole::lines(&["skip"]);
    assert_eq!(run(&host, &mut console), FlowExit::Paused);
    assert_eq!(host.writes(), empty::<String>());
    assert!(console.said(RESUME_HINT));
}

#[test]
fn should_pause_on_interrupt_and_on_end_of_input() {
    for answer in [PromptAnswer::Interrupted, PromptAnswer::Eof] {
        let host = FakeHost::new(FakeState::with_draft(Some(7), None));
        let mut console = ScriptedConsole::lines(&[]).then(answer.clone());
        assert_eq!(run(&host, &mut console), FlowExit::Paused, "{answer:?}");
        assert_eq!(host.writes(), empty::<String>(), "{answer:?}");
    }
}

#[test]
fn should_resume_at_the_installation_step_after_a_pause() {
    let host = FakeHost::new(FakeState {
        credential: Some(KEY_A.to_vec()),
        ..FakeState::with_draft(Some(7), None)
    });
    let mut console = ScriptedConsole::lines(&["skip"]);
    assert_eq!(run(&host, &mut console), FlowExit::Paused);
    assert!(console.prompts[0].starts_with("Installation ID [9]"));
    assert_eq!(host.writes(), empty::<String>());
}

#[test]
fn should_fail_on_a_corrupt_draft_without_prompts() {
    let host = FakeHost::new(FakeState {
        draft: DraftFile::Corrupt("bad".to_owned()),
        ..FakeState::default()
    });
    let mut console = ScriptedConsole::lines(&[]);
    assert_eq!(run(&host, &mut console), FlowExit::Failed);
    assert_eq!(console.prompts, empty::<String>());
    assert!(console.said("--reset-draft"));
    assert!(console.said("[corrupt]"));
}

#[test]
fn should_report_a_corrupt_config_without_suggesting_reset_draft() {
    let host = FakeHost::new(FakeState {
        config: HostConfigState::Invalid("bad toml".to_owned()),
        draft: DraftFile::Corrupt("bad".to_owned()),
        ..FakeState::default()
    });
    let mut console = ScriptedConsole::lines(&[]);
    assert_eq!(run(&host, &mut console), FlowExit::Failed);
    assert!(console.said("config.toml is invalid: bad toml"));
    assert!(!console.said("--reset-draft"));
    assert_eq!(host.writes(), empty::<String>());
}

#[test]
fn should_fail_on_missing_prerequisites_before_any_repair() {
    let host = FakeHost::new(FakeState {
        missing_prereqs: vec!["/dev/kvm character device (KVM)".to_owned()],
        drift: vec!["/etc/aegis-runner/config.toml".to_owned()],
        ..FakeState::configured()
    });
    let mut console = ScriptedConsole::lines(&[]);
    assert_eq!(run(&host, &mut console), FlowExit::Failed);
    assert!(console.said("/dev/kvm"));
    assert_eq!(host.writes(), empty::<String>());
}

#[test]
fn should_poll_a_starting_service_and_complete_without_prompts() {
    let host = FakeHost::new(FakeState {
        service: ServiceState::Starting,
        ..FakeState::configured()
    });
    let mut console = ScriptedConsole::lines(&[]);
    assert_eq!(run(&host, &mut console), FlowExit::Complete);
    assert_eq!(console.prompts, empty::<String>());
    assert_eq!(host.state.borrow().activations, empty::<bool>());
}

#[test]
fn should_not_restart_a_service_that_stays_starting_and_fail_when_it_never_gets_ready() {
    let host = FakeHost::new(FakeState {
        service: ServiceState::Starting,
        ready_result: false,
        ..FakeState::configured()
    });
    let defaults = defaults();
    let mut console = ScriptedConsole::lines(&[]);
    let err = run_interactive(FlowMode::Default, &hosts(&host, &defaults), &mut console)
        .expect_err("service never gets ready");
    assert!(format!("{err:#}").contains("did not report ready"));
    assert_eq!(host.state.borrow().activations, [false]);
    assert_eq!(console.prompts, empty::<String>());
}

#[test]
fn should_remove_a_leftover_draft_and_repair_drift_when_config_is_valid() {
    let host = FakeHost::new(FakeState {
        drift: vec!["/etc/aegis-runner/config.toml".to_owned()],
        ..FakeState {
            draft: DraftFile::Corrupt("stale".to_owned()),
            ..FakeState::configured()
        }
    });
    let mut console = ScriptedConsole::lines(&[]);
    assert_eq!(run(&host, &mut console), FlowExit::Complete);
    assert_eq!(
        host.writes(),
        ["repair /etc/aegis-runner/config.toml", "remove draft"]
    );
}

#[test]
fn should_require_the_new_key_before_saving_a_changed_app_id() {
    let state = || FakeState {
        credential: Some(KEY_A.to_vec()),
        ..FakeState::with_draft(Some(7), Some(9))
    };
    let defaults = defaults();
    let host = FakeHost::new(state());
    let mut console = ScriptedConsole::lines(&["8", "skip"]);
    let exit = run_interactive(
        FlowMode::Step(github_runner::setup::state::SetupStep::AppId),
        &hosts(&host, &defaults),
        &mut console,
    );
    assert_eq!(exit.unwrap(), FlowExit::Paused);
    assert_eq!(host.writes(), empty::<String>());

    let host = FakeHost::new(state());
    let mut console = ScriptedConsole::lines(&["8", "/keys/b.pem", "y"]);
    let exit = run_interactive(
        FlowMode::Step(github_runner::setup::state::SetupStep::AppId),
        &hosts(&host, &defaults),
        &mut console,
    );
    assert_eq!(exit.unwrap(), FlowExit::Complete);
    assert_eq!(
        host.writes(),
        ["commit credential", "draft", "delete /keys/b.pem"]
    );
    let state = host.state.borrow();
    assert_eq!(state.credential.as_deref(), Some(KEY_B));
    match &state.draft {
        DraftFile::Valid(draft) => {
            assert_eq!(draft.app_id, Some(nz(8)));
            assert_eq!(draft.installation_id, None);
        }
        other => panic!("unexpected draft {other:?}"),
    }
}

#[test]
fn should_offer_the_app_id_again_when_github_rejects_the_installation_lookup() {
    let host = FakeHost::new(FakeState {
        credential: Some(KEY_A.to_vec()),
        installation_errors: [DiscoveryError::Rejected(
            "GET /app/installations returned HTTP 401".to_owned(),
        )]
        .into(),
        ..FakeState::with_draft(Some(7), None)
    });
    let mut console = ScriptedConsole::lines(&["app-id", "8", "/keys/b.pem", "", "", "skip"]);
    assert_eq!(run(&host, &mut console), FlowExit::Paused);
    assert!(console.said("HTTP 401"));
    match host.draft() {
        DraftFile::Valid(draft) => {
            assert_eq!(draft.app_id, Some(nz(8)));
            assert_eq!(draft.installation_id, Some(nz(9)));
        }
        other => panic!("unexpected draft {other:?}"),
    }
    assert_eq!(host.state.borrow().discovery_keys.last().unwrap(), KEY_B);
}

#[test]
fn should_accept_a_manual_installation_id_when_the_api_is_unavailable() {
    let host = FakeHost::new(FakeState {
        credential: Some(KEY_A.to_vec()),
        installation_errors: [DiscoveryError::Unavailable(anyhow::anyhow!("offline"))].into(),
        ..FakeState::with_draft(Some(7), None)
    });
    let mut console = ScriptedConsole::lines(&["12", "skip"]);
    assert_eq!(run(&host, &mut console), FlowExit::Paused);
    assert!(console.said("offline"));
    match host.draft() {
        DraftFile::Valid(draft) => assert_eq!(draft.installation_id, Some(nz(12))),
        other => panic!("unexpected draft {other:?}"),
    }
}

#[test]
fn should_pause_when_the_image_build_defers() {
    let host = FakeHost::new(FakeState {
        base_image: false,
        image_result: ImageBuild::Deferred,
        ..FakeState::configured()
    });
    let mut console = ScriptedConsole::lines(&[""]);
    assert_eq!(run(&host, &mut console), FlowExit::Paused);
    assert!(console.said("deferred"));
}

#[test]
fn should_pause_at_the_image_step_when_the_build_is_declined() {
    let host = FakeHost::new(FakeState {
        base_image: false,
        ..FakeState::configured()
    });
    let mut console = ScriptedConsole::lines(&["n"]);
    assert_eq!(run(&host, &mut console), FlowExit::Paused);
    assert_eq!(host.writes(), empty::<String>());
}

#[test]
fn should_retry_the_preflight_and_pause_when_it_is_skipped() {
    let host = FakeHost::new(FakeState {
        service: ServiceState::NeedsActivation { running: false },
        verify_errors: [
            DiscoveryError::Rejected("o/a is public".to_owned()),
            DiscoveryError::Rejected("o/a is public".to_owned()),
        ]
        .into(),
        ..FakeState::configured()
    });
    let mut console = ScriptedConsole::lines(&["", "skip"]);
    assert_eq!(run(&host, &mut console), FlowExit::Paused);
    assert!(console.said("o/a is public"));
    assert_eq!(host.state.borrow().activations, empty::<bool>());
}
