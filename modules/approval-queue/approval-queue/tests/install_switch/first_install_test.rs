use std::fs;

use crate::harness::{Install, NATIVE_BIN_REL, hold_window_if_child, spawn_launched_window};

fn fresh_first_install() -> Install {
    let install = Install::new();
    fs::remove_dir_all(install.root.join("bin")).unwrap();
    install.set_unit_active("approval-queue.socket", "inactive", "dead");
    install.set_unit_active("approval-queue-notify.service", "inactive", "dead");
    install
}

#[test]
fn should_install_and_recover_interrupted_pre_move_first_install() {
    let install = fresh_first_install();
    install.run_switch("idle", true);
    install.assert_native_installed("clean first install");
    assert!(!install.root.join("switching").exists());
    assert_eq!(
        install.unit_prop("approval-queue.socket", "active"),
        "active"
    );
    assert_eq!(
        install.unit_prop("approval-queue-notify.service", "active"),
        "active"
    );

    let install = fresh_first_install();
    fs::write(
        install.root.join("switching"),
        "v2-first socket=no notifier=no reopen=no\n",
    )
    .unwrap();
    let lock = install.hold_shared_launch_lock();
    install.run_switch("idle", false);
    assert!(!install.root.join("bin").exists());
    assert!(!install.root.join("switching").exists());
    assert_eq!(
        install.unit_prop("approval-queue.socket", "active"),
        "inactive"
    );
    assert_eq!(
        install.unit_prop("approval-queue-notify.service", "active"),
        "inactive"
    );
    assert_eq!(install.reopen_calls(), "");
    lock.unlock().unwrap();

    install.run_switch("idle", true);
    install.assert_native_installed("first install after no:no:no recovery");
}

#[test]
fn should_preserve_active_request_on_failed_first_install_then_roll_back_when_idle() {
    let install = fresh_first_install();
    install.mark_file("native-notifier-fail");
    install.mark_file("accept-request-after-socket-start");
    install.run_switch("idle", false);
    install.assert_native_installed("busy first install stays published");
    assert_eq!(
        fs::read_to_string(install.root.join("switching")).unwrap(),
        "v2-first socket=no notifier=no reopen=no\n"
    );
    assert_eq!(
        install.unit_prop("approval-queue.socket", "active"),
        "active"
    );

    fs::remove_file(install.folder.path().join("calls")).unwrap();
    install.run_switch("idle", false);
    install.assert_native_installed("second run keeps busy first install");
    assert!(
        !install.calls().contains("stop approval-queue"),
        "{}",
        install.calls()
    );
    assert_eq!(
        fs::read_to_string(install.root.join("switching")).unwrap(),
        "v2-first socket=no notifier=no reopen=no\n"
    );

    fs::remove_file(install.folder.path().join("prompt-active")).unwrap();
    fs::remove_file(install.folder.path().join("native-notifier-fail")).unwrap();
    fs::remove_file(
        install
            .folder
            .path()
            .join("accept-request-after-socket-start"),
    )
    .unwrap();
    install.run_switch("idle", false);
    assert!(!install.root.join("bin").exists());
    assert!(!install.root.join("bin.rollback").exists());
    assert!(!install.root.join("switching").exists());
    assert_eq!(
        install.unit_prop("approval-queue.socket", "active"),
        "inactive"
    );
    assert_eq!(
        install.unit_prop("approval-queue-notify.service", "active"),
        "inactive"
    );
    assert_eq!(install.reopen_calls(), "");

    install.run_switch("idle", true);
    install.assert_native_installed("clean retry after first-install rollback");
}

#[test]
fn should_recover_v2_first_with_launch_lock_and_bin_rollback_states() {
    if hold_window_if_child() {
        return;
    }
    let test_name =
        "first_install_test::should_recover_v2_first_with_launch_lock_and_bin_rollback_states";

    let install = fresh_first_install();
    Install::install_native_set(&install.root.join("bin"));
    fs::write(
        install.root.join("switching"),
        "v2-first socket=no notifier=no reopen=no\n",
    )
    .unwrap();
    let mut window = spawn_launched_window(&install, &["--native"], test_name, false);
    let _external_lock = install.hold_shared_launch_lock();
    install.run_switch("idle", false);
    assert!(!window.wait().unwrap().success());
    assert!(install.root.join("bin").join(NATIVE_BIN_REL).is_file());
    assert_eq!(
        fs::read_to_string(install.root.join("switching")).unwrap(),
        "v2-first socket=no notifier=no reopen=no\n"
    );
    assert_eq!(install.reopen_calls().lines().count(), 1);
    assert!(install.reopen_calls().contains("--desktop"));

    let install = fresh_first_install();
    Install::install_native_set(&install.root.join("bin.rollback"));
    fs::write(
        install.root.join("switching"),
        "v2-first socket=no notifier=no reopen=no\n",
    )
    .unwrap();
    let lock = install.hold_shared_launch_lock();
    install.run_switch("idle", false);
    assert!(install.root.join("bin.rollback").is_dir());
    assert!(install.root.join("switching").exists());
    lock.unlock().unwrap();

    install.mark_file("prompt-active");
    install.run_switch("idle", false);
    install.assert_native_installed("no:no:yes busy restores published bin");
    assert!(!install.root.join("bin.rollback").exists());
    assert_eq!(
        fs::read_to_string(install.root.join("switching")).unwrap(),
        "v2-first socket=no notifier=no reopen=no\n"
    );

    let install = fresh_first_install();
    Install::install_native_set(&install.root.join("bin.rollback"));
    fs::write(
        install.root.join("switching"),
        "v2-first socket=no notifier=no reopen=no\n",
    )
    .unwrap();
    install.run_switch("idle", false);
    assert!(!install.root.join("bin").exists());
    assert!(!install.root.join("bin.rollback").exists());
    assert!(!install.root.join("switching").exists());
    assert_eq!(install.reopen_calls(), "");

    let install = fresh_first_install();
    Install::install_native_set(&install.root.join("bin.previous"));
    fs::write(
        install.root.join("switching"),
        "v2-first socket=no notifier=no reopen=no\n",
    )
    .unwrap();
    install.run_switch("idle", false);
    assert!(install.root.join("bin.previous").is_dir());
    assert!(install.root.join("switching").exists());
}
