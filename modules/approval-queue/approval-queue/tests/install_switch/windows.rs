use std::{
    env, fs,
    path::Path,
    process::{Child, Command, ExitStatus, Stdio},
    sync::{PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard},
    time::{Duration, Instant},
};

use crate::harness::{Install, NATIVE_BIN_REL, TERMINAL_BIN_REL};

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

pub fn lock_shared_windows() -> RwLockReadGuard<'static, ()> {
    WINDOW_TEST_LOCK
        .read()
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
    let guard = lock_shared_windows();
    let mut window = spawn_held_window_unlocked(executable, test_name, ignore_sigterm);
    window.guard = Some(guard);
    window
}

pub fn spawn_launched_window(
    install: &Install,
    args: &[&str],
    test_name: &str,
    ignore_sigterm: bool,
) -> HeldWindow {
    let guard = lock_shared_windows();
    let target = if args.first() == Some(&"--terminal") {
        install.root.join("bin").join(TERMINAL_BIN_REL)
    } else {
        install.root.join("bin").join(NATIVE_BIN_REL)
    };
    copy_self(&target);
    let mut command = if ignore_sigterm {
        let mut sh = Command::new("/bin/sh");
        sh.args(["-c", r#"trap '' TERM; exec "$@""#, "_"])
            .arg(&install.launcher)
            .args(args);
        sh
    } else {
        let mut cmd = Command::new(&install.launcher);
        cmd.args(args);
        cmd
    };
    let child = command
        .args(["--exact", test_name])
        .env("XDG_DATA_HOME", install.folder.path().join("data"))
        .env("XDG_BIN_HOME", &install.bin_home)
        .env("TEST_HOLD_WINDOW", "1")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(install.root.join("launch.lock"))
            .unwrap();
        if file.try_lock().is_err() {
            break;
        }
        assert!(Instant::now() < deadline, "launched window did not lock");
        std::thread::sleep(Duration::from_millis(15));
    }
    HeldWindow {
        child,
        guard: Some(guard),
    }
}

pub fn hold_window_if_child() -> bool {
    if env::var_os("TEST_HOLD_WINDOW").is_some() {
        std::thread::sleep(Duration::from_secs(30));
        return true;
    }
    false
}
