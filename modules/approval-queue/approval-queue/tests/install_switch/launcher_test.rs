use std::{
    fs,
    os::unix::fs::{PermissionsExt, symlink},
    path::Path,
    process::Command,
};

use crate::harness::{
    Install, NATIVE_BIN_REL, TERMINAL_BIN_REL, hold_window_if_child, launcher_source,
    lock_shared_windows, run_launcher, script, spawn_held_window_unlocked,
};

fn record_bin(path: &Path, label: &str) {
    script(
        path,
        &format!(
            r#"fd8=closed
[ -e /proc/self/fd/8 ] && fd8=open
printf '{label}|fd8=%s|args=%s|wd=%s|rt=%s\n' "$fd8" "$*" "${{WAYLAND_DISPLAY:-}}" "${{XDG_RUNTIME_DIR:-}}" >> "$TEST_ROOT/invocations"
if [ -n "${{FORCE_STDERR:-}}" ]; then printf '%s\n' "$FORCE_STDERR" >&2; fi
exit "${{FORCE_EXIT:-0}}""#
        ),
    );
}

#[test]
fn should_enforce_every_cell_of_the_launcher_table_and_native_overrides() {
    let _shared = lock_shared_windows();
    let install = Install::new();
    script(
        &install.folder.path().join("ghostty"),
        r#"fd8=closed
[ -e /proc/self/fd/8 ] && fd8=open
printf 'ghostty|fd8=%s|%s\n' "$fd8" "$*" >> "$TEST_ROOT/invocations""#,
    );
    script(
        &install.folder.path().join("systemd-run"),
        r#"fd8=closed
[ -e /proc/self/fd/8 ] && fd8=open
printf 'systemd-run|fd8=%s|%s\n' "$fd8" "$*" >> "$TEST_ROOT/invocations""#,
    );

    record_bin(&install.root.join("bin").join(TERMINAL_BIN_REL), "terminal");
    assert!(run_launcher(&install, &["--desktop"], &[]).status.success());
    assert!(
        run_launcher(&install, &["--terminal", "--a"], &[])
            .status
            .success()
    );
    let refused_native = run_launcher(&install, &["--native"], &[]);
    assert!(!refused_native.status.success());
    assert_ne!(refused_native.stderr, [] as [u8; 0]);
    assert!(run_launcher(&install, &[], &[]).status.success());
    assert!(
        run_launcher(&install, &["--scene", "safe"], &[])
            .status
            .success()
    );

    let log = fs::read_to_string(install.folder.path().join("invocations")).unwrap();
    let lines: Vec<_> = log.lines().collect();
    assert_eq!(lines.len(), 4, "{log}");
    assert_eq!(
        lines[0],
        format!(
            "ghostty|fd8=closed|--class=io.github.alexaegis.aegis_command_center --title=aegis_command_center -e {} --terminal",
            install.launcher.display()
        )
    );
    assert!(lines[1].starts_with("terminal|fd8=open|args=--a|"), "{log}");
    assert!(lines[2].starts_with("terminal|fd8=open|args=|"), "{log}");
    assert!(
        lines[3].starts_with("terminal|fd8=open|args=--scene safe|"),
        "{log}"
    );

    fs::remove_file(install.folder.path().join("invocations")).unwrap();
    Install::install_native_set(&install.root.join("bin"));
    record_bin(&install.root.join("bin").join(NATIVE_BIN_REL), "native");

    assert!(run_launcher(&install, &["--desktop"], &[]).status.success());
    let refused_term = run_launcher(&install, &["--terminal"], &[]);
    assert!(!refused_term.status.success());
    assert_ne!(refused_term.stderr, [] as [u8; 0]);
    let custom_rt = install.folder.path().join("custom-rt");
    let native_out = run_launcher(
        &install,
        &["--native"],
        &[
            ("WAYLAND_DISPLAY", "wayland-9"),
            ("XDG_RUNTIME_DIR", custom_rt.to_str().unwrap()),
            ("FORCE_STDERR", "native failure line"),
            ("FORCE_EXIT", "42"),
        ],
    );
    assert_eq!(native_out.status.code(), Some(42));
    assert_eq!(
        String::from_utf8_lossy(&native_out.stderr).trim(),
        "native failure line"
    );
    assert!(run_launcher(&install, &[], &[]).status.success());
    assert!(
        run_launcher(&install, &["--scene", "safe"], &[])
            .status
            .success()
    );

    let log = fs::read_to_string(install.folder.path().join("invocations")).unwrap();
    let lines: Vec<_> = log.lines().collect();
    assert_eq!(lines.len(), 4, "{log}");
    assert!(lines[0].starts_with("native|fd8=open|args=|"), "{log}");
    assert_eq!(
        lines[1],
        format!(
            "native|fd8=open|args=|wd=wayland-9|rt={}",
            custom_rt.display()
        )
    );
    assert_eq!(
        lines[2],
        format!(
            "systemd-run|fd8=closed|--user --collect {} --native",
            install.launcher.display()
        )
    );
    assert!(
        lines[3].starts_with("native|fd8=open|args=--scene safe|"),
        "{log}"
    );
}

