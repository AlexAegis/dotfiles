use std::fs;

use crate::harness::{Install, NATIVE_BIN_REL, TERMINAL_BIN_REL};

#[test]
fn should_refuse_pre_build_recovery_without_changing_state_when_launch_lock_is_held() {
    let cases = [
        (
            "row2",
            Some("v2 socket=yes notifier=yes reopen=yes\n"),
            false,
        ),
        (
            "row4",
            Some("v2 socket=yes notifier=yes reopen=yes\n"),
            true,
        ),
        ("older-absent-bin", Some("yes yes no\n"), false),
        ("unmarked-absent-bin", None, false),
    ];
    for (label, marker, with_rollback) in cases {
        let install = Install::new();
        install.set_unit_active("approval-queue.socket", "inactive", "dead");
        install.set_unit_active("approval-queue-notify.service", "inactive", "dead");
        fs::rename(install.root.join("bin"), install.root.join("bin.previous")).unwrap();
        if with_rollback {
            Install::install_native_set(&install.root.join("bin.rollback"));
        }
        if let Some(text) = marker {
            fs::write(install.root.join("switching"), text).unwrap();
        }
        let _lock = install.hold_shared_launch_lock();
        let out = install.run_switch("idle", false);
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(&format!(
                "Queue busy or unavailable: {}",
                install.root.join("launch.lock").display()
            )),
            "{label}: {out:?}"
        );
        assert!(!install.root.join("bin").exists(), "{label}");
        assert!(install.root.join("bin.previous").is_dir(), "{label}");
        assert_eq!(
            install.root.join("bin.rollback").is_dir(),
            with_rollback,
            "{label}"
        );
        if let Some(text) = marker {
            assert_eq!(
                fs::read_to_string(install.root.join("switching")).unwrap(),
                text,
                "{label}"
            );
        }
        assert_eq!(
            install.unit_prop("approval-queue.socket", "active"),
            "inactive",
            "{label}"
        );
        assert_eq!(
            install.unit_prop("approval-queue-notify.service", "active"),
            "inactive",
            "{label}"
        );
        assert_eq!(install.reopen_calls(), "", "{label}");
    }

    let install = Install::new();
    install.set_unit_active("approval-queue.socket", "inactive", "dead");
    install.set_unit_active("approval-queue-notify.service", "inactive", "dead");
    fs::rename(install.root.join("bin"), install.root.join("bin.previous")).unwrap();
    fs::write(
        install.root.join("switching"),
        "v2 socket=yes notifier=yes reopen=yes\n",
    )
    .unwrap();
    fs::create_dir(install.root.join("launch.lock")).unwrap();
    let out = install.run_switch("idle", false);
    assert!(
        String::from_utf8_lossy(&out.stderr).contains(&format!(
            "Queue busy or unavailable: {}",
            install.root.join("launch.lock").display()
        )),
        "open-failure: {out:?}"
    );
    assert!(!install.root.join("bin").exists());
    assert!(install.root.join("bin.previous").is_dir());
    assert!(install.root.join("switching").exists());
    assert_eq!(install.reopen_calls(), "");
}

#[test]
fn should_recover_interruptions_after_each_rename_start_and_discard_with_desktop_reopen() {
    let scenarios = [
        "after-bin-to-previous",
        "after-stage-to-bin",
        "after-start-new-notifier",
        "after-bin-to-rollback",
        "after-previous-to-bin",
        "after-discard-rollback",
    ];
    for scenario in scenarios {
        let install = Install::new();
        install.set_unit_active("approval-queue.socket", "inactive", "dead");
        install.set_unit_active("approval-queue-notify.service", "inactive", "dead");
        match scenario {
            "after-bin-to-previous" => {
                fs::rename(install.root.join("bin"), install.root.join("bin.previous")).unwrap();
            }
            "after-stage-to-bin" => {
                fs::rename(install.root.join("bin"), install.root.join("bin.previous")).unwrap();
                Install::install_native_set(&install.root.join("bin"));
            }
            "after-start-new-notifier" => {
                fs::rename(install.root.join("bin"), install.root.join("bin.previous")).unwrap();
                Install::install_native_set(&install.root.join("bin"));
                install.set_unit_active("approval-queue.socket", "active", "listening");
                install.set_unit_active("approval-queue-notify.service", "active", "running");
            }
            "after-bin-to-rollback" => {
                fs::rename(install.root.join("bin"), install.root.join("bin.previous")).unwrap();
                Install::install_native_set(&install.root.join("bin.rollback"));
            }
            "after-previous-to-bin" => {
                Install::install_native_set(&install.root.join("bin.rollback"));
            }
            "after-discard-rollback" => {}
            _ => unreachable!(),
        }
        fs::write(
            install.root.join("switching"),
            "v2 socket=yes notifier=yes reopen=yes\n",
        )
        .unwrap();
        let out = install.run_switch("idle", false);
        assert!(
            String::from_utf8_lossy(&out.stderr)
                .contains("Restored prior approval-queue state after interrupted or failed switch"),
            "{scenario}: {out:?}"
        );
        install.assert_terminal_installed(scenario);
        assert!(!install.root.join("bin.previous").exists(), "{scenario}");
        assert!(!install.root.join("bin.rollback").exists(), "{scenario}");
        assert!(!install.root.join("switching").exists(), "{scenario}");
        assert_eq!(
            install.unit_prop("approval-queue.socket", "active"),
            "active",
            "{scenario}"
        );
        assert_eq!(
            install.unit_prop("approval-queue-notify.service", "active"),
            "active",
            "{scenario}"
        );
        let reopen = install.reopen_calls();
        assert_eq!(reopen.lines().count(), 1, "{scenario}: {reopen}");
        assert!(reopen.contains("sw=clear lk=free"), "{scenario}: {reopen}");
        assert!(reopen.contains("--desktop"), "{scenario}: {reopen}");
        assert!(!reopen.contains("--native"), "{scenario}: {reopen}");
    }
}

