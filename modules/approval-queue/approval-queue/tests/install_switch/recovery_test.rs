use std::{
    fs::{self, File},
    process::Command,
};

use crate::harness::{CLIENTS, Install, hold_window_if_child, script, spawn_held_window};

#[test]
fn should_distinguish_an_inactive_unit_from_an_unavailable_status_check() {
    let install = Install::new();
    install.run("status-error", false);
    assert!(!install.calls().contains(" stop "));
    install.run("inactive", true);
}

#[test]
fn should_keep_the_new_writers_if_a_service_started_before_notifier_failure() {
    if hold_window_if_child() {
        return;
    }
    let install = Install::new();
    let executable = install.root.join("bin/aegis_command_center");
    let mut window = spawn_held_window(
        &executable,
        "recovery_test::should_keep_the_new_writers_if_a_service_started_before_notifier_failure",
        false,
    );
    install.run_switch("rollback-race", false);
    let _ = window.wait();
    for name in CLIENTS {
        let current = install.root.join("bin").join(name);
        assert!(Command::new(current).status().unwrap().success());
        assert!(install.root.join("bin.previous").join(name).is_file());
    }
    assert_eq!(
        fs::read_to_string(install.root.join("switching")).unwrap(),
        "published no\n"
    );
    assert_eq!(install.reopen_calls().lines().count(), 1);
    install.run("idle", true);
    assert_eq!(install.reopen_calls().lines().count(), 1);
}

#[test]
fn should_restore_only_previously_active_units_after_a_failed_stop_or_interruption() {
    let install = Install::new();
    let marker = install.root.join("switching");
    install.run("failed-stop", false);
    assert!(!marker.exists());
    install.run("build-error", false);
    fs::write(&marker, "no yes\n").unwrap();
    install.run("build-error", false);
    assert!(!marker.exists());
    let calls = install.calls();
    assert_eq!(
        calls
            .lines()
            .filter(|line| line.contains(" start "))
            .collect::<Vec<_>>(),
        ["--user start approval-queue-notify.service"]
    );
    assert!(calls.contains("--user stop approval-queue.socket"));
    assert!(!install.folder.path().join("socket-running").exists());
    assert!(install.folder.path().join("notifier-running").exists());
}

#[test]
fn should_undo_wants_socket_activation_on_rollback_when_socket_was_inactive() {
    let install = Install::new();
    install.run("no-socket-yes-notifier", true);

    let install = Install::new();
    let marker = install.root.join("switching");
    fs::write(&marker, "no yes no\n").unwrap();
    install.run("build-error", false);
    assert!(!install.folder.path().join("socket-running").exists());
    assert!(install.folder.path().join("notifier-running").exists());
}

#[test]
fn should_recover_a_displaced_install_before_a_failed_build() {
    let install = Install::new();
    fs::rename(install.root.join("bin"), install.root.join("bin.previous")).unwrap();
    install.run("build-error", false);
}

#[test]
fn should_keep_the_published_set_if_rollback_stopped_before_the_last_busy_check() {
    let install = Install::new();
    let bin = install.root.join("bin");
    fs::rename(&bin, install.root.join("bin.previous")).unwrap();
    let pending = install.root.join("bin.rollback");
    fs::create_dir(&pending).unwrap();
    for name in CLIENTS {
        script(&pending.join(name), "exit 0");
    }
    fs::write(install.root.join("switching"), "").unwrap();
    install.run_switch("busy-stuck", false);
    for name in CLIENTS {
        assert!(Command::new(bin.join(name)).status().unwrap().success());
    }
    assert!(!pending.exists());
}

#[test]
fn should_not_start_a_missing_program_after_an_interrupted_first_install() {
    let install = Install::new();
    fs::rename(install.root.join("bin"), install.root.join("unused")).unwrap();
    fs::write(install.root.join("switching"), "").unwrap();
    install.run("idle", true);
    let calls = install.calls();
    assert!(calls.find(" stop ").unwrap() < calls.find(" start ").unwrap());
}

#[test]
fn should_keep_prior_unit_state_when_recovery_cleanup_fails() {
    let install = Install::new();
    let marker = install.root.join("switching");
    let previous = install.root.join("bin.previous");
    fs::create_dir(&previous).unwrap();
    fs::write(&marker, "no no\n").unwrap();
    let fake_mv = install.folder.path().join("mv");
    script(
        &fake_mv,
        r#"case "${3:-}" in */recovered) exit 1 ;; esac
exec /usr/bin/mv "$@""#,
    );
    install.run_switch("idle", false);
    assert!(marker.exists());
    assert!(previous.exists());
    fs::remove_file(fake_mv).unwrap();
    install.run("build-error", false);
    assert!(!marker.exists());
    assert!(!previous.exists());
    assert!(!install.calls().contains(" start "));
}

