use github_runner::{
    config::Config,
    runtime_state::{IdleStatus, StatusFile, StatusMode, StatusSnapshot},
    setup::{
        repo_selection::{parse_repo_selection, sanitize_hostname_tag},
        state::{
            CredentialState, DraftFile, HostConfigState, ServiceState, SetupDraft, SetupProbe,
            SetupStatus, SetupStep, classify_service, evaluate_setup, parse_nonzero_id,
            parse_yes_no,
        },
    },
    systemd_units::{ServiceStatus, UnitActiveState},
};

use crate::fakes::{app_config, defaults, nz, pat_config, repo};

fn probe() -> SetupProbe {
    SetupProbe {
        missing_prereqs: Vec::new(),
        config: HostConfigState::Missing,
        draft: DraftFile::Missing,
        credential_present: false,
        credential: CredentialState::Missing,
        drift: Vec::new(),
        base_image_present: false,
        service: ServiceState::NeedsActivation { running: false },
    }
}

fn draft(app_id: Option<u64>, installation_id: Option<u64>) -> DraftFile {
    DraftFile::Valid(SetupDraft {
        app_id: app_id.map(nz),
        installation_id: installation_id.map(nz),
        ..SetupDraft::default()
    })
}

#[test]
fn should_pick_the_first_pending_step_before_config_exists() {
    let cases = [
        (probe(), SetupStatus::Pending(SetupStep::AppId)),
        (
            SetupProbe {
                draft: draft(Some(7), None),
                ..probe()
            },
            SetupStatus::Pending(SetupStep::Credential),
        ),
        (
            SetupProbe {
                draft: draft(Some(7), None),
                credential: CredentialState::Invalid("bad".to_owned()),
                ..probe()
            },
            SetupStatus::Pending(SetupStep::Credential),
        ),
        (
            SetupProbe {
                draft: draft(Some(7), None),
                credential: CredentialState::Valid,
                ..probe()
            },
            SetupStatus::Pending(SetupStep::InstallationId),
        ),
        (
            SetupProbe {
                draft: draft(Some(7), Some(9)),
                credential: CredentialState::Valid,
                ..probe()
            },
            SetupStatus::Pending(SetupStep::Config),
        ),
    ];
    for (input, expected) in cases {
        assert_eq!(evaluate_setup(&input), expected, "{input:?}");
    }
}

#[test]
fn should_rank_errors_before_pending_steps() {
    let missing = SetupProbe {
        missing_prereqs: vec!["kvm".to_owned()],
        config: HostConfigState::Invalid("x".to_owned()),
        ..probe()
    };
    assert_eq!(
        evaluate_setup(&missing),
        SetupStatus::PrereqsMissing(vec!["kvm".to_owned()])
    );
    let corrupt = SetupProbe {
        config: HostConfigState::Invalid("x".to_owned()),
        draft: DraftFile::Corrupt("y".to_owned()),
        ..probe()
    };
    assert_eq!(
        evaluate_setup(&corrupt),
        SetupStatus::CorruptConfig("x".to_owned())
    );
    let valid_config_ignores_draft = SetupProbe {
        config: HostConfigState::Valid(app_config(7, 9)),
        draft: DraftFile::Corrupt("y".to_owned()),
        credential: CredentialState::Valid,
        base_image_present: true,
        service: ServiceState::Healthy,
        ..probe()
    };
    assert_eq!(
        evaluate_setup(&valid_config_ignores_draft),
        SetupStatus::Complete
    );
    let draft_only = SetupProbe {
        draft: DraftFile::Corrupt("y".to_owned()),
        ..probe()
    };
    assert_eq!(
        evaluate_setup(&draft_only),
        SetupStatus::CorruptDraft("y".to_owned())
    );
}

#[test]
fn should_distinguish_app_and_pat_hosts_with_a_bad_credential() {
    let app = SetupProbe {
        config: HostConfigState::Valid(app_config(7, 9)),
        credential: CredentialState::Invalid("bad".to_owned()),
        ..probe()
    };
    assert_eq!(
        evaluate_setup(&app),
        SetupStatus::Pending(SetupStep::Credential)
    );
    let pat = SetupProbe {
        config: HostConfigState::Valid(pat_config()),
        ..app.clone()
    };
    assert_eq!(
        evaluate_setup(&pat),
        SetupStatus::PatCredentialMissing("bad".to_owned())
    );
}

#[test]
fn should_finish_with_the_image_and_the_service() {
    let configured = SetupProbe {
        config: HostConfigState::Valid(app_config(7, 9)),
        credential: CredentialState::Valid,
        ..probe()
    };
    assert_eq!(
        evaluate_setup(&configured),
        SetupStatus::Pending(SetupStep::Image)
    );
    let with_image = SetupProbe {
        base_image_present: true,
        ..configured
    };
    let cases = [
        (ServiceState::Healthy, SetupStatus::Complete),
        (ServiceState::Starting, SetupStatus::Starting),
        (
            ServiceState::Outdated,
            SetupStatus::Pending(SetupStep::Service),
        ),
        (
            ServiceState::NeedsActivation { running: true },
            SetupStatus::Pending(SetupStep::Service),
        ),
        (
            ServiceState::NeedsActivation { running: false },
            SetupStatus::Pending(SetupStep::Service),
        ),
    ];
    for (service, expected) in cases {
        let input = SetupProbe {
            service,
            ..with_image.clone()
        };
        assert_eq!(evaluate_setup(&input), expected, "{service:?}");
    }
}

