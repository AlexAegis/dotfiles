#[path = "common/executable_script.rs"]
mod executable_script;

use std::{
    fs::{self, OpenOptions},
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::Path,
    process::Command,
    thread,
    time::{Duration, Instant},
};

use github_runner::{
    runtime_state::{
        IdleStatus, StatusFile, StatusSnapshot, SupervisorLock, Untrusted, read_status,
        remove_status, trusted_snapshot, write_status_atomic,
    },
    slot::state::{SlotState, SupervisorMode},
    slot_files::{FsSlotStorage, SlotPaths, SlotStorage, ensure_slot_dir},
};
use tempfile::tempdir;

use crate::executable_script::write_executable_out_of_process;

fn write_stub_script(path: &Path, body: &str) {
    write_executable_out_of_process(path, &format!("#!/bin/sh\nset -eu\n{body}\n"));
}

#[test]
fn slot_files_preserves_setgid_passes_disk_size_and_sets_modes() {
    let dir = tempdir().unwrap();
    let run_slots = dir.path().join("run-slots");
    let var_slots = dir.path().join("var-slots");
    let base_img = dir.path().join("base.qcow2");
    fs::create_dir(&run_slots).unwrap();
    fs::create_dir(&var_slots).unwrap();
    fs::set_permissions(&run_slots, fs::Permissions::from_mode(0o2750)).unwrap();
    fs::set_permissions(&var_slots, fs::Permissions::from_mode(0o2750)).unwrap();
    fs::write(&base_img, b"fake-base").unwrap();

    let qemu_log = dir.path().join("qemu-img.args");
    let xorriso_log = dir.path().join("xorriso.args");
    let qemu_stub = dir.path().join("fake-qemu-img");
    let xorriso_stub = dir.path().join("fake-xorriso");
    write_stub_script(
        &qemu_stub,
        &format!(
            "printf '%s\\n' \"$*\" > '{}'\nprev=''\nlast=''\nfor arg in \"$@\"; do prev=\"$last\"; last=\"$arg\"; done\ncase \"$last\" in *G) out=\"$prev\" ;; *) out=\"$last\" ;; esac\nprintf 'overlay' > \"$out\"",
            qemu_log.display()
        ),
    );
    write_stub_script(
        &xorriso_stub,
        &format!(
            "printf '%s\\n' \"$*\" > '{}'\nout=''\nwhile [ \"$#\" -gt 0 ]; do\n  if [ \"$1\" = '-output' ]; then out=\"$2\"; shift 2; continue; fi\n  stage=\"$1\"; shift\ndone\ncat \"$stage/jitconfig\" > \"$out\"",
            xorriso_log.display()
        ),
    );

    let storage = FsSlotStorage::with_tools(
        SlotPaths {
            run_slots_dir: run_slots.clone(),
            var_slots_dir: var_slots.clone(),
            base_image: base_img,
        },
        qemu_stub,
        xorriso_stub,
    );

    assert!(storage.prepare_slot(0, "secret-jit", 39).is_err());

    storage.prepare_slot(0, "secret-jit-40", 40).unwrap();
    let args_40 = fs::read_to_string(&qemu_log).unwrap();
    assert!(
        !args_40.contains("40G"),
        "40G default must not resize: {args_40}"
    );
    let run_slot_meta = fs::symlink_metadata(run_slots.join("0")).unwrap();
    let var_slot_meta = fs::symlink_metadata(var_slots.join("0")).unwrap();
    assert_ne!(run_slot_meta.mode() & 0o2000, 0);
    assert_ne!(var_slot_meta.mode() & 0o2000, 0);
    assert_eq!(run_slot_meta.gid(), fs::metadata(&run_slots).unwrap().gid());
    assert_eq!(
        fs::metadata(var_slots.join("0/overlay.qcow2"))
            .unwrap()
            .mode()
            & 0o777,
        0o660
    );
    assert_eq!(
        fs::metadata(run_slots.join("0/seed.iso")).unwrap().mode() & 0o777,
        0o440
    );
    assert!(!run_slots.join("0/.stage-jit").exists());
    let xorriso_args = fs::read_to_string(&xorriso_log).unwrap();
    assert!(xorriso_args.contains("-volid AEGISJIT"));
    assert_eq!(
        fs::read_to_string(run_slots.join("0/seed.iso"))
            .unwrap()
            .trim(),
        "secret-jit-40"
    );

    storage.prepare_slot(1, "secret-jit-60", 60).unwrap();
    let args_60 = fs::read_to_string(&qemu_log).unwrap();
    assert!(
        args_60.trim_end().ends_with(" 60G"),
        "expected 60G arg: {args_60}"
    );

    storage.clean_slot(0).unwrap();
    assert!(!run_slots.join("0").exists());
    assert!(!var_slots.join("0").exists());

    storage.sweep_all_slots().unwrap();
    assert!(!run_slots.join("1").exists());
    assert!(!var_slots.join("1").exists());
}

#[test]
fn ensure_slot_dir_rejects_parent_without_setgid() {
    let dir = tempdir().unwrap();
    let plain = dir.path().join("plain");
    fs::create_dir(&plain).unwrap();
    fs::set_permissions(&plain, fs::Permissions::from_mode(0o750)).unwrap();
    assert!(ensure_slot_dir(&plain, 0).is_err());
}

