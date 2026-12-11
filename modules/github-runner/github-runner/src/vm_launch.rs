use std::{
    fs,
    os::{
        fd::{AsRawFd, OwnedFd},
        unix::fs::PermissionsExt,
    },
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, bail};
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    io::{FdFlags, fcntl_setfd},
    net::{AddressFamily, SocketFlags, SocketType, socketpair},
    process::{Pid, Signal, kill_process},
};

use crate::config::VmSizing;

const LAUNCH_POLL_INTERVAL: Duration = Duration::from_millis(25);
pub const DEFAULT_PASST_EARLY_CHECK: Duration = Duration::from_millis(25);
const PASST_EARLY_WAIT_GRACE: Duration = Duration::from_secs(1);
const STOP_GRACE: Duration = Duration::from_secs(10);
const PASST_EXIT_GRACE: Duration = Duration::from_secs(3);
const QEMU_TRAILING_EXIT_GRACE: Duration = Duration::from_secs(1);

#[derive(Debug, Clone)]
pub struct LaunchConfig {
    pub slot: String,
    pub sizing: VmSizing,
    pub passt_bin: PathBuf,
    pub qemu_bin: PathBuf,
    pub ovmf_code: PathBuf,
    pub ovmf_vars_template: PathBuf,
    pub ovmf_vars_copy: PathBuf,
    pub overlay_path: PathBuf,
    pub seed_iso_path: PathBuf,
    pub passt_early_check: Duration,
}

impl LaunchConfig {
    pub fn from_system_env(slot: &str) -> Result<Self> {
        validate_slot_id(slot)?;
        let sizing = VmSizing::from_env()?;
        Ok(Self {
            slot: slot.to_owned(),
            sizing,
            passt_bin: PathBuf::from("/usr/bin/passt"),
            qemu_bin: PathBuf::from("/usr/bin/qemu-system-x86_64"),
            ovmf_code: PathBuf::from("/usr/share/edk2/x64/OVMF_CODE.4m.fd"),
            ovmf_vars_template: PathBuf::from("/usr/share/edk2/x64/OVMF_VARS.4m.fd"),
            ovmf_vars_copy: PathBuf::from("/tmp/ovmf_vars.fd"),
            overlay_path: PathBuf::from(format!(
                "/var/lib/aegis-runner/slots/{slot}/overlay.qcow2"
            )),
            seed_iso_path: PathBuf::from(format!("/run/aegis-runner/slots/{slot}/seed.iso")),
            passt_early_check: DEFAULT_PASST_EARLY_CHECK,
        })
    }
}

pub fn validate_slot_id(slot: &str) -> Result<()> {
    if slot.is_empty() || !slot.bytes().all(|b| b.is_ascii_digit()) {
        bail!("invalid VM slot identifier '{slot}': expected ASCII digits only");
    }
    Ok(())
}

#[must_use]
pub fn generate_local_mac(slot: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0_u128, |dur| dur.as_nanos());
    let slot_num: u128 = slot.parse().unwrap_or(0);
    let pid = u128::from(std::process::id());
    let mix = nanos ^ (pid.wrapping_shl(17)) ^ (slot_num.wrapping_mul(0x9E37_79B9));
    let b3 = ((mix >> 16) & 0xFF) as u8;
    let b4 = ((mix >> 8) & 0xFF) as u8;
    let b5 = (mix & 0xFF) as u8;
    format!("52:54:00:{b3:02x}:{b4:02x}:{b5:02x}")
}