#[test]
fn should_reject_invalid_sets_and_unreadable_directories() {
    let _shared = lock_shared_windows();
    let install = Install::new();
    fs::create_dir_all(install.root.join("bin/native")).unwrap();
    script(&install.root.join("bin").join(NATIVE_BIN_REL), "exit 0");
    assert!(!run_launcher(&install, &["--desktop"], &[]).status.success());

    fs::remove_file(install.root.join("bin").join(TERMINAL_BIN_REL)).unwrap();
    fs::set_permissions(
        install.root.join("bin/native"),
        fs::Permissions::from_mode(0o000),
    )
    .unwrap();
    let unreadable_native = run_launcher(&install, &["--desktop"], &[]);
    fs::set_permissions(
        install.root.join("bin/native"),
        fs::Permissions::from_mode(0o700),
    )
    .unwrap();
    assert!(!unreadable_native.status.success());

    fs::remove_file(install.root.join("bin").join(NATIVE_BIN_REL)).unwrap();
    assert!(!run_launcher(&install, &["--desktop"], &[]).status.success());

    fs::set_permissions(install.root.join("bin"), fs::Permissions::from_mode(0o000)).unwrap();
    let unreadable_bin = run_launcher(&install, &["--desktop"], &[]);
    fs::set_permissions(install.root.join("bin"), fs::Permissions::from_mode(0o700)).unwrap();
    assert!(!unreadable_bin.status.success());

    Install::install_terminal_set(&install.root.join("bin"));
    fs::create_dir_all(install.root.join("bin/native")).unwrap();
    fs::set_permissions(
        install.root.join("bin/native"),
        fs::Permissions::from_mode(0o000),
    )
    .unwrap();
    let unreadable_with_terminal = run_launcher(&install, &["--desktop"], &[]);
    fs::set_permissions(
        install.root.join("bin/native"),
        fs::Permissions::from_mode(0o700),
    )
    .unwrap();
    assert!(!unreadable_with_terminal.status.success());
    assert!(
        String::from_utf8_lossy(&unreadable_with_terminal.stderr)
            .contains("native directory is unreadable")
    );
    fs::remove_dir(install.root.join("bin/native")).unwrap();

    symlink(
        install.folder.path().join("missing-native-dir"),
        install.root.join("bin/native"),
    )
    .unwrap();
    let broken_native_dir = run_launcher(&install, &["--desktop"], &[]);
    assert!(!broken_native_dir.status.success());
    assert!(
        String::from_utf8_lossy(&broken_native_dir.stderr)
            .contains("native directory is unreadable")
    );
    fs::remove_file(install.root.join("bin/native")).unwrap();

    fs::create_dir_all(install.root.join("bin/native")).unwrap();
    symlink(
        install.folder.path().join("missing-native-bin"),
        install.root.join("bin").join(NATIVE_BIN_REL),
    )
    .unwrap();
    let broken_native_with_terminal = run_launcher(&install, &["--desktop"], &[]);
    assert!(!broken_native_with_terminal.status.success());
    assert!(
        String::from_utf8_lossy(&broken_native_with_terminal.stderr)
            .contains("native executable is invalid")
    );
    fs::remove_file(install.root.join("bin").join(NATIVE_BIN_REL)).unwrap();

    Install::install_native_set(&install.root.join("bin"));
    assert!(
        !install
            .root
            .join("bin")
            .join(NATIVE_BIN_REL)
            .symlink_metadata()
            .unwrap()
            .file_type()
            .is_symlink()
    );
    symlink(
        install.folder.path().join("missing-terminal-bin"),
        install.root.join("bin").join(TERMINAL_BIN_REL),
    )
    .unwrap();
    let broken_terminal_with_native = run_launcher(&install, &["--desktop"], &[]);
    assert!(!broken_terminal_with_native.status.success());
    assert!(
        String::from_utf8_lossy(&broken_terminal_with_native.stderr)
            .contains("terminal executable is invalid")
    );
}