#[test]
fn dual_process_flock_blocks_run_and_reconcile_without_sweeping_slots() {
    let dir = tempdir().unwrap();
    let lock_path = dir.path().join("supervisor.lock");
    let run_slots = dir.path().join("run-slots");
    let var_slots = dir.path().join("var-slots");
    fs::create_dir_all(run_slots.join("0")).unwrap();
    fs::create_dir_all(var_slots.join("0")).unwrap();
    fs::write(run_slots.join("0/marker"), b"keep-me").unwrap();
    fs::write(var_slots.join("0/marker"), b"keep-me").unwrap();

    let bin = env!("CARGO_BIN_EXE_aegis-runner");
    let held = SupervisorLock::acquire(&lock_path).expect("parent must acquire lock");

    let run_blocked = Command::new(bin)
        .args([
            "run",
            "--lock",
            lock_path.to_str().unwrap(),
            "--config",
            "/nonexistent/aegis-config.toml",
        ])
        .output()
        .unwrap();
    assert!(!run_blocked.status.success());
    let run_stderr = String::from_utf8_lossy(&run_blocked.stderr);
    assert!(
        run_stderr.contains("already held"),
        "expected lock contention error for run, got: {run_stderr}"
    );

    let reconcile_blocked = Command::new(bin)
        .args([
            "reconcile",
            "--lock",
            lock_path.to_str().unwrap(),
            "--run-slots",
            run_slots.to_str().unwrap(),
            "--var-slots",
            var_slots.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!reconcile_blocked.status.success());
    let rec_stderr = String::from_utf8_lossy(&reconcile_blocked.stderr);
    assert!(
        rec_stderr.contains("already held"),
        "expected lock contention error for reconcile, got: {rec_stderr}"
    );
    assert!(run_slots.join("0/marker").exists());
    assert!(var_slots.join("0/marker").exists());
    drop(held);

    let fifo_path = dir.path().join("config.fifo");
    let mkfifo_status = Command::new("mkfifo").arg(&fifo_path).status().unwrap();
    assert!(mkfifo_status.success());

    let mut run_child = Command::new(bin)
        .args([
            "run",
            "--lock",
            lock_path.to_str().unwrap(),
            "--config",
            fifo_path.to_str().unwrap(),
            "--run-slots",
            run_slots.to_str().unwrap(),
            "--var-slots",
            var_slots.to_str().unwrap(),
        ])
        .spawn()
        .unwrap();

    let deadline = Instant::now() + Duration::from_secs(5);
    let mut locked_by_child = false;
    while Instant::now() < deadline {
        if SupervisorLock::acquire(&lock_path).is_err() {
            locked_by_child = true;
            break;
        }
        thread::sleep(Duration::from_millis(20));
    }
    assert!(locked_by_child, "child aegis-runner run did not take lock");

    let concurrent_reconcile = Command::new(bin)
        .args([
            "reconcile",
            "--lock",
            lock_path.to_str().unwrap(),
            "--run-slots",
            run_slots.to_str().unwrap(),
            "--var-slots",
            var_slots.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!concurrent_reconcile.status.success());
    let concurrent_stderr = String::from_utf8_lossy(&concurrent_reconcile.stderr);
    assert!(
        concurrent_stderr.contains("already held"),
        "expected concurrent reconcile lock error, got: {concurrent_stderr}"
    );
    assert!(run_slots.join("0/marker").exists());
    assert!(var_slots.join("0/marker").exists());

    let writer = OpenOptions::new().write(true).open(&fifo_path).unwrap();
    drop(writer);
    let run_status = run_child.wait().unwrap();
    assert!(!run_status.success());
}

#[test]
fn status_snapshot_validates_format_version_corrupt_json_and_missing_state() {
    let dir = tempdir().unwrap();
    let status_path = dir.path().join("status.json");
    let lock_path = dir.path().join("supervisor.lock");
    let _held = SupervisorLock::acquire(&lock_path).unwrap();

    assert_eq!(read_status(&status_path).unwrap(), StatusFile::Missing);

    let snap = StatusSnapshot::from_supervisor(
        SupervisorMode::Active.into(),
        &[SlotState::Idle, SlotState::Idle],
        1_700_000_000,
        false,
        IdleStatus::default(),
    );
    write_status_atomic(&status_path, &snap).unwrap();
    assert_eq!(
        read_status(&status_path).unwrap(),
        StatusFile::Valid(snap.clone())
    );

    let mut wrong_version = snap;
    wrong_version.format_version = 2;
    write_status_atomic(&status_path, &wrong_version).unwrap();
    assert!(matches!(
        read_status(&status_path).unwrap(),
        StatusFile::Corrupt(msg) if msg.contains("format_version 2")
    ));

    fs::write(&status_path, b"{not-json").unwrap();
    assert!(matches!(
        read_status(&status_path).unwrap(),
        StatusFile::Corrupt(_)
    ));

    remove_status(&status_path);
    assert_eq!(read_status(&status_path).unwrap(), StatusFile::Missing);
}

#[test]
fn should_trust_only_a_valid_status_file_of_the_main_process() {
    let snap = StatusSnapshot::from_supervisor(
        SupervisorMode::Active.into(),
        &[SlotState::Idle],
        1_700_000_000,
        false,
        IdleStatus::default(),
    );
    let main_pid = snap.pid;
    let valid = StatusFile::Valid(snap.clone());
    assert_eq!(trusted_snapshot(&valid, main_pid), Ok(&snap));
    assert_eq!(trusted_snapshot(&valid, 0), Err(Untrusted::NoMainProcess));
    assert_eq!(
        trusted_snapshot(&StatusFile::Missing, main_pid),
        Err(Untrusted::Missing)
    );
    assert_eq!(
        trusted_snapshot(&valid, main_pid + 1),
        Err(Untrusted::OtherPid(main_pid))
    );
    assert_eq!(
        trusted_snapshot(&StatusFile::Corrupt("bad json".to_owned()), main_pid),
        Err(Untrusted::Corrupt("bad json".to_owned()))
    );
}
