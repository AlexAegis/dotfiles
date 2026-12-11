#[path = "common/executable_script.rs"]
mod executable_script;

use std::{
    env, fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, atomic::AtomicBool},
    thread,
    time::{Duration, Instant},
};

use github_runner::{
    config::VmSizing,
    vm_launch::{DEFAULT_PASST_EARLY_CHECK, LaunchConfig, run_vm_launch, validate_slot_id},
};
use rustix::process::{Pid, Signal, kill_process};
use signal_hook::{
    consts::signal::{SIGINT, SIGTERM},
    flag,
};
use tempfile::tempdir;

use crate::executable_script::write_executable_out_of_process;

const PID1_HELPER_DIR_ENV: &str = "AEGIS_TEST_VM_LAUNCH_DIR";

fn write_script(path: &Path, body: &str) {
    write_executable_out_of_process(path, &format!("#!/bin/sh\nset -eu\n{body}\n"));
}

fn write_py_script(path: &Path, body: &str) {
    write_executable_out_of_process(path, &format!("#!/usr/bin/env python3\n{body}\n"));
}

fn shell_wait_until_nonempty(path: &Path) -> String {
    format!(
        "i=0\nwhile [ ! -s '{}' ]; do i=$((i + 1)); [ \"$i\" -lt 500 ] || exit 3; sleep 0.02; done",
        path.display()
    )
}

fn base_launch_cfg(dir: &Path, passt: &Path, qemu: &Path) -> LaunchConfig {
    let ovmf_code = dir.join("OVMF_CODE.4m.fd");
    let ovmf_vars = dir.join("OVMF_VARS.4m.fd");
    let ovmf_copy = dir.join("ovmf_vars_copy.fd");
    let overlay = dir.join("overlay.qcow2");
    let seed = dir.join("seed.iso");
    fs::write(&ovmf_code, b"code").unwrap();
    fs::write(&ovmf_vars, b"vars-template").unwrap();
    fs::set_permissions(&ovmf_vars, fs::Permissions::from_mode(0o444)).unwrap();
    fs::write(&overlay, b"overlay").unwrap();
    fs::write(&seed, b"seed").unwrap();
    LaunchConfig {
        slot: "0".to_owned(),
        sizing: VmSizing::default(),
        passt_bin: passt.to_path_buf(),
        qemu_bin: qemu.to_path_buf(),
        ovmf_code,
        ovmf_vars_template: ovmf_vars,
        ovmf_vars_copy: ovmf_copy,
        overlay_path: overlay,
        seed_iso_path: seed,
        passt_early_check: DEFAULT_PASST_EARLY_CHECK,
    }
}

#[test]
fn slot_validation_and_binary_cli_reject_invalid_args() {
    assert!(validate_slot_id("0").is_ok());
    assert!(validate_slot_id("12").is_ok());
    assert!(validate_slot_id("").is_err());
    assert!(validate_slot_id("../0").is_err());
    assert!(validate_slot_id("abc").is_err());

    let bin = env!("CARGO_BIN_EXE_aegis-runner-vm-launch");
    let extra_flag = Command::new(bin)
        .args(["0", "--qemu-bin", "/bin/true"])
        .output()
        .unwrap();
    assert!(!extra_flag.status.success());
    let stderr = String::from_utf8_lossy(&extra_flag.stderr);
    assert!(stderr.contains("usage: aegis-runner-vm-launch <slot>"));
}

#[test]
fn system_launch_config_waits_25_ms_for_an_early_passt_exit() {
    let cfg = LaunchConfig::from_system_env("0").unwrap();
    assert_eq!(cfg.passt_early_check, Duration::from_millis(25));
}