#[test]
fn should_reopen_recovered_window_once_on_idle_and_on_build_error() {
    let install = Install::new();
    fs::write(install.root.join("switching"), "yes yes yes\n").unwrap();
    install.run("idle", true);
    assert!(!install.root.join("switching").exists());
    assert_eq!(install.reopen_calls().lines().count(), 1);

    let install = Install::new();
    fs::write(install.root.join("switching"), "yes yes yes\n").unwrap();
    install.run("build-error", false);
    assert!(!install.root.join("switching").exists());
    assert_eq!(install.reopen_calls().lines().count(), 1);
}

#[test]
fn should_start_published_new_set_and_reopen_window_on_post_publish_recovery() {
    let install = Install::new();
    let bin = install.root.join("bin");
    fs::rename(&bin, install.root.join("bin.previous")).unwrap();
    fs::create_dir(&bin).unwrap();
    for name in CLIENTS {
        script(&bin.join(name), "exit 0");
    }
    fs::write(install.root.join("switching"), "published yes\n").unwrap();
    install.run_switch("build-error", false);
    assert!(!install.root.join("switching").exists());
    assert!(install.folder.path().join("socket-running").exists());
    assert_eq!(install.reopen_calls().lines().count(), 1);
    for name in CLIENTS {
        assert!(Command::new(bin.join(name)).status().unwrap().success());
    }
}

#[test]
fn should_reject_malformed_switching_markers() {
    for bad in [
        "yes no bad\n",
        "yes no \n",
        " yes no\n",
        "yes  no\n",
        "yes no\nbogus",
        "yes no yes extra\n",
        "published maybe\n",
        "publishing yes no\n",
        "publishing yes no bad\n",
        "publishing yes no yes extra\n",
    ] {
        let install = Install::new();
        fs::write(install.root.join("switching"), bad).unwrap();
        install.run_switch("idle", false);
        assert!(install.root.join("switching").exists(), "{bad:?}");
    }
    let install = Install::new();
    fs::rename(install.root.join("bin"), install.root.join("bin.previous")).unwrap();
    fs::write(install.root.join("switching"), "publishing yes no\n").unwrap();
    install.run_switch("idle", false);
    assert!(install.root.join("bin.previous").is_dir());
    assert!(!install.root.join("bin").exists());
}

#[test]
fn should_reopen_window_even_when_old_backup_move_fails() {
    let install = Install::new();
    fs::write(install.root.join("switching"), "yes yes yes\n").unwrap();
    let fake_mv = install.folder.path().join("mv");
    script(
        &fake_mv,
        r#"case "${3:-}" in */old) exit 1 ;; esac
exec /usr/bin/mv "$@""#,
    );
    install.run_switch("idle", false);
    assert_eq!(install.reopen_calls().lines().count(), 1);
    assert!(!install.root.join("switching").exists());
}

