use std::{
    fs::{self, File},
    path::Path,
    process::Command,
    time::{Duration, Instant},
};

use crate::harness::{
    CLIENTS, Install, hold_window_if_child, lock_exclusive_windows, script, spawn_held_window,
    spawn_held_window_unlocked,
};

#[test]
fn should_stop_running_window_switch_atomically_and_reopen_once_without_fd9() {
    if hold_window_if_child() {
        return;
    }
    let install = Install::new();
    let data = install.folder.path().join("data");
    let storage = install.folder.path().join("storage");
    fs::rename(&data, &storage).unwrap();
    std::os::unix::fs::symlink(storage, data).unwrap();
    let executable = install.root.join("bin/aegis_command_center");
    let mut window = spawn_held_window(
        &executable,
        "restart_test::should_stop_running_window_switch_atomically_and_reopen_once_without_fd9",
        false,
    );
    let started = Instant::now();
    let output = install.run_switch("idle", true);
    let elapsed = started.elapsed();
    let status = window.wait().unwrap();
    assert!(!status.success());
    assert!(
        elapsed < Duration::from_secs(2),
        "zombie window should not stall polling: {elapsed:?}"
    );
    let calls = install.calls();
    assert!(calls.contains("--user reset-failed approval-queue.socket"));
    assert!(calls.contains("--user reset-failed approval-queue-notify.service"));
    let reopen = install.reopen_calls();
    let reopen_lines: Vec<_> = reopen.lines().collect();
    assert_eq!(reopen_lines.len(), 1, "{reopen}");
    assert!(!reopen.contains("FD9_LEAKED"), "{reopen}");
    assert!(reopen_lines[0].contains("--property=Type=exec"));
    assert!(reopen_lines[0].contains("ghostty --class=io.github.alexaegis.aegis_command_center"));
    assert!(
        output.stderr.is_empty(),
        "{:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    for name in CLIENTS {
        assert!(
            Command::new(install.root.join("bin").join(name))
                .status()
                .unwrap()
                .success()
        );
    }
}

#[test]
fn should_escalate_to_sigkill_when_window_ignores_sigterm() {
    if hold_window_if_child() {
        return;
    }
    let install = Install::new();
    let executable = install.root.join("bin/aegis_command_center");
    let mut window = spawn_held_window(
        &executable,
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
        let executable = install.root.join("bin/aegis_command_center");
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
            !calls.contains("reset-failed approval-queue-notify.service"),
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
        for name in CLIENTS {
            assert!(
                Command::new(install.root.join("bin").join(name))
                    .status()
                    .unwrap()
                    .success()
            );
        }
    }
}

#[test]
fn should_resume_prior_units_when_stopping_prompt_services_fails() {
    let install = Install::new();
    install.mark_file("prompt-active");
    install.run("stop-prompt-fail", false);
    let calls = install.calls();
    assert!(
        calls.contains("--user start approval-queue.socket"),
        "{calls}"
    );
    assert!(
        calls.contains("--user start approval-queue-notify.service"),
        "{calls}"
    );
    assert!(!install.root.join("switching").exists());
}

#[test]
fn should_refuse_stuck_units_and_external_locks() {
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
}

#[test]
fn should_refuse_subdir_window_binary_without_signalling_it() {
    if hold_window_if_child() {
        return;
    }
    let install = Install::new();
    let subdir_exe = install.root.join("bin/sub/aegis_command_center");
    let mut child = spawn_held_window(
        &subdir_exe,
        "restart_test::should_refuse_subdir_window_binary_without_signalling_it",
        false,
    );
    let result = std::panic::catch_unwind(|| install.run_switch("idle", false));
    assert!(
        child.try_wait().unwrap().is_none(),
        "subdir binary must stay unsignalled"
    );
    child.kill().unwrap();
    child.wait().unwrap();
    result.unwrap();
    assert!(subdir_exe.is_file());
    assert_eq!(install.reopen_calls(), "");
}

