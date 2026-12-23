use std::{
    fs::{self, File},
    os::unix::fs::PermissionsExt,
    process::Command,
};

use crate::harness::{
    Install, TERMINAL_BIN_REL, hold_window_if_child, script, spawn_held_window,
    spawn_held_window_unlocked, spawn_launched_window,
};

#[test]
fn should_distinguish_an_inactive_unit_from_an_unavailable_status_check() {
    let install = Install::new();
    install.run("status-error", false);
    assert!(!install.calls().contains(" stop "));
    install.set_unit_active("approval-queue.socket", "inactive", "dead");
    install.set_unit_active("approval-queue-notify.service", "inactive", "dead");
    install.run("idle", true);
}

#[test]
fn should_recover_marked_row1_and_row5_without_launch_lock_or_duplicate_reopen() {
    if hold_window_if_child() {
        return;
    }
    let test_name = "recovery_test::should_recover_marked_row1_and_row5_without_launch_lock_or_duplicate_reopen";

    let install = Install::new();
    install.set_unit_active("approval-queue.socket", "inactive", "dead");
    install.set_unit_active("approval-queue-notify.service", "inactive", "dead");
    let _lock = install.hold_shared_launch_lock();
    let executable = install.root.join("bin").join(TERMINAL_BIN_REL);
    let mut window = spawn_held_window(&executable, test_name, false);
    fs::write(
        install.root.join("switching"),
        "v2 socket=yes notifier=yes reopen=yes\n",
    )
    .unwrap();
    install.run_switch("idle", false);
    assert!(window.try_wait().unwrap().is_none());
    window.kill().unwrap();
    window.wait().unwrap();
    assert!(!install.root.join("switching").exists());
    assert_eq!(install.reopen_calls(), "");
    assert_eq!(
        install.unit_prop("approval-queue.socket", "active"),
        "active"
    );
    assert_eq!(
        install.unit_prop("approval-queue-notify.service", "active"),
        "active"
    );
    install.assert_terminal_installed("row1 with window must not upgrade");

    let install = Install::new();
    install.set_unit_active("approval-queue.socket", "inactive", "dead");
    install.set_unit_active("approval-queue-notify.service", "inactive", "dead");
    let _lock = install.hold_shared_launch_lock();
    fs::write(
        install.root.join("switching"),
        "v2 socket=yes notifier=yes reopen=yes\n",
    )
    .unwrap();
    install.run_switch("idle", false);
    assert!(!install.root.join("switching").exists());
    assert_eq!(install.reopen_calls().lines().count(), 1);
    assert!(install.reopen_calls().contains("--desktop"));
    install.assert_terminal_installed("row1 without window must not upgrade");

    let install = Install::new();
    install.set_unit_active("approval-queue.socket", "inactive", "dead");
    install.set_unit_active("approval-queue-notify.service", "inactive", "dead");
    Install::install_native_set(&install.root.join("bin.rollback"));
    let _lock = install.hold_shared_launch_lock();
    let executable = install.root.join("bin").join(TERMINAL_BIN_REL);
    let mut window = spawn_held_window(&executable, test_name, false);
    fs::write(
        install.root.join("switching"),
        "v2 socket=yes notifier=yes reopen=yes\n",
    )
    .unwrap();
    install.run_switch("idle", false);
    assert!(window.try_wait().unwrap().is_none());
    window.kill().unwrap();
    window.wait().unwrap();
    assert!(!install.root.join("bin.rollback").exists());
    assert!(!install.root.join("switching").exists());
    assert_eq!(install.reopen_calls(), "");
    assert_eq!(
        install.unit_prop("approval-queue.socket", "active"),
        "active"
    );
    assert_eq!(
        install.unit_prop("approval-queue-notify.service", "active"),
        "active"
    );
    install.assert_terminal_installed("row5 must not upgrade");

    let install = Install::new();
    Install::install_native_set(&install.root.join("bin.rollback"));
    let rb_proc = install.root.join("bin.rollback/approval-queue-notify");
    let mut running_rb = spawn_held_window(&rb_proc, test_name, false);
    fs::write(
        install.root.join("switching"),
        "v2 socket=yes notifier=yes reopen=no\n",
    )
    .unwrap();
    let result = std::panic::catch_unwind(|| install.run_switch("idle", false));
    assert!(running_rb.try_wait().unwrap().is_none());
    running_rb.kill().unwrap();
    running_rb.wait().unwrap();
    result.unwrap();
    assert!(install.root.join("bin.rollback").is_dir());
    assert!(install.root.join("switching").exists());
}

