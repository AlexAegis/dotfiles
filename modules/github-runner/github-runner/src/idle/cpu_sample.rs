use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail};

use super::sample_time::SampleTime;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuSample {
    pub at: SampleTime,
    pub host_usec: u64,
    pub vm_usec: u64,
}

#[derive(Debug, Clone)]
pub struct CgroupCpuReader {
    host_stat: PathBuf,
    vm_stat: PathBuf,
}

impl CgroupCpuReader {
    #[must_use]
    pub fn new(cgroup_root: &Path, vm_slice: &str) -> Self {
        Self {
            host_stat: cgroup_root.join("cpu.stat"),
            vm_stat: cgroup_root
                .join(slice_cgroup_path(vm_slice))
                .join("cpu.stat"),
        }
    }

    pub fn read(&self, at: SampleTime) -> Result<CpuSample> {
        let host_usec = read_usage_usec(&self.host_stat)?;
        let vm_usec = match fs::read_to_string(&self.vm_stat) {
            Ok(text) => parse_usage_usec(&text)
                .with_context(|| format!("invalid {}", self.vm_stat.display()))?,
            Err(err) if err.kind() == ErrorKind::NotFound => 0,
            Err(err) => {
                return Err(err)
                    .with_context(|| format!("failed to read {}", self.vm_stat.display()));
            }
        };
        Ok(CpuSample {
            at,
            host_usec,
            vm_usec,
        })
    }
}

fn read_usage_usec(path: &Path) -> Result<u64> {
    let text =
        fs::read_to_string(path).with_context(|| format!("failed to read {}", path.display()))?;
    parse_usage_usec(&text).with_context(|| format!("invalid {}", path.display()))
}

pub fn parse_usage_usec(cpu_stat: &str) -> Result<u64> {
    cpu_stat
        .lines()
        .find_map(|line| line.strip_prefix("usage_usec "))
        .context("no usage_usec line")?
        .trim()
        .parse()
        .context("usage_usec is not a number")
}

#[must_use]
pub fn slice_cgroup_path(slice: &str) -> PathBuf {
    let name = slice.strip_suffix(".slice").unwrap_or(slice);
    let mut path = PathBuf::new();
    let mut prefix = String::new();
    for part in name.split('-') {
        if !prefix.is_empty() {
            prefix.push('-');
        }
        prefix.push_str(part);
        path.push(format!("{prefix}.slice"));
    }
    path
}

pub fn read_online_cpus(path: &Path) -> Result<u32> {
    let text =
        fs::read_to_string(path).with_context(|| format!("failed to read {}", path.display()))?;
    parse_online_cpus(&text).with_context(|| format!("invalid {}", path.display()))
}

pub fn parse_online_cpus(cpu_list: &str) -> Result<u32> {
    let mut count: u32 = 0;
    for range in cpu_list.trim().split(',') {
        let (start, end) = range.split_once('-').unwrap_or((range, range));
        let (start, end) = (start.parse::<u32>()?, end.parse::<u32>()?);
        if end < start {
            bail!("CPU range {range} ends before it starts");
        }
        count = count.saturating_add(end - start + 1);
    }
    Ok(count)
}
