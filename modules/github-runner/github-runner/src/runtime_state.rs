use std::{
    fmt,
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::Path,
    process,
};

use anyhow::{Context, Result, bail};
use rustix::fs::{FlockOperation, flock};
use serde::{Deserialize, Serialize};

use crate::{
    idle::{gate::QueueWait, signal::IdleReading},
    slot::state::{RunningJob, SlotState, SupervisorMode},
};

pub const STATUS_FORMAT_VERSION: u32 = 1;

#[derive(Debug)]
pub struct FileLock {
    _file: File,
}

impl FileLock {
    pub fn acquire(lock_path: &Path, label: &str) -> Result<Self> {
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .mode(0o600)
            .open(lock_path)
            .with_context(|| format!("failed to open lock file {}", lock_path.display()))?;
        if let Err(err) = flock(&file, FlockOperation::NonBlockingLockExclusive) {
            if err == rustix::io::Errno::WOULDBLOCK || err == rustix::io::Errno::AGAIN {
                bail!("{label} {} is already held", lock_path.display());
            }
            return Err(err).with_context(|| format!("flock failed on {}", lock_path.display()));
        }
        Ok(Self { _file: file })
    }
}

#[derive(Debug)]
pub struct SupervisorLock {
    _lock: FileLock,
}

impl SupervisorLock {
    pub fn acquire(lock_path: &Path) -> Result<Self> {
        Ok(Self {
            _lock: FileLock::acquire(lock_path, "supervisor lock")?,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotStatusSummary {
    pub slot: usize,
    pub state: String,
    pub repo: Option<String>,
    pub runner_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job: Option<RunningJob>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failures: Option<u32>,
}

/// The mode of the status file: the mode of the supervisor, or `Starting`
/// until its startup ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StatusMode {
    Starting,
    Active,
    Draining,
    ShuttingDown,
}

impl StatusMode {
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Active => SupervisorMode::Active.as_str(),
            Self::Draining => SupervisorMode::Draining.as_str(),
            Self::ShuttingDown => SupervisorMode::ShuttingDown.as_str(),
        }
    }
}

impl From<SupervisorMode> for StatusMode {
    fn from(mode: SupervisorMode) -> Self {
        match mode {
            SupervisorMode::Active => Self::Active,
            SupervisorMode::Draining => Self::Draining,
            SupervisorMode::ShuttingDown => Self::ShuttingDown,
        }
    }
}

impl fmt::Display for StatusMode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IdleStatus {
    pub host_state: String,
    pub host_busy_percent: Option<u32>,
    pub waiting_jobs: usize,
    pub oldest_waiting_job_age_secs: Option<u64>,
}

impl IdleStatus {
    #[must_use]
    pub fn new(reading: IdleReading, wait: Option<QueueWait>) -> Self {
        Self {
            host_state: reading.state.as_str().to_owned(),
            host_busy_percent: reading.busy_percent,
            waiting_jobs: wait.map_or(0, |wait| wait.waiting_jobs),
            oldest_waiting_job_age_secs: wait.and_then(|wait| wait.oldest_age_secs),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusSnapshot {
    pub format_version: u32,
    pub pid: u32,
    pub mode: StatusMode,
    pub updated_unix_secs: u64,
    pub base_image_age_warning: bool,
    #[serde(default)]
    pub drain_only_signal: bool,
    #[serde(default)]
    pub idle: IdleStatus,
    pub slots: Vec<SlotStatusSummary>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StatusFile {
    Missing,
    Valid(StatusSnapshot),
    Corrupt(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Untrusted {
    NoMainProcess,
    Missing,
    OtherPid(u32),
    Corrupt(String),
}

/// The snapshot of a status file that speaks for the main process `main_pid`.
pub fn trusted_snapshot(file: &StatusFile, main_pid: u32) -> Result<&StatusSnapshot, Untrusted> {
    if main_pid == 0 {
        return Err(Untrusted::NoMainProcess);
    }
    match file {
        StatusFile::Valid(snapshot) if snapshot.pid == main_pid => Ok(snapshot),
        StatusFile::Valid(snapshot) => Err(Untrusted::OtherPid(snapshot.pid)),
        StatusFile::Missing => Err(Untrusted::Missing),
        StatusFile::Corrupt(reason) => Err(Untrusted::Corrupt(reason.clone())),
    }
}

impl StatusSnapshot {
    #[must_use]
    pub fn from_supervisor(
        mode: StatusMode,
        slots: &[SlotState],
        updated_unix_secs: u64,
        base_image_age_warning: bool,
        idle: IdleStatus,
    ) -> Self {
        let summaries = slots
            .iter()
            .enumerate()
            .map(|(slot, state)| {
                let runner = state.runner();
                let repo = match state {
                    SlotState::Starting { repo, .. } => Some(repo),
                    _ => runner.map(|entry| &entry.repo),
                };
                SlotStatusSummary {
                    slot,
                    state: state.name().to_owned(),
                    repo: repo.map(ToString::to_string),
                    runner_name: runner.map(|entry| entry.runner_name.clone()),
                    job: match state {
                        SlotState::Running { job, .. } => job.clone(),
                        _ => None,
                    },
                    failures: state.failures(),
                }
            })
            .collect();
        Self {
            format_version: STATUS_FORMAT_VERSION,
            pid: process::id(),
            mode,
            updated_unix_secs,
            base_image_age_warning,
            drain_only_signal: true,
            idle,
            slots: summaries,
        }
    }
}

pub fn write_status_atomic(path: &Path, snapshot: &StatusSnapshot) -> Result<()> {
    let encoded = serde_json::to_vec_pretty(snapshot).context("failed to serialize status")?;
    let file_name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("status.json");
    let tmp_path = path.with_file_name(format!(".{file_name}.{}.tmp", process::id()));
    let write_res = (|| -> Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o644)
            .open(&tmp_path)
            .with_context(|| format!("failed to open temp status {}", tmp_path.display()))?;
        file.write_all(&encoded)?;
        file.sync_data()?;
        fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o644))?;
        fs::rename(&tmp_path, path)
            .with_context(|| format!("failed to rename status file into {}", path.display()))?;
        Ok(())
    })();
    if write_res.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    write_res
}

pub fn read_status(path: &Path) -> Result<StatusFile> {
    let content = match fs::read_to_string(path) {
        Ok(content) => content,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(StatusFile::Missing),
        Err(err) => return Err(err).with_context(|| format!("failed to read {}", path.display())),
    };
    let parsed: StatusSnapshot = match serde_json::from_str(&content) {
        Ok(parsed) => parsed,
        Err(err) => return Ok(StatusFile::Corrupt(err.to_string())),
    };
    if parsed.format_version != STATUS_FORMAT_VERSION {
        return Ok(StatusFile::Corrupt(format!(
            "unsupported status format_version {} (expected {STATUS_FORMAT_VERSION})",
            parsed.format_version
        )));
    }
    Ok(StatusFile::Valid(parsed))
}

pub fn remove_status(path: &Path) {
    match fs::remove_file(path) {
        Ok(()) => {}
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => eprintln!("aegis-runner: failed to remove {}: {err}", path.display()),
    }
}
