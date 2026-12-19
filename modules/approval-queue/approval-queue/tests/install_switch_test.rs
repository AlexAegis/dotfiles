use std::{
    env,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use tempfile::TempDir;

const CLIENTS: [&str; 3] = [
    "approval-queue-serve",
    "approval-queue-notify",
    "aegis_command_center",
];

fn script(path: &Path, content: &str) {
    let mut writer = Command::new("/bin/sh")
        .args(["-c", r#"cat > "$1" && chmod 700 "$1""#, "_"])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    writer
        .stdin
        .take()
        .unwrap()
        .write_all(format!("#!/bin/sh\nset -eu\n{content}\n").as_bytes())
        .unwrap();
    assert!(writer.wait().unwrap().success());
}

struct Install {
    folder: TempDir,
    root: PathBuf,
}

impl Install {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("data/approval-queue");
        fs::create_dir_all(root.join("bin")).unwrap();
        for name in CLIENTS {
            script(&root.join("bin").join(name), "exit 1");
        }
        script(
            &folder.path().join("cargo"),
            r#"
while [ "$1" != --root ]; do shift; done
mkdir -p "$2/bin"
for name in approval-queue-serve approval-queue-notify aegis_command_center; do
    printf '#!/bin/sh\nexit 0\n' > "$2/bin/$name"
    chmod 700 "$2/bin/$name"
done
[ "$CASE" != build-error ]
"#,
        );
        script(
            &folder.path().join("systemctl"),
            r#"
printf '%s\n' "$*" >> "$TEST_ROOT/calls"
shift
case "$1" in
    is-active)
        if [ "$CASE" = status-error ]; then exit 1; fi
        if [ "$CASE" = inactive ] || [ "$CASE" = failed-stop ]; then exit 3; fi ;;
    stop)
        if [ "$CASE" = failed-stop ]; then exit 1; fi ;;
    list-units)
        if [ "$CASE" = busy ]; then echo approval-queue@1.service; fi
        if [ "$CASE" = race ] && [ -d "$XDG_DATA_HOME/approval-queue/bin.previous" ]; then
            echo approval-queue@2.service
        fi
        if [ "$CASE" = rollback-race ] && [ -d "$XDG_DATA_HOME/approval-queue/bin.rollback" ]; then
            echo approval-queue@4.service
        fi ;;
    list-jobs)
        if [ "$CASE" = job ]; then echo '5 approval-queue@3.service start running'; fi ;;
    start)
        if [ "$CASE" = rollback-race ] && [ "$2" = approval-queue-notify.service ]; then
            exit 1
        fi
        if [ "$CASE" = startup-error ] && [ -d "$XDG_DATA_HOME/approval-queue/bin.previous" ]; then
            exit 1
        fi ;;
esac
"#,
        );
        Self { folder, root }
    }

    fn run_switch(&self, case: &str, succeeds: bool) {
        let path = self.folder.path();
        let output = Command::new("sh")
            .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap())
            .arg("./3.user.systemctl.sh")
            .env("TEST_ROOT", path)
            .env("PATH", format!("{}:/usr/bin:/bin", path.display()))
            .env("XDG_DATA_HOME", path.join("data"))
            .env("XDG_CACHE_HOME", path.join("cache"))
            .env("XDG_RUNTIME_DIR", path.join("run"))
            .env("CASE", case)
            .output()
            .unwrap();
        assert_eq!(output.status.success(), succeeds, "{case}: {output:?}");
    }

    fn run(&self, case: &str, succeeds: bool) {
        self.run_switch(case, succeeds);
        for name in CLIENTS {
            let binary = self.root.join("bin").join(name);
            assert_eq!(
                Command::new(binary).status().unwrap().success(),
                succeeds,
                "{case}"
            );
        }
        assert!(!self.root.join("bin.previous").exists(), "{case}");
    }
}

#[test]
fn should_leave_the_old_binaries_available_after_a_failed_or_busy_switch() {
    for case in ["busy", "job", "race", "startup-error", "build-error"] {
        let install = Install::new();
        install.run(case, false);
        if matches!(case, "busy" | "job" | "build-error") {
            let calls = fs::read_to_string(install.folder.path().join("calls")).unwrap_or_default();
            assert!(!calls.contains(" stop "), "{calls}");
        }
    }
}

