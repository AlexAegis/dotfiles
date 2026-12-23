use std::{
    fs::{self, File},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use crate::harness::{
    Install, NATIVE_BIN_REL, TERMINAL_BIN_REL, lock_shared_windows, run_launcher, script,
};

fn try_exclusive_launch_lock(root: &Path) -> bool {
    let file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(root.join("launch.lock"))
        .unwrap();
    file.try_lock().is_ok()
}

fn wait_for_file(path: &Path) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !path.exists() {
        assert!(Instant::now() < deadline, "missing {}", path.display());
        thread::sleep(Duration::from_millis(15));
    }
}

fn wait_for_pid(path: &Path) -> u32 {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Ok(text) = fs::read_to_string(path)
            && let Ok(pid) = text.trim().parse()
        {
            return pid;
        }
        assert!(
            Instant::now() < deadline,
            "missing pid in {}",
            path.display()
        );
        thread::sleep(Duration::from_millis(15));
    }
}

fn wait_pid_gone(pid: u32) {
    let proc = PathBuf::from(format!("/proc/{pid}"));
    let deadline = Instant::now() + Duration::from_secs(10);
    while proc.exists() {
        if let Ok(stat) = fs::read_to_string(proc.join("stat"))
            && stat.rsplit_once(") ").is_some_and(|(_, tail)| {
                tail.starts_with('Z') || tail.starts_with('X') || tail.starts_with('x')
            })
        {
            return;
        }
        assert!(Instant::now() < deadline, "pid {pid} still alive");
        thread::sleep(Duration::from_millis(15));
    }
}

