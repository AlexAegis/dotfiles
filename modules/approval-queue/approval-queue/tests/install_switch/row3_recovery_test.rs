use std::{
    fs,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use crate::harness::{
    Install, NATIVE_BIN_REL, TERMINAL_BIN_REL, copy_self, hold_window_if_child,
    lock_shared_windows, script, spawn_held_window,
};

#[test]
fn should_keep_published_set_during_active_request_then_roll_back_once_request_finishes() {
    if hold_window_if_child() {
        return;
    }
    let test_name = "row3_recovery_test::should_keep_published_set_during_active_request_then_roll_back_once_request_finishes";

    let install = Install::new();
    install.mark_file("native-notifier-fail");
    install.mark_file("accept-request-after-socket-start");
    let marker_at_reopen = install.folder.path().join("marker-at-reopen");
    script(
        &install.folder.path().join("systemd-run"),
        &format!(
            r#"if [ -e /proc/self/fd/9 ] || [ -e /proc/self/fd/8 ]; then exit 9; fi
cat "$XDG_DATA_HOME/approval-queue/switching" > '{}' 2>/dev/null || :
lk=free
if ! flock -n 8 8>>"$XDG_DATA_HOME/approval-queue/launch.lock"; then lk=held; fi
printf 'lk=%s %s\n' "$lk" "$*" >> "$TEST_ROOT/reopen""#,
            marker_at_reopen.display()
        ),
    );
    let executable = install.root.join("bin").join(TERMINAL_BIN_REL);
    let mut old_window = spawn_held_window(&executable, test_name, false);
    install.run_switch("idle", false);
    assert!(!old_window.wait().unwrap().success());

    install.assert_native_installed("new programs stay together");
    assert!(install.root.join("bin.previous").is_dir());
    assert_eq!(
        fs::read_to_string(&marker_at_reopen).unwrap(),
        "v2 socket=yes notifier=yes reopen=no\n"
    );
    let reopen = install.reopen_calls();
    assert_eq!(reopen.lines().count(), 1, "{reopen}");
    assert!(reopen.contains("lk=free"), "{reopen}");
    assert!(reopen.contains("--desktop"), "{reopen}");

    let _shared = lock_shared_windows();
    copy_self(&install.root.join("bin").join(NATIVE_BIN_REL));
    let mut reopened_native = Command::new(&install.launcher)
        .args(["--desktop", "--exact", test_name])
        .env("XDG_DATA_HOME", install.folder.path().join("data"))
        .env("XDG_BIN_HOME", &install.bin_home)
        .env("TEST_HOLD_WINDOW", "1")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let lock_deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let f = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(install.root.join("launch.lock"))
            .unwrap();
        if f.try_lock().is_err() {
            break;
        }
        assert!(
            Instant::now() < lock_deadline,
            "reopened window did not lock"
        );
        thread::sleep(Duration::from_millis(15));
    }

    install.run_switch("idle", false);
    assert!(reopened_native.try_wait().unwrap().is_none());
    assert!(install.root.join("bin").join(NATIVE_BIN_REL).is_file());
    assert!(install.root.join("bin.previous").is_dir());
    assert_eq!(install.reopen_calls().lines().count(), 1);

    fs::remove_file(install.folder.path().join("prompt-active")).unwrap();
    install.run_switch("idle", false);
    let status = reopened_native.wait().unwrap();
    assert!(!status.success());
    install.assert_terminal_installed("rolled back after request finished");
    assert!(!install.root.join("bin.previous").exists());
    assert!(!install.root.join("switching").exists());
    let reopen2 = install.reopen_calls();
    assert_eq!(reopen2.lines().count(), 2, "{reopen2}");
    assert!(reopen2.lines().nth(1).unwrap().contains("--desktop"));
    assert!(!reopen2.contains("--native"));
}

#[test]
fn should_handle_row3_active_request_check_failure_and_external_launch_lock_holder() {
    if hold_window_if_child() {
        return;
    }
    let test_name = "row3_recovery_test::should_handle_row3_active_request_check_failure_and_external_launch_lock_holder";

    let install = Install::new();
    install.set_unit_active("approval-queue.socket", "inactive", "dead");
    install.set_unit_active("approval-queue-notify.service", "inactive", "dead");
    fs::rename(install.root.join("bin"), install.root.join("bin.previous")).unwrap();
    Install::install_native_set(&install.root.join("bin"));
    fs::write(
        install.root.join("switching"),
        "v2 socket=yes notifier=yes reopen=no\n",
    )
    .unwrap();
    install.mark_file("active-request-check-fail");
    let native_bin = install.root.join("bin").join(NATIVE_BIN_REL);
    let mut window = spawn_held_window(&native_bin, test_name, false);
    let _lock = install.hold_shared_launch_lock();
    let result = std::panic::catch_unwind(|| install.run_switch("idle", false));
    assert!(window.try_wait().unwrap().is_none());
    window.kill().unwrap();
    window.wait().unwrap();
    result.unwrap();
    assert!(install.root.join("bin").join(NATIVE_BIN_REL).is_file());
    assert!(install.root.join("bin.previous").is_dir());
    assert_eq!(
        install.unit_prop("approval-queue.socket", "active"),
        "active"
    );
    assert_eq!(
        install.unit_prop("approval-queue-notify.service", "active"),
        "active"
    );
    assert_eq!(install.reopen_calls(), "");

    let install = Install::new();
    install.set_unit_active("approval-queue.socket", "inactive", "dead");
    install.set_unit_active("approval-queue-notify.service", "inactive", "dead");
    fs::rename(install.root.join("bin"), install.root.join("bin.previous")).unwrap();
    Install::install_native_set(&install.root.join("bin"));
    fs::write(
        install.root.join("switching"),
        "v2 socket=yes notifier=yes reopen=no\n",
    )
    .unwrap();
    let native_bin = install.root.join("bin").join(NATIVE_BIN_REL);
    let mut window = spawn_held_window(&native_bin, test_name, false);
    let _external_lock = install.hold_shared_launch_lock();
    install.run_switch("idle", false);
    assert!(!window.wait().unwrap().success());
    assert!(install.root.join("bin").join(NATIVE_BIN_REL).is_file());
    assert!(install.root.join("bin.previous").is_dir());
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
}