pub fn run_vm_launch(cfg: &LaunchConfig, terminate: &Arc<AtomicBool>) -> Result<i32> {
    validate_slot_id(&cfg.slot)?;
    cfg.sizing.validate()?;
    fs::copy(&cfg.ovmf_vars_template, &cfg.ovmf_vars_copy).with_context(|| {
        format!(
            "failed to copy OVMF vars from {} to {}",
            cfg.ovmf_vars_template.display(),
            cfg.ovmf_vars_copy.display()
        )
    })?;
    fs::set_permissions(&cfg.ovmf_vars_copy, fs::Permissions::from_mode(0o600))
        .with_context(|| format!("failed to chmod 0600 {}", cfg.ovmf_vars_copy.display()))?;

    let (passt_fd, qemu_fd) = socketpair(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::CLOEXEC,
        None,
    )
    .context("socketpair(AF_UNIX, SOCK_STREAM) failed")?;

    let mut passt = spawn_passt(cfg, passt_fd)?;
    if let Some(early_rc) = check_passt_early_exit(&mut passt, &qemu_fd, cfg.passt_early_check)? {
        bail!("passt exited before QEMU launch (exit {early_rc})");
    }

    if terminate.load(Ordering::Acquire) {
        terminate_child(&mut passt, PASST_EXIT_GRACE);
        return Ok(0);
    }

    let mut qemu = match spawn_qemu(cfg, qemu_fd) {
        Ok(child) => child,
        Err(err) => {
            terminate_child(&mut passt, PASST_EXIT_GRACE);
            return Err(err);
        }
    };

    monitor_children(&mut passt, &mut qemu, terminate)
}

fn spawn_passt(cfg: &LaunchConfig, passt_fd: OwnedFd) -> Result<Child> {
    fcntl_setfd(&passt_fd, FdFlags::empty()).context("failed to clear FD_CLOEXEC for passt")?;
    let raw_fd = passt_fd.as_raw_fd();
    let child = Command::new(&cfg.passt_bin)
        .args([
            "--foreground",
            "--fd",
            &raw_fd.to_string(),
            "--address",
            "10.0.2.15/24",
            "--gateway",
            "10.0.2.2",
            "--ipv4-only",
            "--tcp-ports",
            "none",
            "--udp-ports",
            "none",
            "--map-host-loopback",
            "none",
            "--map-guest-addr",
            "none",
            "--no-map-gw",
            "--dns",
            "1.1.1.1",
            "--dns",
            "9.9.9.9",
            "--search",
            "none",
        ])
        .spawn()
        .with_context(|| format!("failed to spawn {}", cfg.passt_bin.display()))?;
    drop(passt_fd);
    Ok(child)
}

fn check_passt_early_exit(
    passt: &mut Child,
    qemu_fd: &OwnedFd,
    window: Duration,
) -> Result<Option<i32>> {
    let mut fds = [PollFd::new(qemu_fd, PollFlags::HUP | PollFlags::ERR)];
    let timeout = Timespec {
        tv_sec: i64::try_from(window.as_secs()).unwrap_or(i64::MAX),
        tv_nsec: i64::from(window.subsec_nanos()),
    };
    let _ = poll(&mut fds, Some(&timeout));
    if let Some(status) = passt.try_wait().context("failed to poll passt exit")? {
        return Ok(Some(status.code().unwrap_or(1)));
    }
    if fds[0].revents().intersects(PollFlags::HUP | PollFlags::ERR) {
        let code = wait_or_kill_status(passt, PASST_EARLY_WAIT_GRACE);
        return Ok(Some(code));
    }
    Ok(None)
}

fn spawn_qemu(cfg: &LaunchConfig, qemu_fd: OwnedFd) -> Result<Child> {
    fcntl_setfd(&qemu_fd, FdFlags::empty()).context("failed to clear FD_CLOEXEC for QEMU")?;
    let raw_fd = qemu_fd.as_raw_fd();
    let mac = generate_local_mac(&cfg.slot);
    let ovmf_code = format!(
        "if=pflash,format=raw,readonly=on,file={}",
        display_path(&cfg.ovmf_code)?
    );
    let ovmf_vars = format!(
        "if=pflash,format=raw,file={}",
        display_path(&cfg.ovmf_vars_copy)?
    );
    let overlay = format!(
        "if=virtio,format=qcow2,file={}",
        display_path(&cfg.overlay_path)?
    );
    let seed = format!(
        "if=virtio,format=raw,readonly=on,file={}",
        display_path(&cfg.seed_iso_path)?
    );
    let netdev = format!("stream,id=net0,server=off,addr.type=fd,addr.str={raw_fd}");
    let nic = format!("virtio-net-pci,netdev=net0,mac={mac}");
    let child = Command::new(&cfg.qemu_bin)
        .args([
            "-enable-kvm",
            "-cpu",
            "host",
            "-smp",
            &cfg.sizing.vcpus.to_string(),
            "-m",
            &cfg.sizing.ram_mib.to_string(),
            "-machine",
            "q35",
            "-no-reboot",
            "-nodefaults",
            "-nographic",
            "-serial",
            "stdio",
            "-device",
            "virtio-rng-pci",
            "-drive",
            &ovmf_code,
            "-drive",
            &ovmf_vars,
            "-drive",
            &overlay,
            "-drive",
            &seed,
            "-netdev",
            &netdev,
            "-device",
            &nic,
            "-sandbox",
            "on,obsolete=deny,elevateprivileges=deny,spawn=deny,resourcecontrol=deny",
        ])
        .spawn()
        .with_context(|| format!("failed to spawn {}", cfg.qemu_bin.display()))?;
    drop(qemu_fd);
    Ok(child)
}