#[test]
fn socketpair_fd_inheritance_makes_ovmf_copy_writable_and_reaps_cleanly() {
    let dir = tempdir().unwrap();
    let passt_bin = dir.path().join("fake-passt.py");
    let qemu_bin = dir.path().join("fake-qemu.py");
    let proof_file = dir.path().join("socketpair-proof");

    write_py_script(
        &passt_bin,
        r#"
import os, sys
args = sys.argv[1:]
assert "--foreground" in args
assert "--map-host-loopback" in args
fd = int(args[args.index("--fd") + 1])
os.write(fd, b"PING")
reply = os.read(fd, 4)
assert reply == b"PONG", f"unexpected reply {reply!r}"
os.close(fd)
"#,
    );
    write_py_script(
        &qemu_bin,
        &format!(
            r#"
import os, sys
args = sys.argv[1:]
netdev = args[args.index("-netdev") + 1]
parts = dict(kv.split("=", 1) for kv in netdev.split(",") if "=" in kv)
assert parts["addr.type"] == "fd"
fd = int(parts["addr.str"])
msg = os.read(fd, 4)
assert msg == b"PING", f"unexpected msg {{msg!r}}"
os.write(fd, b"PONG")
os.close(fd)
with open({proof:?}, "w") as f:
    f.write("OK")
"#,
            proof = proof_file.to_str().unwrap()
        ),
    );

    let cfg = base_launch_cfg(dir.path(), &passt_bin, &qemu_bin);
    let terminate = Arc::new(AtomicBool::new(false));
    let rc = run_vm_launch(&cfg, &terminate).expect("launch must succeed");
    assert_eq!(rc, 0);
    assert_eq!(fs::read_to_string(&proof_file).unwrap(), "OK");
    assert_eq!(fs::read(&cfg.ovmf_vars_copy).unwrap(), b"vars-template");
    assert_eq!(
        fs::metadata(&cfg.ovmf_vars_copy)
            .unwrap()
            .permissions()
            .mode()
            & 0o777,
        0o600
    );
}

#[test]
fn passt_exiting_just_before_clean_qemu_shutdown_still_returns_zero() {
    let dir = tempdir().unwrap();
    let passt_bin = dir.path().join("short-passt.sh");
    let qemu_bin = dir.path().join("trailing-qemu.sh");
    let passt_pid_file = dir.path().join("passt-pid");
    let ready_file = dir.path().join("qemu-ready");

    write_script(
        &passt_bin,
        &format!(
            "printf '%s' \"$$\" >'{}'\n{}\nexit 0",
            passt_pid_file.display(),
            shell_wait_until_nonempty(&ready_file)
        ),
    );
    write_script(
        &qemu_bin,
        &format!(
            "printf ready >'{}'\n{}\npasst_pid=$(cat '{}')\ni=0\nwhile kill -0 \"$passt_pid\" 2>/dev/null; do i=$((i + 1)); [ \"$i\" -lt 500 ] || exit 3; sleep 0.02; done\nexit 0",
            ready_file.display(),
            shell_wait_until_nonempty(&passt_pid_file),
            passt_pid_file.display()
        ),
    );

    let cfg = base_launch_cfg(dir.path(), &passt_bin, &qemu_bin);
    let terminate = Arc::new(AtomicBool::new(false));
    let rc = run_vm_launch(&cfg, &terminate).expect("grace window must observe clean QEMU exit");
    assert_eq!(rc, 0);
}

#[test]
fn early_passt_exit_aborts_launch_before_spawning_qemu() {
    let dir = tempdir().unwrap();
    let passt_bin = dir.path().join("crash-passt.sh");
    let qemu_bin = dir.path().join("marker-qemu.sh");
    let qemu_ran = dir.path().join("qemu-ran");

    write_script(&passt_bin, "sleep 0.3; exit 7");
    write_script(&qemu_bin, &format!("touch '{}'", qemu_ran.display()));

    let mut cfg = base_launch_cfg(dir.path(), &passt_bin, &qemu_bin);
    cfg.passt_early_check = Duration::from_secs(10);
    let terminate = Arc::new(AtomicBool::new(false));
    let err = run_vm_launch(&cfg, &terminate).unwrap_err();
    assert!(err.to_string().contains("passt exited before QEMU launch"));
    assert!(!qemu_ran.exists());
}

#[test]
fn mid_run_passt_crash_terminates_qemu_and_returns_error() {
    let dir = tempdir().unwrap();
    let passt_bin = dir.path().join("mid-crash-passt.sh");
    let qemu_bin = dir.path().join("sleep-until-term-qemu.sh");
    let ready_file = dir.path().join("qemu-ready");
    let term_file = dir.path().join("qemu-termed");

    write_script(
        &passt_bin,
        &format!("{}\nexit 9", shell_wait_until_nonempty(&ready_file)),
    );
    write_script(
        &qemu_bin,
        &format!(
            "trap 'printf termed > \"{}\"; exit 0' TERM\nprintf ready >'{}'\ni=0\nwhile [ \"$i\" -lt 300 ]; do i=$((i + 1)); sleep 0.1; done\nexit 3",
            term_file.display(),
            ready_file.display()
        ),
    );

    let cfg = base_launch_cfg(dir.path(), &passt_bin, &qemu_bin);
    let terminate = Arc::new(AtomicBool::new(false));
    let err = run_vm_launch(&cfg, &terminate).unwrap_err();
    assert!(
        err.to_string().contains("passt exited prematurely"),
        "unexpected error: {err}"
    );
    assert!(ready_file.exists(), "QEMU should have started before crash");
    assert_eq!(fs::read_to_string(&term_file).unwrap(), "termed");
}