#[test]
fn should_resolve_launcher_and_reopen_paths_with_absolute_xdg_and_home_fallbacks() {
    if hold_window_if_child() {
        return;
    }
    let _shared = lock_shared_windows();
    let install = Install::new();
    let home = install.folder.path().join("user-home");
    let fallback_bin = home.join(".local/share/approval-queue/bin");
    Install::install_native_set(&fallback_bin);
    record_bin(&fallback_bin.join(NATIVE_BIN_REL), "home-native");

    for xdg in [None, Some("relative/data")] {
        let mut cmd = Command::new(&install.launcher);
        cmd.arg("--native")
            .env_remove("XDG_DATA_HOME")
            .env("HOME", &home)
            .env("TEST_ROOT", install.folder.path());
        if let Some(val) = xdg {
            cmd.env("XDG_DATA_HOME", val);
        }
        let out = cmd.output().unwrap();
        assert!(out.status.success(), "{xdg:?}: {out:?}");
    }
    let log = fs::read_to_string(install.folder.path().join("invocations")).unwrap();
    assert_eq!(log.lines().count(), 2, "{log}");

    for (xdg, home_val) in [(None, None), (Some("rel/data"), Some("rel/home"))] {
        let mut cmd = Command::new(&install.launcher);
        cmd.arg("--native")
            .env_remove("XDG_DATA_HOME")
            .env_remove("HOME");
        if let Some(val) = xdg {
            cmd.env("XDG_DATA_HOME", val);
        }
        if let Some(val) = home_val {
            cmd.env("HOME", val);
        }
        let out = cmd.output().unwrap();
        assert!(!out.status.success(), "{xdg:?} {home_val:?}");
        assert_ne!(out.stderr, [] as [u8; 0]);
    }

    let install = Install::new();
    let home = install.folder.path().join("reopen-home");
    let fallback_launcher = home.join(".local/bin/aegis_command_center");
    fs::create_dir_all(fallback_launcher.parent().unwrap()).unwrap();
    symlink(launcher_source(), &fallback_launcher).unwrap();
    let executable = install.root.join("bin").join(TERMINAL_BIN_REL);
    let test_name = "launcher_test::should_resolve_launcher_and_reopen_paths_with_absolute_xdg_and_home_fallbacks";
    let mut window = spawn_held_window_unlocked(&executable, test_name, false);
    install.run_switch_with_env(
        "idle",
        &[
            ("XDG_BIN_HOME", Some("relative/bin")),
            ("HOME", Some(home.to_str().unwrap())),
        ],
        true,
    );
    assert!(!window.wait().unwrap().success());
    let reopen = install.reopen_calls();
    assert!(
        reopen.contains(&format!("{} --native", fallback_launcher.display())),
        "{reopen}"
    );

    let install = Install::new();
    let executable = install.root.join("bin").join(TERMINAL_BIN_REL);
    let mut window = spawn_held_window_unlocked(&executable, test_name, false);
    let out = install.run_switch_with_env(
        "idle",
        &[
            ("XDG_BIN_HOME", Some("relative/bin")),
            ("HOME", Some("relative/home")),
        ],
        true,
    );
    assert!(!window.wait().unwrap().success());
    assert_eq!(install.reopen_calls(), "");
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains("Warning: cannot reopen aegis_command_center: launcher missing")
    );
}

#[test]
fn should_resolve_installer_xdg_paths_with_absolute_fallbacks() {
    let install = Install::new();
    let home = install.folder.path().join("install-home");
    fs::create_dir_all(&home).unwrap();
    let cargo_args = install.folder.path().join("cargo-args");
    script(
        &install.folder.path().join("cargo"),
        &format!(
            r#"printf '%s\n' "$*" > '{}'
while [ "$1" != --root ]; do shift; done
mkdir -p "$2/bin"
for name in approval-queue-serve approval-queue-notify aegis_command_center; do
    printf '#!/bin/sh\nexit 0\n' > "$2/bin/$name"
    chmod 700 "$2/bin/$name"
done"#,
            cargo_args.display()
        ),
    );
    install.set_unit_active("approval-queue.socket", "inactive", "dead");
    install.set_unit_active("approval-queue-notify.service", "inactive", "dead");
    install.run_switch_with_env(
        "idle",
        &[
            ("XDG_DATA_HOME", Some("relative/data")),
            ("XDG_CACHE_HOME", Some("relative/cache")),
            ("HOME", Some(home.to_str().unwrap())),
        ],
        true,
    );
    assert!(
        home.join(".local/share/approval-queue/bin")
            .join(NATIVE_BIN_REL)
            .is_file()
    );
    assert!(fs::read_to_string(&cargo_args).unwrap().contains(&format!(
        "--target-dir {}",
        home.join(".cache/approval-queue/target").display()
    )));

    let bad_root = install.run_switch_with_env(
        "idle",
        &[
            ("XDG_DATA_HOME", Some("relative/data")),
            ("HOME", Some("relative/home")),
        ],
        false,
    );
    assert!(String::from_utf8_lossy(&bad_root.stderr).contains("XDG_DATA_HOME"));

    let bad_cache = install.run_switch_with_env(
        "idle",
        &[
            ("XDG_CACHE_HOME", Some("relative/cache")),
            ("HOME", Some("relative/home")),
        ],
        false,
    );
    assert!(String::from_utf8_lossy(&bad_cache.stderr).contains("XDG_CACHE_HOME"));

    let bad_runtime =
        install.run_switch_with_env("idle", &[("XDG_RUNTIME_DIR", Some("relative/run"))], false);
    assert!(String::from_utf8_lossy(&bad_runtime.stderr).contains("XDG_RUNTIME_DIR"));
}