#[test]
fn should_refuse_live_prompts_and_windows_then_switch_when_idle() {
    for name in ["entries", "lists"] {
        let install = Install::new();
        let dir = install.folder.path().join("run/approval-queue").join(name);
        fs::create_dir_all(&dir).unwrap();
        let mark = File::create(dir.join("1-1.json")).unwrap();
        mark.lock().unwrap();
        install.run("locked", false);
        drop(mark);
        install.run("idle", true);
    }
}

#[test]
fn should_distinguish_an_inactive_unit_from_an_unavailable_status_check() {
    let install = Install::new();
    install.run("status-error", false);
    let calls = fs::read_to_string(install.folder.path().join("calls")).unwrap();
    assert!(!calls.contains(" stop "), "{calls}");
    install.run("inactive", true);
}

#[test]
fn should_keep_the_new_writers_if_a_service_started_before_notifier_failure() {
    let install = Install::new();
    install.run_switch("rollback-race", false);
    for name in CLIENTS {
        let current = install.root.join("bin").join(name);
        assert!(Command::new(current).status().unwrap().success());
        assert!(install.root.join("bin.previous").join(name).is_file());
    }
    assert!(install.root.join("switching").exists());
    install.run("idle", true);
}

fn spawn_held_window(executable: &Path) -> std::process::Child {
    let self_bin = env::current_exe().unwrap();
    assert!(
        Command::new("/usr/bin/cp")
            .arg(&self_bin)
            .arg(executable)
            .status()
            .unwrap()
            .success()
    );
    Command::new(executable)
        .args([
            "--exact",
            "should_refuse_a_window_that_started_before_it_published_its_lease",
        ])
        .env("TEST_HOLD_WINDOW", "1")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap()
}

#[test]
fn should_refuse_a_window_that_started_before_it_published_its_lease() {
    if env::var_os("TEST_HOLD_WINDOW").is_some() {
        std::thread::sleep(std::time::Duration::from_secs(30));
        return;
    }
    let install = Install::new();
    let data = install.folder.path().join("data");
    let storage = install.folder.path().join("storage");
    fs::rename(&data, &storage).unwrap();
    std::os::unix::fs::symlink(storage, data).unwrap();
    let executable = install.root.join("bin/aegis_command_center");
    let mut window = spawn_held_window(&executable);
    let result = std::panic::catch_unwind(|| install.run_switch("idle", false));
    assert!(window.try_wait().unwrap().is_none());
    window.kill().unwrap();
    window.wait().unwrap();
    result.unwrap();
    assert_eq!(
        fs::read(executable).unwrap(),
        fs::read(env::current_exe().unwrap()).unwrap()
    );
    install.run("idle", true);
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
    let calls = fs::read_to_string(install.folder.path().join("calls")).unwrap();
    assert_eq!(
        calls
            .lines()
            .filter(|line| line.contains(" start "))
            .collect::<Vec<_>>(),
        ["--user start approval-queue-notify.service"]
    );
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
    install.run_switch("busy", false);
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
    let calls = fs::read_to_string(install.folder.path().join("calls")).unwrap();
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
    let calls = fs::read_to_string(install.folder.path().join("calls")).unwrap();
    assert!(!calls.contains(" start "), "{calls}");
}

#[test]
fn should_refuse_an_unreadable_queue_exe_and_allow_unrelated_unreadable_exes() {
    let install = Install::new();
    let fake_readlink = install.folder.path().join("readlink");
    script(&fake_readlink, "exit 1");
    install.run("idle", true);

    let install = Install::new();
    let fake_readlink = install.folder.path().join("readlink");
    script(&fake_readlink, "exit 1");
    let executable = install.root.join("bin/aegis_command_center");
    let mut window = spawn_held_window(&executable);
    let result = std::panic::catch_unwind(|| install.run_switch("idle", false));
    assert!(window.try_wait().unwrap().is_none());
    window.kill().unwrap();
    window.wait().unwrap();
    result.unwrap();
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
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap())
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
