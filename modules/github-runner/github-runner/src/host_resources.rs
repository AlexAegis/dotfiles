use std::{
    fs,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};
use rustix::fs::statvfs;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResourceSnapshot {
    pub mem_available_mib: u64,
    pub free_disk_gib: u64,
}

pub trait HostResources {
    fn snapshot(&self) -> Result<ResourceSnapshot>;
}

#[derive(Debug, Clone)]
pub struct SystemHostResources {
    meminfo_path: PathBuf,
    disk_path: PathBuf,
}

impl SystemHostResources {
    #[must_use]
    pub fn new(meminfo_path: PathBuf, disk_path: PathBuf) -> Self {
        Self {
            meminfo_path,
            disk_path,
        }
    }
}

impl HostResources for SystemHostResources {
    fn snapshot(&self) -> Result<ResourceSnapshot> {
        let meminfo = fs::read_to_string(&self.meminfo_path)
            .with_context(|| format!("failed to read {}", self.meminfo_path.display()))?;
        let mem_available_mib = parse_mem_available_mib(&meminfo)?;
        let free_disk_gib = free_disk_gib(&self.disk_path)?;
        Ok(ResourceSnapshot {
            mem_available_mib,
            free_disk_gib,
        })
    }
}

pub fn parse_mem_available_mib(meminfo: &str) -> Result<u64> {
    for line in meminfo.lines() {
        let Some(rest) = line.strip_prefix("MemAvailable:") else {
            continue;
        };
        let Some(kib_str) = rest.split_whitespace().next() else {
            bail!("malformed MemAvailable line in meminfo");
        };
        let kib = kib_str
            .parse::<u64>()
            .with_context(|| format!("invalid MemAvailable value '{kib_str}'"))?;
        return Ok(kib / 1024);
    }
    bail!("MemAvailable entry missing from meminfo")
}

pub fn free_disk_gib(path: &Path) -> Result<u64> {
    let stats = statvfs(path).with_context(|| format!("statvfs failed for {}", path.display()))?;
    let unit = if stats.f_frsize > 0 {
        stats.f_frsize
    } else {
        stats.f_bsize
    };
    let bytes = u128::from(stats.f_bavail).saturating_mul(u128::from(unit));
    let gib = bytes / (1024_u128 * 1024_u128 * 1024_u128);
    Ok(u64::try_from(gib).unwrap_or(u64::MAX))
}

#[must_use]
pub fn disk_probe_dir(var_slots_dir: &Path) -> PathBuf {
    match var_slots_dir.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent.to_path_buf(),
        _ => var_slots_dir.to_path_buf(),
    }
}