fn assert_exec_lock_across_parent_death(
    install: &Install,
    target: &Path,
    kind: &str,
    args: &[&str],
) {
    let ready = install.folder.path().join("ready");
    let stop = install.folder.path().join("stop");
    script(
        target,
        &format!(
            "printf '%s\\n' \"$$\" > '{}'\nwhile [ ! -e '{}' ]; do sleep 0.02; done\n",
            ready.display(),
            stop.display()
        ),
    );
    let mut parent = Command::new("/bin/sh")
        .args(["-c", r#""$@" </dev/null >/dev/null 2>&1 & wait"#, "_"])
        .arg(&install.launcher)
        .args(args)
        .env("XDG_DATA_HOME", install.folder.path().join("data"))
        .env("XDG_BIN_HOME", &install.bin_home)
        .spawn()
        .unwrap();
    let child_pid = wait_for_pid(&ready);
    parent.kill().unwrap();
    let _ = parent.wait();
    assert!(
        !try_exclusive_launch_lock(&install.root),
        "{kind} {args:?}: lock released after parent death"
    );
    File::create(&stop).unwrap();
    wait_pid_gone(child_pid);
    assert!(
        try_exclusive_launch_lock(&install.root),
        "{kind} {args:?}: lock not released after window exit"
    );
}

fn assert_paused_abort_and_failed_exec(
    install: &Install,
    target: &Path,
    kind: &str,
    args: &[&str],
) {
    let locked = install.folder.path().join("flock-locked");
    let go = install.folder.path().join("flock-go");
    let ran = install.folder.path().join("target-ran");
    script(target, &format!(": > '{}'", ran.display()));
    let wrap = install.folder.path().join("wrap-bin");
    script(
        &wrap.join("flock"),
        &format!(
            "/usr/bin/flock \"$@\"\n: > '{}'\nwhile [ ! -e '{}' ]; do sleep 0.02; done\nexit 1\n",
            locked.display(),
            go.display()
        ),
    );
    let mut parent = Command::new("/bin/sh")
        .args([
            "-c",
            r#""$@" </dev/null >/dev/null 2>&1 & printf '%s\n' "$!" > "$CHILD_PID"; wait"#,
            "_",
        ])
        .arg(&install.launcher)
        .args(args)
        .env("PATH", format!("{}:/usr/bin:/bin", wrap.display()))
        .env("XDG_DATA_HOME", install.folder.path().join("data"))
        .env("XDG_BIN_HOME", &install.bin_home)
        .env("CHILD_PID", install.folder.path().join("child.pid"))
        .spawn()
        .unwrap();
    wait_for_file(&locked);
    let launcher_pid = wait_for_pid(&install.folder.path().join("child.pid"));
    parent.kill().unwrap();
    let _ = parent.wait();
    assert!(
        !try_exclusive_launch_lock(&install.root),
        "{kind} {args:?}: lock released while paused launcher lives"
    );
    File::create(&go).unwrap();
    wait_pid_gone(launcher_pid);
    assert!(!ran.exists(), "{kind} {args:?}: window should not start");
    assert!(
        try_exclusive_launch_lock(&install.root),
        "{kind} {args:?}: lock not released after launcher abort"
    );

    fs::write(target, "#!/nonexistent/approval-queue-interpreter\n").unwrap();
    fs::set_permissions(target, fs::Permissions::from_mode(0o700)).unwrap();
    let failed = run_launcher(install, args, &[]);
    assert!(!failed.status.success(), "{kind} {args:?}");
    assert!(
        try_exclusive_launch_lock(&install.root),
        "{kind} {args:?}: lock not released after failed exec"
    );
}

#[test]
fn should_hold_launch_lock_across_exec_and_parent_death_and_release_on_failed_exec() {
    let _shared = lock_shared_windows();
    let modes: [(&str, &[&str]); 6] = [
        ("terminal", &[]),
        ("terminal", &["--terminal"]),
        ("terminal", &["--extra"]),
        ("native", &["--desktop"]),
        ("native", &["--native"]),
        ("native", &["--extra"]),
    ];
    for (kind, args) in modes {
        let install = Install::new();
        let target = if kind == "native" {
            Install::install_native_set(&install.root.join("bin"));
            install.root.join("bin").join(NATIVE_BIN_REL)
        } else {
            install.root.join("bin").join(TERMINAL_BIN_REL)
        };
        assert_exec_lock_across_parent_death(&install, &target, kind, args);
        assert_paused_abort_and_failed_exec(&install, &target, kind, args);
    }
}

#[test]
fn should_handle_desktop_transitions_ghostty_children_and_delayed_commands() {
    let _shared = lock_shared_windows();
    let install = Install::new();
    let ghostty_started = install.folder.path().join("ghostty-started");
    let ghostty_release = install.folder.path().join("ghostty-release");
    let child_pid_file = install.folder.path().join("ghostty-child.pid");
    let child_stop = install.folder.path().join("ghostty-child.stop");
    script(
        &install.folder.path().join("ghostty"),
        &format!(
            r#"[ -e /proc/self/fd/8 ] && exit 9
: > '{started}'
while [ ! -e '{release}' ]; do sleep 0.02; done
sh -c '[ -e /proc/self/fd/8 ] && exit 9; while [ ! -e "$1" ]; do sleep 0.02; done' _ '{cstop}' </dev/null >/dev/null 2>&1 &
printf '%s\n' "$!" > '{cpid}'
exit 0"#,
            started = ghostty_started.display(),
            release = ghostty_release.display(),
            cstop = child_stop.display(),
            cpid = child_pid_file.display()
        ),
    );

    let mut desktop_proc = Command::new(&install.launcher)
        .arg("--desktop")
        .env(
            "PATH",
            format!("{}:/usr/bin:/bin", install.folder.path().display()),
        )
        .env("XDG_DATA_HOME", install.folder.path().join("data"))
        .env("XDG_BIN_HOME", &install.bin_home)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    wait_for_file(&ghostty_started);
    install.run_switch("idle", false);
    assert!(install.root.join("bin").join(TERMINAL_BIN_REL).is_file());

    File::create(&ghostty_release).unwrap();
    assert!(desktop_proc.wait().unwrap().success());
    let bg_pid = wait_for_pid(&child_pid_file);

    install.run_switch("idle", true);
    install.assert_native_installed("published while ghostty child lives");
    File::create(&child_stop).unwrap();
    wait_pid_gone(bg_pid);

    assert!(
        !run_launcher(&install, &["--terminal"], &[])
            .status
            .success()
    );
    let old_tray_path = install.root.join("bin").join(TERMINAL_BIN_REL);
    assert!(!old_tray_path.exists());
    assert!(Command::new(&old_tray_path).status().is_err());

    let unit_log = install.folder.path().join("unit-launch");
    script(
        &install.folder.path().join("systemd-run"),
        &format!("printf '%s\\n' \"$*\" >> '{}'", unit_log.display()),
    );
    assert!(run_launcher(&install, &[], &[]).status.success());
    assert_eq!(
        fs::read_to_string(&unit_log).unwrap().trim(),
        format!("--user --collect {} --native", install.launcher.display())
    );

    script(
        &install.root.join("bin").join(NATIVE_BIN_REL),
        "printf 'native-desktop\\n' >> \"$TEST_ROOT/invocations\"",
    );
    assert!(run_launcher(&install, &["--desktop"], &[]).status.success());
    assert!(
        fs::read_to_string(install.folder.path().join("invocations"))
            .unwrap()
            .contains("native-desktop")
    );

    Install::install_terminal_set(&install.root.join("bin"));
    assert!(!run_launcher(&install, &["--native"], &[]).status.success());
    script(
        &install.folder.path().join("ghostty"),
        "printf 'rollback-ghostty %s\\n' \"$*\" >> \"$TEST_ROOT/invocations\"",
    );
    assert!(run_launcher(&install, &["--desktop"], &[]).status.success());
    assert!(
        fs::read_to_string(install.folder.path().join("invocations"))
            .unwrap()
            .contains("rollback-ghostty ")
    );
}

fn has_waiting_installer(lock: &File) -> bool {
    let inode = format!(":{} ", lock.metadata().unwrap().ino());
    fs::read_to_string("/proc/locks")
        .unwrap()
        .lines()
        .any(|line| line.contains("-> FLOCK") && line.contains(&inode))
}

#[test]
fn should_install_when_the_launch_lock_is_released_during_the_wait() {
    let install = Install::new();
    let held = install.hold_shared_launch_lock();
    thread::scope(|scope| {
        let switch = scope.spawn(|| install.run("idle", true));
        while !has_waiting_installer(&held) {
            assert!(
                !switch.is_finished(),
                "the installer did not wait for the lock"
            );
            thread::yield_now();
        }
        held.unlock().unwrap();
        switch.join().unwrap();
    });
}