#[test]
fn should_dispose_leftover_backup_and_recover_older_marker_with_bin_present_while_window_runs() {
    if hold_window_if_child() {
        return;
    }
    let test_name = "recovery_test::should_dispose_leftover_backup_and_recover_older_marker_with_bin_present_while_window_runs";

    for backup in ["bin.previous", "bin.rollback"] {
        let install = Install::new();
        Install::install_terminal_set(&install.root.join(backup));
        let mut window = spawn_launched_window(&install, &["--terminal"], test_name, false);
        install.run_switch("idle", true);
        assert!(!window.wait().unwrap().success(), "{backup}");
        assert!(!install.root.join(backup).exists(), "{backup}");
        install.assert_native_installed(backup);
        assert!(install.reopen_calls().contains("--native"), "{backup}");

        let install = Install::new();
        Install::install_terminal_set(&install.root.join(backup));
        let mut window = spawn_launched_window(&install, &["--terminal"], test_name, false);
        let backup_proc = install.root.join(backup).join("approval-queue-notify");
        let mut live_backup = spawn_held_window_unlocked(&backup_proc, test_name, false);
        let result = std::panic::catch_unwind(|| install.run_switch("idle", false));
        assert!(live_backup.try_wait().unwrap().is_none(), "{backup}");
        assert!(window.try_wait().unwrap().is_none(), "{backup}");
        live_backup.kill().unwrap();
        live_backup.wait().unwrap();
        window.kill().unwrap();
        window.wait().unwrap();
        result.unwrap();
        assert!(install.root.join(backup).is_dir(), "{backup}");
        install.assert_terminal_installed(backup);
    }

    let install = Install::new();
    install.set_unit_active("approval-queue.socket", "inactive", "dead");
    install.set_unit_active("approval-queue-notify.service", "inactive", "dead");
    Install::install_terminal_set(&install.root.join("bin.previous"));
    fs::write(install.root.join("switching"), "yes yes no\n").unwrap();
    let mut window = spawn_launched_window(&install, &["--terminal"], test_name, false);
    install.run_switch("idle", true);
    assert!(!window.wait().unwrap().success());
    assert!(!install.root.join("bin.previous").exists());
    assert!(!install.root.join("switching").exists());
    install.assert_native_installed("older marker with bin present");
    assert!(install.reopen_calls().contains("--native"));

    let install = Install::new();
    install.set_unit_active("approval-queue.socket", "inactive", "dead");
    install.set_unit_active("approval-queue-notify.service", "inactive", "dead");
    Install::install_terminal_set(&install.root.join("bin.previous"));
    fs::write(install.root.join("switching"), "yes yes no\n").unwrap();
    let mut window = spawn_launched_window(&install, &["--terminal"], test_name, false);
    let prev_proc = install.root.join("bin.previous/approval-queue-notify");
    let mut live_prev = spawn_held_window_unlocked(&prev_proc, test_name, false);
    let result = std::panic::catch_unwind(|| install.run_switch("idle", false));
    assert!(live_prev.try_wait().unwrap().is_none());
    assert!(window.try_wait().unwrap().is_none());
    live_prev.kill().unwrap();
    live_prev.wait().unwrap();
    window.kill().unwrap();
    window.wait().unwrap();
    result.unwrap();
    assert!(install.root.join("bin.previous").is_dir());
    assert!(install.root.join("switching").exists());
}