#[test]
fn should_refuse_an_unreadable_queue_exe_and_allow_unrelated_unreadable_exes() {
    if hold_window_if_child() {
        return;
    }
    let _exclusive = lock_exclusive_windows();
    let install = Install::new();
    script(&install.folder.path().join("readlink"), "exit 1");
    install.run("idle", true);

    let install = Install::new();
    script(&install.folder.path().join("readlink"), "exit 1");
    let executable = install.root.join("bin/aegis_command_center");
    let mut window = spawn_held_window_unlocked(
        &executable,
        "restart_test::should_refuse_an_unreadable_queue_exe_and_allow_unrelated_unreadable_exes",
        false,
    );
    let result = std::panic::catch_unwind(|| install.run_switch("idle", false));
    assert!(window.try_wait().unwrap().is_none());
    window.kill().unwrap();
    window.wait().unwrap();
    result.unwrap();
    assert_eq!(install.reopen_calls(), "");
}

#[test]
fn should_not_spawn_duplicate_window_when_stop_fails_or_build_fails() {
    if hold_window_if_child() {
        return;
    }
    for case in ["build-error", "failed-stop"] {
        let install = Install::new();
        let executable = install.root.join("bin/aegis_command_center");
        let mut window = spawn_held_window(
            &executable,
            "restart_test::should_not_spawn_duplicate_window_when_stop_fails_or_build_fails",
            false,
        );
        let result = std::panic::catch_unwind(|| install.run_switch(case, false));
        assert!(window.try_wait().unwrap().is_none());
        window.kill().unwrap();
        window.wait().unwrap();
        result.unwrap();
        assert!(install.reopen_calls().is_empty(), "{case}");
    }
}

#[test]
fn should_reopen_window_and_restore_previous_binaries_on_clean_rollback() {
    if hold_window_if_child() {
        return;
    }
    let install = Install::new();
    let executable = install.root.join("bin/aegis_command_center");
    let mut window = spawn_held_window(
        &executable,
        "restart_test::should_reopen_window_and_restore_previous_binaries_on_clean_rollback",
        false,
    );
    install.run_switch("startup-error", false);
    let status = window.wait().unwrap();
    assert!(!status.success());
    assert!(!install.root.join("bin.previous").exists());
    assert!(!install.root.join("switching").exists());
    assert_eq!(install.reopen_calls().lines().count(), 1);
    for name in CLIENTS {
        if name != "aegis_command_center" {
            assert!(
                !Command::new(install.root.join("bin").join(name))
                    .status()
                    .unwrap()
                    .success()
            );
        }
    }
    assert!(install.root.join("bin/aegis_command_center").is_file());
}

#[test]
fn should_warn_without_rollback_when_reopen_fails_or_ghostty_missing() {
    if hold_window_if_child() {
        return;
    }
    for remove_ghostty in [false, true] {
        let install = Install::new();
        let executable = install.root.join("bin/aegis_command_center");
        let mut window = spawn_held_window(
            &executable,
            "restart_test::should_warn_without_rollback_when_reopen_fails_or_ghostty_missing",
            false,
        );
        let output = if remove_ghostty {
            fs::remove_file(install.folder.path().join("ghostty")).unwrap();
            let restricted = install.folder.path().join("restricted-bin");
            fs::create_dir(&restricted).unwrap();
            for tool in [
                "sh", "dirname", "mkdir", "realpath", "mktemp", "rm", "mv", "chmod", "flock", "ps",
                "id", "readlink", "tr", "sed", "grep", "sort", "kill", "sleep",
            ] {
                let target = ["/usr/bin", "/bin"]
                    .into_iter()
                    .map(|dir| Path::new(dir).join(tool))
                    .find(|candidate| candidate.exists())
                    .unwrap_or_else(|| panic!("missing system tool {tool}"));
                std::os::unix::fs::symlink(target, restricted.join(tool)).unwrap();
            }
            let path_env = format!(
                "{}:{}",
                install.folder.path().display(),
                restricted.display()
            );
            install.run_switch_with_path("idle", &path_env, true)
        } else {
            install.run_switch("reopen-fail", true)
        };
        let _ = window.wait();
        let stderr = String::from_utf8_lossy(&output.stderr);
        if remove_ghostty {
            assert!(
                stderr.contains(
                    "Warning: cannot reopen aegis_command_center: systemd-run or ghostty not found"
                ),
                "{stderr}"
            );
            assert_eq!(install.reopen_calls(), "");
        } else {
            assert!(
                stderr
                    .contains("Warning: failed to reopen aegis_command_center; start it manually"),
                "{stderr}"
            );
            assert_eq!(install.reopen_calls().lines().count(), 1);
        }
        for name in CLIENTS {
            assert!(
                Command::new(install.root.join("bin").join(name))
                    .status()
                    .unwrap()
                    .success()
            );
        }
    }
}
