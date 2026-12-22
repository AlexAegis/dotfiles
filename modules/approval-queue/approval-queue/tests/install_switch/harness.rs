use std::{
    env,
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    process::{Child, Command, ExitStatus, Output, Stdio},
    sync::{PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard},
};

use tempfile::TempDir;

pub const CLIENTS: [&str; 3] = [
    "approval-queue-serve",
    "approval-queue-notify",
    "aegis_command_center",
];

pub fn script(path: &Path, content: &str) {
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

const SYSTEMCTL_STUB: &str = r#"
printf '%s\n' "$*" >> "$TEST_ROOT/calls"
shift
case "$1" in
    is-active)
        unit="${3:-}"
        if [ "$CASE" = status-error ]; then exit 1; fi
        if [ "$CASE" = inactive ] || [ "$CASE" = failed-stop ]; then exit 3; fi
        if [ "$CASE" = graphical-missing ] && [ "$unit" = graphical-session.target ]; then exit 4; fi
        if [ "$CASE" = non-graphical ] && [ "$unit" = graphical-session.target ]; then exit 3; fi
        if [ "$CASE" = no-socket-yes-notifier ] && [ "$unit" = approval-queue.socket ]; then exit 3; fi
        ;;
    stop)
        if [ "$CASE" = failed-stop ]; then exit 1; fi
        if [ "$CASE" = rollback-stop-fail ] && [ -d "$XDG_DATA_HOME/approval-queue/bin.previous" ]; then
            rm -f "$TEST_ROOT/socket-running"
            exit 1
        fi
        shift
        for unit in "$@"; do
            case "$unit" in
                'approval-queue@*.service')
                    if [ "$CASE" = stop-prompt-fail ]; then exit 1; fi
                    if [ "$CASE" != busy-stuck ]; then rm -f "$TEST_ROOT/prompt-active"; fi
                    if [ "$CASE" != job-stuck ]; then rm -f "$TEST_ROOT/prompt-job"; fi
                    ;;
                approval-queue.socket)
                    rm -f "$TEST_ROOT/socket-running"
                    ;;
                approval-queue-notify.service)
                    rm -f "$TEST_ROOT/notifier-running"
                    ;;
            esac
        done
        ;;
    list-units)
        if [ "$CASE" = busy-stuck ] || [ -f "$TEST_ROOT/prompt-active" ]; then
            echo 'approval-queue@1.service loaded activating start-pre approval-queue'
        fi
        if [ "$CASE" = race ] && [ -d "$XDG_DATA_HOME/approval-queue/bin.previous" ]; then
            echo approval-queue@2.service
        fi
        if [ "$CASE" = rollback-race ] && [ -d "$XDG_DATA_HOME/approval-queue/bin.rollback" ]; then
            echo approval-queue@4.service
        fi
        ;;
    list-jobs)
        if [ "$CASE" = job-stuck ]; then
            echo '5 approval-queue@3.service start running'
        elif [ -f "$TEST_ROOT/prompt-job" ]; then
            echo '5 approval-queue@1.service start running'
        fi
        ;;
    start)
        if [ "$CASE" = rollback-race ] || [ "$CASE" = rollback-stop-fail ]; then
            if [ "$2" = approval-queue-notify.service ]; then
                exit 1
            fi
        fi
        if [ "$CASE" = startup-error ] && [ -d "$XDG_DATA_HOME/approval-queue/bin.previous" ]; then
            exit 1
        fi
        case "$2" in
            approval-queue.socket)
                : > "$TEST_ROOT/socket-running"
                ;;
            approval-queue-notify.service)
                : > "$TEST_ROOT/socket-running"
                : > "$TEST_ROOT/notifier-running"
                ;;
        esac
        ;;
esac
"#;

pub struct Install {
    pub folder: TempDir,
    pub root: PathBuf,
}

impl Install {
    pub fn new() -> Self {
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
        script(&folder.path().join("ghostty"), "exit 0");
        script(
            &folder.path().join("systemd-run"),
            r#"
if [ -e /proc/self/fd/9 ]; then
    printf 'FD9_LEAKED\n' >> "$TEST_ROOT/reopen"
    exit 1
fi
printf '%s\n' "$*" >> "$TEST_ROOT/reopen"
[ "$CASE" != reopen-fail ]
"#,
        );
        script(&folder.path().join("systemctl"), SYSTEMCTL_STUB);
        Self { folder, root }
    }