#[test]
#[ignore = "invoked as subprocess by sigterm_propagates_to_children_including_as_pid_1"]
fn pid1_launch_helper() {
    let Some(dir_raw) = env::var_os(PID1_HELPER_DIR_ENV) else {
        return;
    };
    let dir = PathBuf::from(dir_raw);
    let cfg = LaunchConfig {
        slot: "0".to_owned(),
        sizing: VmSizing::default(),
        passt_bin: dir.join("sleep-passt.sh"),
        qemu_bin: dir.join("sleep-qemu.sh"),
        ovmf_code: dir.join("OVMF_CODE.4m.fd"),
        ovmf_vars_template: dir.join("OVMF_VARS.4m.fd"),
        ovmf_vars_copy: dir.join("ovmf_vars_copy.fd"),
        overlay_path: dir.join("overlay.qcow2"),
        seed_iso_path: dir.join("seed.iso"),
        passt_early_check: DEFAULT_PASST_EARLY_CHECK,
    };
    let terminate = Arc::new(AtomicBool::new(false));
    flag::register(SIGTERM, Arc::clone(&terminate)).unwrap();
    flag::register(SIGINT, Arc::clone(&terminate)).unwrap();
    let rc = run_vm_launch(&cfg, &terminate).unwrap();
    assert_eq!(rc, 0);
}

#[test]
fn sigterm_propagates_to_children_including_as_pid_1_when_unshare_available() {
    let dir = tempdir().unwrap();
    let passt_bin = dir.path().join("sleep-passt.sh");
    let qemu_bin = dir.path().join("sleep-qemu.sh");
    let ready_file = dir.path().join("qemu-ready");
    let term_file = dir.path().join("qemu-termed");

    write_script(
        &passt_bin,
        "trap 'exit 0' TERM; while :; do sleep 0.1; done",
    );
    write_script(
        &qemu_bin,
        &format!(
            "trap 'printf termed > \"{}\"; exit 0' TERM\ntouch '{}'\nwhile :; do sleep 0.1; done",
            term_file.display(),
            ready_file.display()
        ),
    );
    let _cfg = base_launch_cfg(dir.path(), &passt_bin, &qemu_bin);
    let helper_exe = env::current_exe().unwrap();

    let can_unshare = Command::new("unshare")
        .args(["--user", "--pid", "--fork", "true"])
        .status()
        .is_ok_and(|s| s.success());

    let mut cmd = if can_unshare {
        let mut c = Command::new("unshare");
        c.args(["--user", "--pid", "--fork"]).arg(&helper_exe);
        c
    } else {
        Command::new(&helper_exe)
    };
    cmd.args(["--exact", "pid1_launch_helper", "--ignored"])
        .env(PID1_HELPER_DIR_ENV, dir.path());

    let mut child = cmd.spawn().unwrap();
    let wait_ready = Instant::now() + Duration::from_secs(5);
    while !ready_file.exists() && Instant::now() < wait_ready {
        thread::sleep(Duration::from_millis(20));
    }
    assert!(ready_file.exists(), "fake qemu did not start");

    let start = Instant::now();
    let child_pid = Pid::from_raw(i32::try_from(child.id()).unwrap()).unwrap();
    if can_unshare {
        let pkill_status = Command::new("pkill")
            .args(["-TERM", "-P", &child.id().to_string()])
            .status()
            .unwrap();
        assert!(pkill_status.success(), "pkill did not signal PID 1 child");
    } else {
        kill_process(child_pid, Signal::TERM).unwrap();
    }

    let status = child.wait().unwrap();
    let elapsed = start.elapsed();
    assert!(status.success(), "launcher exited {status} after SIGTERM");
    assert!(elapsed < Duration::from_secs(5), "SIGTERM took {elapsed:?}");
    assert_eq!(fs::read_to_string(&term_file).unwrap(), "termed");
}
