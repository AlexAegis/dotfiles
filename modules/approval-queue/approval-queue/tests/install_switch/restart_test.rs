use std::{
    fs::{self, File},
    io::{BufRead, BufReader, Write},
    os::{fd::OwnedFd, unix::net::UnixStream},
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use approval_queue::{answer::Answer, queue_folder::QueueFolder};
use serde_json::json;

use crate::harness::{
    Install, NATIVE_BIN_REL, TERMINAL_BIN_REL, hold_window_if_child, lock_exclusive_windows,
    script, spawn_held_window, spawn_held_window_unlocked, spawn_launched_window,
};

#[test]
fn should_upgrade_to_native_stop_window_reopen_native_without_fd9_and_serve_disposable_request() {
    if hold_window_if_child() {
        return;
    }
    let install = Install::new();
    let real_serve = env!("CARGO_BIN_EXE_approval-queue-serve");
    script(
        &install.folder.path().join("cargo"),
        &format!(
            r#"
while [ "$1" != --root ]; do shift; done
mkdir -p "$2/bin"
/usr/bin/cp '{real_serve}' "$2/bin/approval-queue-serve"
chmod 700 "$2/bin/approval-queue-serve"
for name in approval-queue-notify aegis_command_center; do
    printf '#!/bin/sh\nexit 0\n' > "$2/bin/$name"
    chmod 700 "$2/bin/$name"
done
"#
        ),
    );
    let data = install.folder.path().join("data");
    let storage = install.folder.path().join("storage");
    fs::rename(&data, &storage).unwrap();
    std::os::unix::fs::symlink(storage, data).unwrap();
    let executable = install.root.join("bin").join(TERMINAL_BIN_REL);
    let mut window = spawn_held_window(
        &executable,
        "restart_test::should_upgrade_to_native_stop_window_reopen_native_without_fd9_and_serve_disposable_request",
        false,
    );
    let started = Instant::now();
    let output = install.run_switch("idle", true);
    let elapsed = started.elapsed();
    let status = window.wait().unwrap();
    assert!(!status.success());
    assert!(
        elapsed < Duration::from_secs(4),
        "zombie window should not stall polling: {elapsed:?}"
    );
    let calls = install.calls();
    assert!(calls.contains("--user reset-failed approval-queue.socket"));
    assert!(calls.contains("--user reset-failed approval-queue-notify.service"));
    let reopen = install.reopen_calls();
    let reopen_lines: Vec<_> = reopen.lines().collect();
    assert_eq!(reopen_lines.len(), 1, "{reopen}");
    assert_eq!(
        reopen_lines[0],
        format!(
            "sw=clear lk=free --user --collect {} --native",
            install.launcher.display()
        )
    );
    assert!(
        output.stderr.is_empty(),
        "{:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    let bin = install.root.join("bin");
    assert!(bin.join(NATIVE_BIN_REL).is_file());
    assert!(!bin.join(TERMINAL_BIN_REL).exists());
    assert!(bin.join("approval-queue-notify").is_file());
    assert!(bin.join("approval-queue-serve").is_file());

    let rt = tempfile::tempdir().unwrap();
    let queue = QueueFolder::in_runtime_folder(rt.path());
    queue.create().unwrap();
    let (mut client, server) = UnixStream::pair().unwrap();
    let mut serve = Command::new(bin.join("approval-queue-serve"))
        .env("XDG_RUNTIME_DIR", rt.path())
        .env("USER", "tester")
        .stdin(Stdio::from(OwnedFd::from(server)))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let req = json!({
        "version": 1, "host": "claude-code", "user": "tester", "session": "s1",
        "folder": "/tmp", "mode": "default", "tool": "Bash",
        "input": {"command": "true"}, "reason": null, "list_only": false
    });
    writeln!(client, "{req}").unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    let entry_id = loop {
        if let Some(entry) = queue.waiting().unwrap().pop() {
            break entry.id;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(15));
    };
    queue.answer(&entry_id, &Answer::ALLOW).unwrap();
    let mut reply = String::new();
    BufReader::new(&client).read_line(&mut reply).unwrap();
    assert_eq!(reply.trim(), r#"{"behavior":"allow"}"#);
    drop(client);
    assert!(serve.wait().unwrap().success());
}

#[test]
fn should_escalate_to_sigkill_when_window_ignores_sigterm() {
    if hold_window_if_child() {
        return;
    }
    let install = Install::new();
    let mut window = spawn_launched_window(
        &install,
        &["--terminal"],
        "restart_test::should_escalate_to_sigkill_when_window_ignores_sigterm",
        true,
    );
    install.run_switch("idle", true);
    let status = window.wait().unwrap();
    assert!(!status.success());
    assert_eq!(install.reopen_calls().lines().count(), 1);
}

#[test]
fn should_not_reopen_window_when_none_was_open_or_outside_graphical_session() {
    if hold_window_if_child() {
        return;
    }
    let install = Install::new();
    let output = install.run_switch("idle", true);
    assert_eq!(install.reopen_calls(), "");
    assert!(
        output.stderr.is_empty(),
        "{:?}",
        String::from_utf8_lossy(&output.stderr)
    );

    for case in ["non-graphical", "graphical-missing"] {
        let install = Install::new();
        let executable = install.root.join("bin").join(TERMINAL_BIN_REL);
        let mut window = spawn_held_window(
            &executable,
            "restart_test::should_not_reopen_window_when_none_was_open_or_outside_graphical_session",
            false,
        );
        let output = install.run_switch(case, true);
        let status = window.wait().unwrap();
        assert!(!status.success(), "{case}");
        let calls = install.calls();
        assert!(
            !calls.contains("approval-queue-notify.service\n")
                || !calls.contains("reset-failed approval-queue-notify.service"),
            "{calls}"
        );
        assert!(
            !calls.contains("start approval-queue-notify.service"),
            "{calls}"
        );
        assert_eq!(install.reopen_calls(), "");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(
                "Warning: cannot reopen aegis_command_center: no active graphical session; start it manually"
            ),
            "{case}: {stderr}"
        );
    }
}

#[test]
fn should_stop_active_and_queued_prompt_services_after_socket_and_notifier() {
    for markers in [
        &["prompt-active"][..],
        &["prompt-job"][..],
        &["prompt-active", "prompt-job"][..],
    ] {
        let install = Install::new();
        for marker in markers {
            install.mark_file(marker);
        }
        let output = install.run_switch("idle", true);
        let calls = install.calls();
        let stop_base = calls
            .find("--user stop approval-queue-notify.service approval-queue.socket")
            .expect("base units should stop first");
        let stop_prompts = calls
            .find("--user stop approval-queue@*.service")
            .expect("prompt services should stop");
        assert!(stop_base < stop_prompts, "{calls}");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            stderr.contains(
                "Stopping 1 active approval-queue prompt service(s) for upgrade (waiting prompts fall back to their harness terminals)"
            ),
            "{markers:?}: {stderr}"
        );
        install.assert_native_installed("prompt services stopped");
    }
}

#[test]
fn should_handle_pre_lock_unit_stop_failure_and_pre_move_launch_lock_abort() {
    if hold_window_if_child() {
        return;
    }
    let install = Install::new();
    let _lock = install.hold_shared_launch_lock();
    install.mark_file("prompt-active");
    install.run("stop-prompt-fail", false);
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

    let install = Install::new();
    let _lock = install.hold_shared_launch_lock();
    install.mark_file("stop-fail-restore-fail");
    install.run_switch("idle", false);
    assert!(install.root.join("switching").exists());
    assert_eq!(install.reopen_calls(), "");

    let install = Install::new();
    let _other_holder = install.hold_shared_launch_lock();
    let executable = install.root.join("bin").join(TERMINAL_BIN_REL);
    let mut window = spawn_held_window(
        &executable,
        "restart_test::should_handle_pre_lock_unit_stop_failure_and_pre_move_launch_lock_abort",
        false,
    );
    install.run_switch("idle", false);
    assert!(!window.wait().unwrap().success());
    assert!(!install.root.join("switching").exists());
    assert!(!install.root.join("bin.previous").exists());
    let reopen = install.reopen_calls();
    assert_eq!(reopen.lines().count(), 1, "{reopen}");
    assert!(reopen.contains("--desktop"), "{reopen}");
    assert!(!reopen.contains("--native"), "{reopen}");

    let install = Install::new();
    let _other_holder = install.hold_shared_launch_lock();
    install.mark_file("restore-start-fail");
    let executable = install.root.join("bin").join(TERMINAL_BIN_REL);
    let mut window = spawn_held_window(
        &executable,
        "restart_test::should_handle_pre_lock_unit_stop_failure_and_pre_move_launch_lock_abort",
        false,
    );
    install.run_switch("idle", false);
    assert!(!window.wait().unwrap().success());
    assert!(install.root.join("switching").exists());
    assert_eq!(install.reopen_calls(), "");
}

#[test]
fn should_refuse_remaining_processes_unreadable_proc_exe_staging_and_subdir_binaries() {
    if hold_window_if_child() {
        return;
    }
    let _exclusive = lock_exclusive_windows();
    let test_name = "restart_test::should_refuse_remaining_processes_unreadable_proc_exe_staging_and_subdir_binaries";

    for rel in [
        "bin/sub/aegis_command_center",
        "bin/approval-queue-notify",
        "bin/approval-queue-serve",
        ".install.stray/bin/approval-queue-serve",
    ] {
        let install = Install::new();
        let target = install.root.join(rel);
        let mut child = spawn_held_window_unlocked(&target, test_name, false);
        let result = std::panic::catch_unwind(|| install.run_switch("idle", false));
        assert!(child.try_wait().unwrap().is_none(), "{rel}");
        child.kill().unwrap();
        child.wait().unwrap();
        result.unwrap();
        assert_eq!(install.reopen_calls(), "", "{rel}");
    }

    let install = Install::new();
    script(&install.folder.path().join("readlink"), "exit 1");
    install.run("idle", true);

    for (native, rel) in [(false, TERMINAL_BIN_REL), (true, NATIVE_BIN_REL)] {
        let install = Install::new();
        if native {
            Install::install_native_set(&install.root.join("bin"));
        }
        script(&install.folder.path().join("readlink"), "exit 1");
        let executable = install.root.join("bin").join(rel);
        let mut window = spawn_held_window_unlocked(&executable, test_name, false);
        let result = std::panic::catch_unwind(|| install.run_switch("idle", false));
        assert!(window.try_wait().unwrap().is_none(), "{rel}");
        window.kill().unwrap();
        window.wait().unwrap();
        result.unwrap();
        assert_eq!(install.reopen_calls(), "", "{rel}");
    }
}

#[test]
fn should_refuse_stuck_units_external_locks_and_warn_on_reopen_failures() {
    if hold_window_if_child() {
        return;
    }
    for case in [
        "busy-stuck",
        "job-stuck",
        "race",
        "startup-error",
        "build-error",
    ] {
        let install = Install::new();
        install.run(case, false);
        if case == "build-error" {
            assert!(!install.calls().contains(" stop "));
        }
    }

    for name in ["entries", "lists"] {
        let install = Install::new();
        let dir = install.folder.path().join("run/approval-queue").join(name);
        fs::create_dir_all(&dir).unwrap();
        let mark = File::create(dir.join("1-1.json")).unwrap();
        mark.lock().unwrap();
        install.run("idle", false);
        drop(mark);
        install.run("idle", true);
    }

    let install = Install::new();
    let executable = install.root.join("bin").join(TERMINAL_BIN_REL);
    let mut window = spawn_held_window(
        &executable,
        "restart_test::should_refuse_stuck_units_external_locks_and_warn_on_reopen_failures",
        false,
    );
    let output = install.run_switch("reopen-fail", true);
    let _ = window.wait();
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("Warning: failed to reopen aegis_command_center; start it manually")
    );
    install.assert_native_installed("reopen-fail does not roll back");

    let install = Install::new();
    fs::remove_file(install.folder.path().join("systemd-run")).unwrap();
    let restricted = install.folder.path().join("restricted-bin");
    fs::create_dir(&restricted).unwrap();
    for tool in [
        "sh", "cat", "dirname", "mkdir", "realpath", "mktemp", "rm", "mv", "chmod", "flock", "ps",
        "id", "readlink", "tr", "sed", "grep", "sort", "kill", "sleep",
    ] {
        let target = ["/usr/bin", "/bin"]
            .into_iter()
            .map(|dir| Path::new(dir).join(tool))
            .find(|candidate| candidate.exists())
            .unwrap();
        std::os::unix::fs::symlink(target, restricted.join(tool)).unwrap();
    }
    let path_env = format!(
        "{}:{}",
        install.folder.path().display(),
        restricted.display()
    );
    let executable = install.root.join("bin").join(TERMINAL_BIN_REL);
    let mut window = spawn_held_window(
        &executable,
        "restart_test::should_refuse_stuck_units_external_locks_and_warn_on_reopen_failures",
        false,
    );
    let output = install.run_switch_with_path("idle", &path_env, true);
    let _ = window.wait();
    assert!(
        String::from_utf8_lossy(&output.stderr)
            .contains("Warning: cannot reopen aegis_command_center: systemd-run not found")
    );
    install.assert_native_installed("missing systemd-run warns only");
}