    pub fn run_switch_output_with_path(&self, case: &str, path_env: &str) -> Output {
        let path = self.folder.path();
        Command::new("sh")
            .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap())
            .arg("./3.user.systemctl.sh")
            .env("TEST_ROOT", path)
            .env("PATH", path_env)
            .env("XDG_DATA_HOME", path.join("data"))
            .env("XDG_CACHE_HOME", path.join("cache"))
            .env("XDG_RUNTIME_DIR", path.join("run"))
            .env("CASE", case)
            .output()
            .unwrap()
    }

    pub fn run_switch_output(&self, case: &str) -> Output {
        let path_env = format!("{}:/usr/bin:/bin", self.folder.path().display());
        self.run_switch_output_with_path(case, &path_env)
    }

    pub fn run_switch_with_path(&self, case: &str, path_env: &str, succeeds: bool) -> Output {
        let output = self.run_switch_output_with_path(case, path_env);
        assert_eq!(output.status.success(), succeeds, "{case}: {output:?}");
        output
    }

    pub fn run_switch(&self, case: &str, succeeds: bool) -> Output {
        let output = self.run_switch_output(case);
        assert_eq!(output.status.success(), succeeds, "{case}: {output:?}");
        output
    }

    pub fn run(&self, case: &str, succeeds: bool) {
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

    pub fn calls(&self) -> String {
        fs::read_to_string(self.folder.path().join("calls")).unwrap_or_default()
    }

    pub fn reopen_calls(&self) -> String {
        fs::read_to_string(self.folder.path().join("reopen")).unwrap_or_default()
    }

    pub fn mark_file(&self, name: &str) {
        File::create(self.folder.path().join(name)).unwrap();
    }
}

pub fn copy_self(executable: &Path) {
    let self_bin = env::current_exe().unwrap();
    if let Some(parent) = executable.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    assert!(
        Command::new("/usr/bin/cp")
            .arg(&self_bin)
            .arg(executable)
            .status()
            .unwrap()
            .success()
    );
}

static WINDOW_TEST_LOCK: RwLock<()> = RwLock::new(());

pub struct HeldWindow {
    child: Child,
    guard: Option<RwLockReadGuard<'static, ()>>,
}

impl HeldWindow {
    pub fn wait(&mut self) -> std::io::Result<ExitStatus> {
        let status = self.child.wait();
        self.guard = None;
        status
    }

    pub fn try_wait(&mut self) -> std::io::Result<Option<ExitStatus>> {
        self.child.try_wait()
    }

    pub fn kill(&mut self) -> std::io::Result<()> {
        self.child.kill()
    }
}

impl Drop for HeldWindow {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub fn lock_exclusive_windows() -> RwLockWriteGuard<'static, ()> {
    WINDOW_TEST_LOCK
        .write()
        .unwrap_or_else(PoisonError::into_inner)
}

pub fn spawn_held_window_unlocked(
    executable: &Path,
    test_name: &str,
    ignore_sigterm: bool,
) -> HeldWindow {
    copy_self(executable);
    let mut command = if ignore_sigterm {
        let mut sh = Command::new("/bin/sh");
        sh.args(["-c", r#"trap '' TERM; exec "$@""#, "_"])
            .arg(executable);
        sh
    } else {
        Command::new(executable)
    };
    let child = command
        .args(["--exact", test_name])
        .env("TEST_HOLD_WINDOW", "1")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    HeldWindow { child, guard: None }
}

pub fn spawn_held_window(executable: &Path, test_name: &str, ignore_sigterm: bool) -> HeldWindow {
    let guard = WINDOW_TEST_LOCK
        .read()
        .unwrap_or_else(PoisonError::into_inner);
    let mut window = spawn_held_window_unlocked(executable, test_name, ignore_sigterm);
    window.guard = Some(guard);
    window
}

pub fn hold_window_if_child() -> bool {
    if env::var_os("TEST_HOLD_WINDOW").is_some() {
        std::thread::sleep(std::time::Duration::from_secs(30));
        return true;
    }
    false
}
