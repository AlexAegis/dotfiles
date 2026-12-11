use std::path::Path;

use anyhow::Result;

use super::{
    cpu_sample::{CgroupCpuReader, read_online_cpus},
    sample_time::SampleTime,
    signal::{HostState, IdleReading, IdleSignal},
    window::{IdleThresholds, IdleWindow},
};
use crate::systemd_units::VM_SLICE_UNIT;

pub struct CgroupIdleSignal {
    reader: CgroupCpuReader,
    window: IdleWindow,
    read_failed: bool,
    clock: Box<dyn Fn() -> SampleTime>,
}

impl CgroupIdleSignal {
    pub fn new(cgroup_root: &Path, online_cpus: &Path, thresholds: IdleThresholds) -> Result<Self> {
        Self::with_clock(
            cgroup_root,
            online_cpus,
            thresholds,
            Box::new(SampleTime::now),
        )
    }

    pub fn with_clock(
        cgroup_root: &Path,
        online_cpus: &Path,
        thresholds: IdleThresholds,
        clock: Box<dyn Fn() -> SampleTime>,
    ) -> Result<Self> {
        let cpus = read_online_cpus(online_cpus)?;
        Ok(Self {
            reader: CgroupCpuReader::new(cgroup_root, VM_SLICE_UNIT),
            window: IdleWindow::new(thresholds, cpus),
            read_failed: false,
            clock,
        })
    }
}

impl IdleSignal for CgroupIdleSignal {
    fn observe(&mut self) -> IdleReading {
        let now = (self.clock)();
        if self.window.is_due(now) {
            match self.reader.read(now) {
                Ok(sample) => {
                    self.read_failed = false;
                    self.window.push(sample);
                }
                Err(err) => {
                    if !self.read_failed {
                        eprintln!("aegis-runner: CPU usage read failed: {err:#}");
                    }
                    self.read_failed = true;
                    self.window.clear();
                }
            }
        }
        if self.read_failed {
            return IdleReading {
                state: HostState::Unreadable,
                busy_percent: None,
            };
        }
        self.window.reading()
    }
}
