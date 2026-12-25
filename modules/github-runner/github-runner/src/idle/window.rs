use std::{collections::VecDeque, time::Duration};

use super::{
    cpu_sample::CpuSample,
    sample_time::SampleTime,
    signal::{HostState, IdleReading},
};
use crate::config::Config;

pub const SAMPLE_CADENCE: Duration = Duration::from_secs(5);
const MAX_SAMPLE_GAP: Duration = Duration::from_secs(30);
const MAX_SUSPEND: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdleThresholds {
    pub cpu_percent: u32,
    pub peak_percent: u32,
    /// The CPU use below which the first VM may start, `None` for no limit.
    pub first_vm_percent: Option<u32>,
    pub window: Duration,
}

impl From<&Config> for IdleThresholds {
    fn from(config: &Config) -> Self {
        Self {
            cpu_percent: config.idle_cpu_percent,
            peak_percent: config.idle_cpu_peak_percent,
            first_vm_percent: config.first_vm_cpu_percent,
            window: Duration::from_secs(config.idle_window_secs),
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct BusyInterval {
    busy_usec: u128,
    capacity_usec: u128,
}

impl BusyInterval {
    fn exceeds(self, percent: u32) -> bool {
        self.busy_usec * 100 > u128::from(percent) * self.capacity_usec
    }

    fn below(self, percent: u32) -> bool {
        self.busy_usec * 100 < u128::from(percent) * self.capacity_usec
    }
}

#[derive(Debug)]
pub struct IdleWindow {
    thresholds: IdleThresholds,
    cpus: u32,
    samples: VecDeque<CpuSample>,
}

impl IdleWindow {
    #[must_use]
    pub fn new(thresholds: IdleThresholds, cpus: u32) -> Self {
        Self {
            thresholds,
            cpus,
            samples: VecDeque::new(),
        }
    }

    #[must_use]
    pub fn is_due(&self, now: SampleTime) -> bool {
        self.samples.back().is_none_or(|last| {
            now.awake_since(last.at) >= SAMPLE_CADENCE || now.suspended_since(last.at) > MAX_SUSPEND
        })
    }

    pub fn push(&mut self, sample: CpuSample) {
        if let Some(last) = self.samples.back()
            && (sample.at.awake_since(last.at) > MAX_SAMPLE_GAP
                || sample.at.suspended_since(last.at) > MAX_SUSPEND
                || sample.host_usec < last.host_usec
                || sample.vm_usec < last.vm_usec)
        {
            self.samples.clear();
        }
        self.samples.push_back(sample);
        if let Some(horizon) = sample.at.awake.checked_sub(self.thresholds.window) {
            while self
                .samples
                .get(1)
                .is_some_and(|next| next.at.awake <= horizon)
            {
                self.samples.pop_front();
            }
        }
    }

    pub fn clear(&mut self) {
        self.samples.clear();
    }

    #[must_use]
    pub fn reading(&self) -> IdleReading {
        let intervals: Vec<BusyInterval> = self
            .samples
            .iter()
            .zip(self.samples.iter().skip(1))
            .map(|(earlier, later)| self.interval(earlier, later))
            .collect();
        if intervals.is_empty() {
            return IdleReading::default();
        }
        let total = BusyInterval {
            busy_usec: intervals.iter().map(|i| i.busy_usec).sum(),
            capacity_usec: intervals.iter().map(|i| i.capacity_usec).sum(),
        };
        let busy_percent = (total.busy_usec * 100)
            .checked_div(total.capacity_usec)
            .map(|percent| u32::try_from(percent).unwrap_or(u32::MAX));
        let state = if self
            .thresholds
            .first_vm_percent
            .is_some_and(|percent| !total.below(percent))
        {
            HostState::Busy
        } else if !total.below(self.thresholds.cpu_percent) {
            HostState::FirstVmOnly
        } else if intervals
            .iter()
            .any(|interval| interval.exceeds(self.thresholds.peak_percent))
        {
            HostState::CpuPeak
        } else {
            HostState::Idle
        };
        IdleReading {
            state,
            busy_percent,
        }
    }

    fn interval(&self, earlier: &CpuSample, later: &CpuSample) -> BusyInterval {
        let host = later.host_usec.saturating_sub(earlier.host_usec);
        let vm = later.vm_usec.saturating_sub(earlier.vm_usec);
        BusyInterval {
            busy_usec: u128::from(host.saturating_sub(vm)),
            capacity_usec: later.at.awake_since(earlier.at).as_micros() * u128::from(self.cpus),
        }
    }
}