#[test]
fn should_recover_publishing_marker_across_publish_and_rollback_failures() {
    if hold_window_if_child() {
        return;
    }
    let install = Install::new();
    let bin = install.root.join("bin");
    fs::rename(&bin, install.root.join("bin.previous")).unwrap();
    fs::create_dir(&bin).unwrap();
    for name in CLIENTS {
        script(&bin.join(name), "exit 0");
    }
    fs::write(install.root.join("switching"), "publishing no yes yes\n").unwrap();
    install.run_switch("build-error", false);
    assert!(!install.root.join("switching").exists());
    assert!(!install.root.join("bin.previous").exists());
    assert!(install.folder.path().join("socket-running").exists());
    assert!(install.folder.path().join("notifier-running").exists());
    assert!(
        !install
            .calls()
            .contains("--user stop approval-queue.socket")
    );
    assert_eq!(install.reopen_calls().lines().count(), 1);

    let install = Install::new();
    let bin = install.root.join("bin");
    for name in CLIENTS {
        script(&bin.join(name), "exit 0");
    }
    fs::write(install.root.join("switching"), "publishing no no no\n").unwrap();
    install.run_switch("build-error", false);
    assert!(install.folder.path().join("socket-running").exists());
    assert!(install.folder.path().join("notifier-running").exists());
    assert_eq!(install.reopen_calls(), "");

    let install = Install::new();
    fs::rename(install.root.join("bin"), install.root.join("bin.previous")).unwrap();
    fs::write(install.root.join("switching"), "publishing no no no\n").unwrap();
    install.run("build-error", false);
    assert!(!install.calls().contains(" start "));

    let install = Install::new();
    let executable = install.root.join("bin/aegis_command_center");
    let mut window = spawn_held_window(
        &executable,
        "recovery_test::should_recover_publishing_marker_across_publish_and_rollback_failures",
        false,
    );
    install.run_switch("rollback-stop-fail", false);
    let _ = window.wait();
    assert!(install.folder.path().join("socket-running").exists());
    assert_eq!(
        fs::read_to_string(install.root.join("switching")).unwrap(),
        "published no\n"
    );
    assert_eq!(install.reopen_calls().lines().count(), 1);
    install.run_switch("build-error", false);
    assert!(install.folder.path().join("socket-running").exists());
    assert!(install.folder.path().join("notifier-running").exists());
    assert_eq!(install.reopen_calls().lines().count(), 1);

    let install = Install::new();
    let executable = install.root.join("bin/aegis_command_center");
    let mut window = spawn_held_window(
        &executable,
        "recovery_test::should_recover_publishing_marker_across_publish_and_rollback_failures",
        false,
    );
    let fake_mv = install.folder.path().join("mv");
    script(
        &fake_mv,
        r#"case "${3:-}" in */bin.rollback) exit 1 ;; esac
exec /usr/bin/mv "$@""#,
    );
    install.run_switch("startup-error", false);
    let _ = window.wait();
    assert_eq!(
        fs::read_to_string(install.root.join("switching")).unwrap(),
        "published no\n"
    );
    assert_eq!(install.reopen_calls().lines().count(), 1);
    fs::remove_file(fake_mv).unwrap();
    install.run_switch("build-error", false);
    assert!(install.folder.path().join("socket-running").exists());
    assert!(install.folder.path().join("notifier-running").exists());
    assert_eq!(install.reopen_calls().lines().count(), 1);
}

#[test]
fn should_refuse_concurrent_install_while_lock_is_held() {
    let install = Install::new();
    let lock = File::create(install.root.join("install.lock")).unwrap();
    lock.lock().unwrap();
    install.run("idle", false);
    drop(lock);
    install.run("idle", true);
}

#[test]
fn should_clean_up_staging_directory_on_repeated_sighup() {
    let install = Install::new();
    let marker = install.folder.path().join("pid");
    let rm_started = install.folder.path().join("rm-started");
    script(
        &install.folder.path().join("cargo"),
        &format!("printf '%s\\n' \"$$\" > {}\nsleep 1\n", marker.display()),
    );
    script(
        &install.folder.path().join("rm"),
        &format!(
            "case \"$*\" in *.install.*) : > {}; sleep 1 ;; esac\nexec /usr/bin/rm \"$@\"",
            rm_started.display()
        ),
    );
    let path = install.folder.path();
    let mut child = Command::new("sh")
        .current_dir(
            std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .parent()
                .unwrap(),
        )
        .arg("./3.user.systemctl.sh")
        .env("TEST_ROOT", path)
        .env("PATH", format!("{}:/usr/bin:/bin", path.display()))
        .env("XDG_DATA_HOME", path.join("data"))
        .env("XDG_CACHE_HOME", path.join("cache"))
        .env("XDG_RUNTIME_DIR", path.join("run"))
        .env("CASE", "idle")
        .spawn()
        .unwrap();
    for _ in 0..100 {
        if marker.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(marker.exists());
    let pid = child.id().to_string();
    let _ = Command::new("/usr/bin/kill").args(["-HUP", &pid]).status();
    for _ in 0..100 {
        if rm_started.exists() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    assert!(rm_started.exists());
    let _ = Command::new("/usr/bin/kill").args(["-HUP", &pid]).status();
    assert!(!child.wait().unwrap().success());
    let leftover = fs::read_dir(&install.root)
        .unwrap()
        .filter_map(Result::ok)
        .any(|entry| {
            entry
                .file_name()
                .to_str()
                .is_some_and(|name| name.starts_with(".install."))
        });
    assert!(!leftover);
}
