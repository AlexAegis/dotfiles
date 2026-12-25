use std::{fs, path::Path, time::Duration};

use github_runner::idle::{sample_time::SampleTime, window::IdleThresholds};
use tempfile::{TempDir, tempdir};

pub const CPUS: u32 = 32;
pub const HOST_BASE_USEC: u64 = 972_276_799_851;
const CADENCE_USEC: u64 = 5_000_000;
const AWAKE_BASE: Duration = Duration::from_hours(20);
const BOOT_BASE: Duration = Duration::from_hours(24);

pub fn thresholds() -> IdleThresholds {
    IdleThresholds {
        cpu_percent: 25,
        peak_percent: 50,
        first_vm_percent: Some(40),
        window: Duration::from_secs(100),
    }
}

pub fn busy_usec(percent: u64) -> u64 {
    CADENCE_USEC * u64::from(CPUS) * percent / 100
}

pub fn awake_for(elapsed: Duration, suspended: Duration) -> SampleTime {
    SampleTime {
        awake: AWAKE_BASE + elapsed,
        since_boot: BOOT_BASE + elapsed + suspended,
    }
}

pub fn write_cpu_stat_raw(dir: &Path, content: &str) {
    fs::create_dir_all(dir).unwrap();
    let tmp = dir.join(".cpu.stat.tmp");
    fs::write(&tmp, content).unwrap();
    fs::rename(&tmp, dir.join("cpu.stat")).unwrap();
}

pub fn write_cpu_stat(dir: &Path, usage_usec: u64) {
    write_cpu_stat_raw(
        dir,
        &format!("usage_usec {usage_usec}\nuser_usec 1\nsystem_usec 1\n"),
    );
}

pub fn cgroup_root() -> TempDir {
    let root = tempdir().unwrap();
    write_cpu_stat(root.path(), HOST_BASE_USEC);
    fs::write(root.path().join("online"), "0-31\n").unwrap();
    root
}
