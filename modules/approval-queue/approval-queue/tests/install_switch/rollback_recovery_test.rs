use std::{fs, process::Command};

use crate::harness::{CLIENTS, Install, script};

#[test]
fn should_persist_published_phase_before_moving_rollback_and_leave_malformed_untouched() {
    let install = Install::new();
    fs::rename(install.root.join("bin"), install.root.join("bin.previous")).unwrap();
    let rollback = install.root.join("bin.rollback");
    fs::create_dir(&rollback).unwrap();
    for name in CLIENTS {
        script(&rollback.join(name), "exit 0");
    }
    fs::write(install.root.join("switching"), "publishing yes no\n").unwrap();
    install.run_switch("idle", false);
    assert!(rollback.is_dir());
    assert!(!install.root.join("bin").exists());

    for (initial, expected_marker, expected_reopens) in [
        ("no yes\n", "published no\n", 0),
        ("publishing no yes yes\n", "published yes\n", 1),
    ] {
        let install = Install::new();
        let bin = install.root.join("bin");
        fs::rename(&bin, install.root.join("bin.previous")).unwrap();
        let rollback = install.root.join("bin.rollback");
        fs::create_dir(&rollback).unwrap();
        for name in CLIENTS {
            script(&rollback.join(name), "exit 0");
        }
        fs::write(install.root.join("switching"), initial).unwrap();
        let fake_mv = install.folder.path().join("mv");
        script(
            &fake_mv,
            r#"case "${3:-}" in */bin) exit 1 ;; esac
exec /usr/bin/mv "$@""#,
        );
        install.run_switch("idle", false);
        assert!(rollback.is_dir(), "{initial:?}");
        assert!(!bin.exists(), "{initial:?}");
        assert_eq!(
            fs::read_to_string(install.root.join("switching")).unwrap(),
            expected_marker,
            "{initial:?}"
        );
        fs::remove_file(fake_mv).unwrap();
        install.run_switch("rollback-race", false);
        assert!(bin.is_dir(), "{initial:?}");
        assert!(!rollback.exists(), "{initial:?}");
        assert_eq!(
            fs::read_to_string(install.root.join("switching")).unwrap(),
            expected_marker,
            "{initial:?}"
        );
        install.run_switch("build-error", false);
        assert!(install.folder.path().join("socket-running").exists());
        assert!(install.folder.path().join("notifier-running").exists());
        assert!(!install.root.join("bin.previous").exists());
        assert!(!install.root.join("switching").exists());
        assert_eq!(
            install.reopen_calls().lines().count(),
            expected_reopens,
            "{initial:?}"
        );
        for name in CLIENTS {
            assert!(Command::new(bin.join(name)).status().unwrap().success());
        }
    }
}

#[test]
fn should_persist_demoted_pre_phase_before_moving_previous_on_recovery() {
    let install = Install::new();
    let bin = install.root.join("bin");
    let previous = install.root.join("bin.previous");
    fs::rename(&bin, &previous).unwrap();
    fs::write(install.root.join("switching"), "publishing no yes no\n").unwrap();
    let fake_mv = install.folder.path().join("mv");
    script(
        &fake_mv,
        r#"case "${3:-}" in */bin) exit 1 ;; esac
exec /usr/bin/mv "$@""#,
    );
    install.run_switch("idle", false);
    assert!(previous.is_dir());
    assert!(!bin.exists());
    assert_eq!(
        fs::read_to_string(install.root.join("switching")).unwrap(),
        "no yes no\n"
    );
    fs::remove_file(fake_mv).unwrap();
    install.run_switch("rollback-race", false);
    assert!(bin.is_dir());
    assert!(!previous.exists());
    assert_eq!(
        fs::read_to_string(install.root.join("switching")).unwrap(),
        "no yes no\n"
    );
    install.run("build-error", false);
    assert!(!install.root.join("switching").exists());
    assert!(!install.folder.path().join("socket-running").exists());
    assert!(install.folder.path().join("notifier-running").exists());
    let calls = install.calls();
    assert!(
        calls.contains("--user stop approval-queue.socket"),
        "{calls}"
    );
    assert!(
        !calls.contains("--user start approval-queue.socket"),
        "{calls}"
    );
}