#[test]
fn should_recover_displaced_and_interrupted_first_install_and_keep_state_on_cleanup_failure() {
    let install = Install::new();
    fs::rename(install.root.join("bin"), install.root.join("bin.previous")).unwrap();
    install.run("build-error", false);

    let install = Install::new();
    fs::rename(install.root.join("bin"), install.root.join("unused")).unwrap();
    fs::write(install.root.join("switching"), "").unwrap();
    install.run("idle", true);
    let calls = install.calls();
    assert!(calls.find(" stop ").unwrap() < calls.find(" start ").unwrap());

    let install = Install::new();
    let marker = install.root.join("switching");
    let previous = install.root.join("bin.previous");
    fs::create_dir(&previous).unwrap();
    install.set_unit_active("approval-queue.socket", "inactive", "dead");
    install.set_unit_active("approval-queue-notify.service", "inactive", "dead");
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
fn should_reopen_legacy_recovered_window_once_and_reject_malformed_markers() {
    let install = Install::new();
    fs::write(install.root.join("switching"), "yes yes yes\n").unwrap();
    install.run("idle", true);
    assert!(!install.root.join("switching").exists());
    assert_eq!(install.reopen_calls().lines().count(), 1);
    assert!(install.reopen_calls().contains("--native"));

    let install = Install::new();
    fs::write(install.root.join("switching"), "yes yes yes\n").unwrap();
    install.run("build-error", false);
    assert!(!install.root.join("switching").exists());
    assert_eq!(install.reopen_calls().lines().count(), 1);
    assert!(install.reopen_calls().contains("--desktop"));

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

    for bad in [
        "yes no bad\n",
        "yes no \n",
        " yes no\n",
        "yes  no\n",
        "yes no\nbogus",
        "yes no yes extra\n",
        "published maybe\n",
        "publishing yes no\n",
        "v2 socket=yes notifier=maybe reopen=no\n",
        "v2 socket=yes notifier=yes\n",
        "v2 socket=yes notifier=yes reopen=no extra\n",
    ] {
        let install = Install::new();
        fs::write(install.root.join("switching"), bad).unwrap();
        let out = install.run_switch("idle", false);
        assert!(install.root.join("switching").exists(), "{bad:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("is invalid"),
            "{bad:?}: {out:?}"
        );
    }
}

#[test]
fn should_refuse_concurrent_install_and_clean_staging_on_repeated_sighup() {
    let install = Install::new();
    let lock = File::create(install.root.join("install.lock")).unwrap();
    lock.lock().unwrap();
    install.run("idle", false);
    lock.unlock().unwrap();
    install.run("idle", true);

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
        .current_dir(crate::harness::module_dir())
        .arg("./3.user.systemctl.sh")
        .env("MODULE_DIR", crate::harness::module_dir())
        .env("TEST_ROOT", path)
        .env("PATH", format!("{}:/usr/bin:/bin", path.display()))
        .env("XDG_DATA_HOME", path.join("data"))
        .env("XDG_CACHE_HOME", path.join("cache"))
        .env("XDG_RUNTIME_DIR", path.join("run"))
        .env("XDG_BIN_HOME", &install.bin_home)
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

#[test]
fn should_fail_closed_on_unreadable_switching_and_reopen_legacy_on_pre_lock_abort() {
    for content in ["v2 socket=yes notifier=yes reopen=no\n", ""] {
        let install = Install::new();
        let marker = install.root.join("switching");
        fs::write(&marker, content).unwrap();
        fs::set_permissions(&marker, fs::Permissions::from_mode(0o000)).unwrap();
        let out = install.run_switch_output("idle");
        fs::set_permissions(&marker, fs::Permissions::from_mode(0o600)).unwrap();
        assert_eq!(out.status.code(), Some(1), "{content:?}: {out:?}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains("unreadable or not a regular file"),
            "{content:?}: {out:?}"
        );
        assert!(marker.exists());
        assert!(!install.calls().contains(" stop "));
        install.assert_terminal_installed("unreadable switching");
    }

    let install = Install::new();
    let marker = install.root.join("switching");
    std::os::unix::fs::symlink(install.folder.path().join("missing-marker"), &marker).unwrap();
    let out = install.run_switch_output("idle");
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("unreadable or not a regular file"),
        "{out:?}"
    );
    assert!(marker.symlink_metadata().is_ok());

    for case in [
        "failed-stop",
        "stop-prompt-fail",
        "status-error-after-enable",
    ] {
        let install = Install::new();
        fs::write(install.root.join("switching"), "yes yes yes\n").unwrap();
        install.run(case, false);
        assert!(!install.root.join("switching").exists(), "{case}");
        assert_eq!(install.reopen_calls().lines().count(), 1, "{case}");
        assert!(install.reopen_calls().contains("--desktop"), "{case}");
    }
}

#[test]
fn should_refuse_legacy_recovery_when_bin_and_rollback_both_exist() {
    let install = Install::new();
    Install::install_native_set(&install.root.join("bin.rollback"));
    fs::write(install.root.join("switching"), "yes yes no\n").unwrap();
    let out = install.run_switch_output("idle");
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("Unexpected legacy recovery state"),
        "{out:?}"
    );
    assert!(install.root.join("bin").is_dir());
    assert!(install.root.join("bin.rollback").is_dir());
    assert!(install.root.join("switching").exists());
}