#[test]
fn should_recover_busy_and_idle_when_request_arrives_between_check_and_socket_stop() {
    let install = Install::new();
    install.mark_file("inject-request-on-stop");
    install.run_switch("notifier-exec-fail", false);
    install.assert_native_installed("inline row4 busy restores new set");
    assert!(install.root.join("bin.previous").is_dir());
    assert!(!install.root.join("bin.rollback").exists());
    assert!(install.root.join("switching").exists());
    assert_eq!(
        install.unit_prop("approval-queue.socket", "active"),
        "active"
    );
    assert_eq!(
        install.unit_prop("approval-queue.socket", "sub"),
        "listening"
    );
    assert!(
        install
            .calls()
            .contains("--user start approval-queue-notify.service")
    );

    let install = Install::new();
    install.set_unit_active("approval-queue.socket", "inactive", "dead");
    install.set_unit_active("approval-queue-notify.service", "inactive", "dead");
    fs::rename(install.root.join("bin"), install.root.join("bin.previous")).unwrap();
    Install::install_native_set(&install.root.join("bin.rollback"));
    fs::write(
        install.root.join("switching"),
        "v2 socket=yes notifier=yes reopen=yes\n",
    )
    .unwrap();
    install.mark_file("prompt-active");
    install.run_switch("idle", false);
    install.assert_native_installed("row4 interrupted busy puts new set back");
    assert!(install.root.join("bin.previous").is_dir());
    assert!(!install.root.join("bin.rollback").exists());
    assert_eq!(
        fs::read_to_string(install.root.join("switching")).unwrap(),
        "v2 socket=yes notifier=yes reopen=no\n"
    );
    assert_eq!(
        install.unit_prop("approval-queue.socket", "active"),
        "active"
    );
    assert_eq!(
        install.unit_prop("approval-queue-notify.service", "active"),
        "active"
    );
    assert_eq!(install.reopen_calls().lines().count(), 1);
    assert!(install.reopen_calls().contains("--desktop"));

    let install = Install::new();
    install.set_unit_active("approval-queue.socket", "inactive", "dead");
    install.set_unit_active("approval-queue-notify.service", "inactive", "dead");
    fs::rename(install.root.join("bin"), install.root.join("bin.previous")).unwrap();
    Install::install_native_set(&install.root.join("bin.rollback"));
    fs::write(
        install.root.join("switching"),
        "v2 socket=yes notifier=yes reopen=no\n",
    )
    .unwrap();
    install.mark_file("prompt-active");
    install.mark_file("seen-start-once");
    install.mark_file("resume-start-fail");
    let out = install.run_switch("idle", false);
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("Failed to resume"),
        "{:?}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(install.root.join("bin").join(NATIVE_BIN_REL).is_file());
    assert!(
        install
            .root
            .join("bin.previous")
            .join(TERMINAL_BIN_REL)
            .is_file()
    );
    assert!(install.root.join("switching").exists());

    fs::remove_file(install.folder.path().join("prompt-active")).unwrap();
    fs::remove_file(install.folder.path().join("resume-start-fail")).unwrap();
    install.run_switch("idle", false);
    install.assert_terminal_installed("idle recovery after request finishes");
    assert!(!install.root.join("bin.previous").exists());
    assert!(!install.root.join("switching").exists());
}
