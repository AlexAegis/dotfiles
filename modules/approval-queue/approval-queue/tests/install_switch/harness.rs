use std::{
    fs::{self, File},
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Output, Stdio},
};

use tempfile::TempDir;

use crate::systemctl_stub::SYSTEMCTL_STUB;
pub use crate::windows::{
    copy_self, hold_window_if_child, lock_exclusive_windows, lock_shared_windows,
    spawn_held_window, spawn_held_window_unlocked, spawn_launched_window,
};

const CLIENTS: [&str; 3] = [
    "approval-queue-serve",
    "approval-queue-notify",
    "aegis_command_center",
];

pub const NATIVE_BIN_REL: &str = "native/aegis_command_center";
pub const TERMINAL_BIN_REL: &str = "aegis_command_center";

pub fn module_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .to_path_buf()
}

pub fn launcher_source() -> PathBuf {
    module_dir().join("XDG_BIN_HOME.approval-queue/aegis_command_center")
}

pub fn script(path: &Path, content: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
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

pub fn run_launcher(install: &Install, args: &[&str], extra_env: &[(&str, &str)]) -> Output {
    let path_env = format!("{}:/usr/bin:/bin", install.folder.path().display());
    let mut cmd = Command::new(&install.launcher);
    cmd.args(args)
        .env("PATH", path_env)
        .env("XDG_DATA_HOME", install.folder.path().join("data"))
        .env("XDG_RUNTIME_DIR", install.folder.path().join("run"))
        .env("XDG_BIN_HOME", &install.bin_home)
        .env("TEST_ROOT", install.folder.path());
    for (k, v) in extra_env {
        cmd.env(k, v);
    }
    cmd.output().unwrap()
}

pub struct Install {
    pub folder: TempDir,
    pub root: PathBuf,
    pub bin_home: PathBuf,
    pub launcher: PathBuf,
}

impl Install {
    pub fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().join("data/approval-queue");
        let bin_home = folder.path().join("bin-home");
        fs::create_dir_all(root.join("bin")).unwrap();
        fs::create_dir_all(&bin_home).unwrap();
        let launcher = bin_home.join("aegis_command_center");
        std::os::unix::fs::symlink(launcher_source(), &launcher).unwrap();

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
if [ -e /proc/self/fd/8 ]; then
    printf 'FD8_LEAKED\n' >> "$TEST_ROOT/reopen"
    exit 1
fi
sw=clear
[ -e "$XDG_DATA_HOME/approval-queue/switching" ] && sw=present
lk=free
if ! flock -n 8 8>>"$XDG_DATA_HOME/approval-queue/launch.lock"; then
    lk=held
fi
printf 'sw=%s lk=%s %s\n' "$sw" "$lk" "$*" >> "$TEST_ROOT/reopen"
[ "$CASE" != reopen-fail ]
"#,
        );
        script(&folder.path().join("systemctl"), SYSTEMCTL_STUB);
        let install = Self {
            folder,
            root,
            bin_home,
            launcher,
        };
        install.set_unit_active("approval-queue.socket", "active", "listening");
        install.set_unit_active("approval-queue-notify.service", "active", "running");
        install
    }

    pub fn set_unit_prop(&self, unit: &str, prop: &str, value: &str) {
        let sd = self.folder.path().join("sd");
        fs::create_dir_all(&sd).unwrap();
        fs::write(sd.join(format!("{unit}.{prop}")), value).unwrap();
    }

    pub fn unit_prop(&self, unit: &str, prop: &str) -> String {
        fs::read_to_string(self.folder.path().join("sd").join(format!("{unit}.{prop}")))
            .unwrap_or_default()
    }

    pub fn set_unit_active(&self, unit: &str, active: &str, sub: &str) {
        self.set_unit_prop(unit, "loaded", "yes");
        self.set_unit_prop(unit, "active", active);
        self.set_unit_prop(unit, "sub", sub);
        self.set_unit_prop(unit, "restarts", "0");
        self.set_unit_prop(unit, "startlimit", "no");
        if active == "active" {
            self.set_unit_prop(unit, "inv", "inv-0000");
        }
    }

    pub fn install_native_set(dir: &Path) {
        fs::create_dir_all(dir.join("native")).unwrap();
        for name in ["approval-queue-serve", "approval-queue-notify"] {
            script(&dir.join(name), "exit 0");
        }
        script(&dir.join(NATIVE_BIN_REL), "exit 0");
        let _ = fs::remove_file(dir.join(TERMINAL_BIN_REL));
    }

    pub fn install_terminal_set(dir: &Path) {
        fs::create_dir_all(dir).unwrap();
        let _ = fs::remove_dir_all(dir.join("native"));
        for name in CLIENTS {
            script(&dir.join(name), "exit 1");
        }
    }

    pub fn run_switch_output_with_env(
        &self,
        case: &str,
        path_env: &str,
        extra_env: &[(&str, Option<&str>)],
    ) -> Output {
        let path = self.folder.path();
        let mut cmd = Command::new("sh");
        cmd.current_dir(module_dir())
            .arg("./3.user.systemctl.sh")
            .env("MODULE_DIR", module_dir())
            .env("TEST_ROOT", path)
            .env("PATH", path_env)
            .env("XDG_DATA_HOME", path.join("data"))
            .env("XDG_CACHE_HOME", path.join("cache"))
            .env("XDG_RUNTIME_DIR", path.join("run"))
            .env("XDG_BIN_HOME", &self.bin_home)
            .env("CASE", case);
        for (k, v) in extra_env {
            match v {
                Some(val) => {
                    cmd.env(k, val);
                }
                None => {
                    cmd.env_remove(k);
                }
            }
        }
        cmd.output().unwrap()
    }

    pub fn run_switch_output(&self, case: &str) -> Output {
        let path_env = format!("{}:/usr/bin:/bin", self.folder.path().display());
        self.run_switch_output_with_env(case, &path_env, &[])
    }

    pub fn run_switch_with_path(&self, case: &str, path_env: &str, succeeds: bool) -> Output {
        let output = self.run_switch_output_with_env(case, path_env, &[]);
        assert_eq!(output.status.success(), succeeds, "{case}: {output:?}");
        output
    }

    pub fn run_switch_with_env(
        &self,
        case: &str,
        extra_env: &[(&str, Option<&str>)],
        succeeds: bool,
    ) -> Output {
        let path_env = format!("{}:/usr/bin:/bin", self.folder.path().display());
        let output = self.run_switch_output_with_env(case, &path_env, extra_env);
        assert_eq!(output.status.success(), succeeds, "{case}: {output:?}");
        output
    }

    pub fn run_switch(&self, case: &str, succeeds: bool) -> Output {
        let output = self.run_switch_output(case);
        assert_eq!(output.status.success(), succeeds, "{case}: {output:?}");
        output
    }

    pub fn assert_native_installed(&self, case: &str) {
        let bin = self.root.join("bin");
        assert!(bin.join(NATIVE_BIN_REL).is_file(), "{case}");
        assert!(!bin.join(TERMINAL_BIN_REL).exists(), "{case}");
        for name in [
            "approval-queue-serve",
            "approval-queue-notify",
            NATIVE_BIN_REL,
        ] {
            assert!(
                Command::new(bin.join(name)).status().unwrap().success(),
                "{case}: {name}"
            );
        }
    }

    pub fn assert_terminal_installed(&self, case: &str) {
        let bin = self.root.join("bin");
        assert!(bin.join(TERMINAL_BIN_REL).is_file(), "{case}");
        assert!(!bin.join(NATIVE_BIN_REL).exists(), "{case}");
        for name in ["approval-queue-serve", "approval-queue-notify"] {
            assert!(
                !Command::new(bin.join(name)).status().unwrap().success(),
                "{case}: {name}"
            );
        }
    }

    pub fn run(&self, case: &str, succeeds: bool) {
        self.run_switch(case, succeeds);
        if succeeds {
            self.assert_native_installed(case);
        } else {
            self.assert_terminal_installed(case);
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

    pub fn write_file(&self, name: &str, content: &str) {
        fs::write(self.folder.path().join(name), content).unwrap();
    }

    pub fn hold_shared_launch_lock(&self) -> File {
        let file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.root.join("launch.lock"))
            .unwrap();
        file.lock_shared().unwrap();
        file
    }
}