fn display_path(path: &Path) -> Result<&str> {
    path.to_str()
        .with_context(|| format!("non-UTF-8 path {}", path.display()))
}

fn monitor_children(
    passt: &mut Child,
    qemu: &mut Child,
    terminate: &Arc<AtomicBool>,
) -> Result<i32> {
    loop {
        if terminate.load(Ordering::Acquire) {
            signal_term(qemu);
            signal_term(passt);
            wait_or_kill(qemu, STOP_GRACE);
            wait_or_kill(passt, PASST_EXIT_GRACE);
            return Ok(0);
        }
        if let Some(status) = qemu.try_wait().context("failed to poll QEMU status")? {
            wait_or_kill_after_eof(passt, PASST_EXIT_GRACE);
            return Ok(status.code().unwrap_or(1));
        }
        if let Some(status) = passt.try_wait().context("failed to poll passt")? {
            let grace_deadline = Instant::now() + QEMU_TRAILING_EXIT_GRACE;
            loop {
                if terminate.load(Ordering::Acquire) {
                    terminate_child(qemu, STOP_GRACE);
                    return Ok(0);
                }
                if let Some(qemu_status) = qemu.try_wait().context("failed to poll QEMU status")? {
                    return Ok(qemu_status.code().unwrap_or(1));
                }
                if Instant::now() >= grace_deadline {
                    break;
                }
                thread::sleep(LAUNCH_POLL_INTERVAL);
            }
            terminate_child(qemu, STOP_GRACE);
            bail!(
                "passt exited prematurely (status {:?}) while QEMU was still running",
                status.code()
            );
        }
        thread::sleep(LAUNCH_POLL_INTERVAL);
    }
}

fn signal_term(child: &Child) {
    if let Ok(raw_pid) = i32::try_from(child.id())
        && let Some(pid) = Pid::from_raw(raw_pid)
    {
        let _ = kill_process(pid, Signal::TERM);
    }
}

fn terminate_child(child: &mut Child, grace: Duration) {
    signal_term(child);
    wait_or_kill(child, grace);
}

fn wait_or_kill_after_eof(child: &mut Child, grace: Duration) {
    let deadline = Instant::now() + grace;
    while Instant::now() < deadline {
        if child.try_wait().ok().flatten().is_some() {
            return;
        }
        thread::sleep(LAUNCH_POLL_INTERVAL);
    }
    terminate_child(child, Duration::from_secs(2));
}

fn wait_or_kill(child: &mut Child, grace: Duration) {
    let _ = wait_or_kill_status(child, grace);
}

fn wait_or_kill_status(child: &mut Child, grace: Duration) -> i32 {
    let deadline = Instant::now() + grace;
    while Instant::now() < deadline {
        if let Ok(Some(status)) = child.try_wait() {
            return status.code().unwrap_or(1);
        }
        thread::sleep(LAUNCH_POLL_INTERVAL);
    }
    let _ = child.kill();
    child
        .wait()
        .ok()
        .and_then(|status| status.code())
        .unwrap_or(1)
}