fn unit(active_state: UnitActiveState, main_pid: u32) -> ServiceStatus {
    ServiceStatus {
        active_state,
        main_pid,
        has_pending_job: false,
    }
}

fn snapshot(pid: u32) -> StatusFile {
    snapshot_in_mode(pid, StatusMode::Active)
}

fn snapshot_in_mode(pid: u32, mode: StatusMode) -> StatusFile {
    StatusFile::Valid(StatusSnapshot {
        format_version: 1,
        pid,
        mode,
        updated_unix_secs: 0,
        base_image_age_warning: false,
        drain_only_signal: true,
        idle: IdleStatus::default(),
        slots: Vec::new(),
    })
}

#[test]
fn should_classify_the_service_from_unit_state_and_status_file() {
    let active = || unit(UnitActiveState::Active, 42);
    assert_eq!(
        classify_service(true, &active(), &snapshot(42), false),
        ServiceState::Healthy
    );
    assert_eq!(
        classify_service(true, &active(), &snapshot(41), false),
        ServiceState::Starting
    );
    assert_eq!(
        classify_service(
            true,
            &active(),
            &snapshot_in_mode(42, StatusMode::Starting),
            false
        ),
        ServiceState::Starting
    );
    assert_eq!(
        classify_service(true, &active(), &StatusFile::Missing, false),
        ServiceState::Starting
    );
    assert_eq!(
        classify_service(
            true,
            &unit(UnitActiveState::Activating, 42),
            &snapshot(42),
            false
        ),
        ServiceState::Starting
    );
    assert_eq!(
        classify_service(false, &active(), &snapshot(42), false),
        ServiceState::NeedsActivation { running: true }
    );
    assert_eq!(
        classify_service(
            true,
            &unit(UnitActiveState::Failed, 0),
            &snapshot(42),
            false
        ),
        ServiceState::NeedsActivation { running: false }
    );
    assert_eq!(
        classify_service(true, &unit(UnitActiveState::Active, 0), &snapshot(0), false),
        ServiceState::NeedsActivation { running: false }
    );
}

#[test]
fn should_classify_a_running_service_with_newer_inputs_as_outdated() {
    for enabled in [true, false] {
        assert_eq!(
            classify_service(
                enabled,
                &unit(UnitActiveState::Active, 42),
                &snapshot(42),
                true
            ),
            ServiceState::Outdated
        );
    }
    assert_eq!(
        classify_service(true, &unit(UnitActiveState::Failed, 0), &snapshot(42), true),
        ServiceState::NeedsActivation { running: false }
    );
}

#[test]
fn should_parse_answers() {
    assert_eq!(parse_nonzero_id(" 6126258 "), Ok(nz(6_126_258)));
    for bad in ["0", "-1", "12a", ""] {
        assert!(parse_nonzero_id(bad).is_err(), "{bad}");
    }
    assert_eq!(parse_yes_no("", true), Some(true));
    assert_eq!(parse_yes_no(" Y ", false), Some(true));
    assert_eq!(parse_yes_no("no", true), Some(false));
    assert_eq!(parse_yes_no("maybe", true), None);
    for name in SetupStep::ALL.map(SetupStep::cli_name) {
        assert_eq!(SetupStep::parse(name).map(SetupStep::cli_name), Some(name));
    }
}

#[test]
fn should_select_repositories_by_number_name_or_all() {
    let found = [repo("o", "a"), repo("o", "b"), repo("o", "c")];
    assert_eq!(parse_repo_selection("", &found).unwrap(), found);
    assert_eq!(parse_repo_selection("ALL", &found).unwrap(), found);
    assert_eq!(
        parse_repo_selection("3, 1,3", &found).unwrap(),
        [repo("o", "c"), repo("o", "a")]
    );
    assert_eq!(
        parse_repo_selection("x/y,X/Y", &[]).unwrap(),
        [repo("x", "y")]
    );
    for bad in ["4", "0", ","] {
        assert!(parse_repo_selection(bad, &found).is_err(), "{bad}");
    }
    assert_eq!(
        parse_repo_selection("noslash", &found),
        Err("'noslash' is not owner/name".to_owned())
    );
    assert!(parse_repo_selection("", &[]).is_err());
}

#[test]
fn should_derive_a_valid_hostname_tag() {
    assert_eq!(sanitize_hostname_tag("arch.lan\n"), "arch");
    assert_eq!(sanitize_hostname_tag("my_box-1"), "my_box-1");
    assert_eq!(sanitize_hostname_tag("..."), "workstation");
    assert_eq!(sanitize_hostname_tag(&"x".repeat(40)).len(), 32);
}

#[test]
fn should_suggest_the_default_installation_only_for_the_default_app() {
    let defaults = defaults();
    assert_eq!(defaults.installation_id_for(nz(7)), Some(nz(9)));
    assert_eq!(defaults.installation_id_for(nz(8)), None);
}

#[test]
fn should_round_trip_a_generated_config_through_toml() {
    let mut config = app_config(7, 9);
    config.repos = vec![repo("o", "a"), repo("o", "b")];
    let encoded = config.to_toml_pretty().unwrap();
    assert_eq!(Config::from_toml(&encoded).unwrap(), config);
    assert!(encoded.contains("credential_name = \"github-auth\""));
    config.repos.clear();
    assert!(config.to_toml_pretty().is_err());
}
