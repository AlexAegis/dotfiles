use std::fs;

use crate::harness::{Install, TERMINAL_BIN_REL, hold_window_if_child, spawn_held_window};

#[test]
fn should_roll_back_on_socket_exec_restart_midcheck_and_missing_property_failures() {
    if hold_window_if_child() {
        return;
    }
    let test_name = "startup_test::should_roll_back_on_socket_exec_restart_midcheck_and_missing_property_failures";
    for (label, case, marker, content) in [
        ("socket-start-fail", "socket-start-fail", None, ""),
        ("notifier-exec-fail", "notifier-exec-fail", None, ""),
        (
            "already-restarting",
            "idle",
            Some("notifier-already-restarting"),
            "",
        ),
        (
            "nrestarts-one-before-first-check",
            "idle",
            Some("notifier-restarted-before-check"),
            "",
        ),
        (
            "crash-between-checks-pending",
            "idle",
            Some("crash-between-checks"),
            "pending",
        ),
        (
            "crash-between-checks-replaced",
            "idle",
            Some("crash-between-checks"),
            "replaced",
        ),
        (
            "crash-between-checks-replaced-zero",
            "idle",
            Some("crash-between-checks"),
            "replaced-zero",
        ),
        ("missing-prop", "idle", Some("missing-prop"), ""),
        ("show-error", "show-error", None, ""),
        (
            "socket-failed-between-checks",
            "idle",
            Some("socket-fail-between-checks"),
            "failed",
        ),
        (
            "socket-not-listening-between-checks",
            "idle",
            Some("socket-fail-between-checks"),
            "dead",
        ),
    ] {
        let install = Install::new();
        if let Some(name) = marker {
            install.write_file(name, content);
        }
        let executable = install.root.join("bin").join(TERMINAL_BIN_REL);
        let mut window = spawn_held_window(&executable, test_name, false);
        install.run_switch(case, false);
        assert!(!window.wait().unwrap().success(), "{label}");
        assert!(
            install.folder.path().join("sd/type-exec-loaded").exists(),
            "{label}: daemon-reload must load Type=exec"
        );
        install.assert_terminal_installed(label);
        assert!(!install.root.join("bin.previous").exists(), "{label}");
        assert!(!install.root.join("bin.rollback").exists(), "{label}");
        assert!(!install.root.join("switching").exists(), "{label}");
        assert_eq!(
            install.unit_prop("approval-queue.socket", "active"),
            "active",
            "{label}"
        );
        assert_eq!(
            install.unit_prop("approval-queue-notify.service", "active"),
            "active",
            "{label}"
        );
        assert_eq!(
            install.unit_prop("approval-queue-notify.service", "restarts"),
            "0",
            "{label}"
        );
        let reopen = install.reopen_calls();
        assert_eq!(reopen.lines().count(), 1, "{label}: {reopen}");
        assert!(reopen.contains("sw=clear lk=free"), "{label}: {reopen}");
        assert!(reopen.contains("--desktop"), "{label}: {reopen}");
        assert!(!reopen.contains("--native"), "{label}: {reopen}");
    }

    let install = Install::new();
    install.mark_file("non-graphical");
    install.write_file("socket-fail-between-checks", "failed");
    install.run_switch("idle", false);
    install.assert_terminal_installed("non-graphical socket failure at check 2");
    assert!(!install.root.join("switching").exists());
}

#[test]
fn should_restore_all_four_unit_state_combinations_with_wants_and_repeat_recovery() {
    for (want_sock, want_notif) in [("no", "no"), ("yes", "no"), ("no", "yes"), ("yes", "yes")] {
        let install = Install::new();
        install.set_unit_active(
            "approval-queue.socket",
            if want_sock == "yes" {
                "active"
            } else {
                "inactive"
            },
            if want_sock == "yes" {
                "listening"
            } else {
                "dead"
            },
        );
        install.set_unit_active(
            "approval-queue-notify.service",
            if want_notif == "yes" {
                "active"
            } else {
                "inactive"
            },
            if want_notif == "yes" {
                "running"
            } else {
                "dead"
            },
        );
        install.run("notifier-exec-fail", false);
        assert_eq!(
            install.unit_prop("approval-queue.socket", "active"),
            if want_sock == "yes" {
                "active"
            } else {
                "inactive"
            },
            "({want_sock},{want_notif})"
        );
        assert_eq!(
            install.unit_prop("approval-queue-notify.service", "active"),
            if want_notif == "yes" {
                "active"
            } else {
                "inactive"
            },
            "({want_sock},{want_notif})"
        );

        let marker = format!("v2 socket={want_sock} notifier={want_notif} reopen=no\n");
        fs::write(install.root.join("switching"), &marker).unwrap();
        install.run_switch("idle", false);
        assert!(!install.root.join("switching").exists());
        assert_eq!(
            install.unit_prop("approval-queue.socket", "active"),
            if want_sock == "yes" {
                "active"
            } else {
                "inactive"
            },
            "repeat ({want_sock},{want_notif})"
        );
        assert_eq!(
            install.unit_prop("approval-queue-notify.service", "active"),
            if want_notif == "yes" {
                "active"
            } else {
                "inactive"
            },
            "repeat ({want_sock},{want_notif})"
        );
    }
}

#[test]
fn should_reset_stopped_or_unloaded_socket_before_restoring_notifier_with_wants() {
    for loaded in ["yes", "no"] {
        let install = Install::new();
        install.set_unit_active("approval-queue.socket", "inactive", "dead");
        install.set_unit_prop("approval-queue.socket", "loaded", loaded);
        if loaded == "yes" {
            install.set_unit_prop("approval-queue.socket", "startlimit", "yes");
        }
        install.set_unit_active("approval-queue-notify.service", "inactive", "dead");
        fs::write(
            install.root.join("switching"),
            "v2 socket=no notifier=yes reopen=no\n",
        )
        .unwrap();
        install.run_switch("idle", false);
        assert!(!install.root.join("switching").exists(), "loaded={loaded}");
        assert_eq!(
            install.unit_prop("approval-queue.socket", "active"),
            "inactive",
            "loaded={loaded}"
        );
        assert_eq!(
            install.unit_prop("approval-queue-notify.service", "active"),
            "active",
            "loaded={loaded}"
        );
        let calls = install.calls();
        if loaded == "yes" {
            let reset = calls
                .find("--user reset-failed approval-queue.socket")
                .expect("loaded stopped socket must be reset before notifier start");
            let start = calls
                .find("--user start approval-queue-notify.service")
                .unwrap();
            let stop = calls.rfind("--user stop approval-queue.socket").unwrap();
            assert!(reset < start && start < stop, "{calls}");
        } else {
            assert!(
                !calls.contains("--user reset-failed approval-queue.socket"),
                "{calls}"
            );
            let start = calls
                .find("--user start approval-queue-notify.service")
                .unwrap();
            let stop = calls.rfind("--user stop approval-queue.socket").unwrap();
            assert!(start < stop, "{calls}");
        }
    }
}

#[test]
fn should_clear_notifier_counters_handle_unload_race_and_recover_on_reset_or_listing_failure() {
    let install = Install::new();
    install.set_unit_active("approval-queue-notify.service", "inactive", "dead");
    install.set_unit_prop("approval-queue-notify.service", "startlimit", "yes");
    install.run("idle", true);
    assert_eq!(
        install.unit_prop("approval-queue-notify.service", "restarts"),
        "0"
    );

    let install = Install::new();
    install.set_unit_active("approval-queue-notify.service", "inactive", "dead");
    install.set_unit_prop("approval-queue-notify.service", "loaded", "no");
    install.run("idle", true);

    let install = Install::new();
    install.set_unit_active("approval-queue-notify.service", "inactive", "dead");
    install.write_file("unload-before-reset", "approval-queue-notify.service\n");
    install.run("idle", true);

    let install = Install::new();
    install.mark_file("non-graphical");
    install.set_unit_active("approval-queue-notify.service", "inactive", "dead");
    install.run("idle", true);
    let calls = install.calls();
    assert!(
        !calls.contains(
            "list-units --all --plain --no-legend --no-pager approval-queue-notify.service"
        )
    );
    assert!(!calls.contains("reset-failed approval-queue-notify.service"));
    assert!(!calls.contains("start approval-queue-notify.service"));

    for fail_file in ["list-all-fail", "reset-fail"] {
        let install = Install::new();
        install.set_unit_active("approval-queue-notify.service", "inactive", "dead");
        install.write_file(fail_file, "approval-queue-notify.service\n");
        install.run_switch("idle", false);
        install.assert_terminal_installed(fail_file);
        assert!(!install.root.join("switching").exists(), "{fail_file}");
        assert_eq!(
            install.unit_prop("approval-queue-notify.service", "active"),
            "inactive",
            "{fail_file}"
        );
    }
}
