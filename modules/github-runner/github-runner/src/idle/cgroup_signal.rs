use std::{
    path::Path,
    sync::{
        Arc, Condvar, Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

use anyhow::{Context, Result, bail};

use super::{
    cpu_sample::{CgroupCpuReader, read_online_cpus},
    sample_time::SampleTime,
    signal::{HostState, IdleReading, IdleSignal},
    window::{IdleThresholds, IdleWindow},
};
use crate::systemd_units::VM_SLICE_UNIT;

const BACKGROUND_TICK: Duration = Duration::from_secs(1);

struct SamplerCore {
    reader: CgroupCpuReader,
    window: IdleWindow,
    read_failed: bool,
}

impl SamplerCore {
    fn new(cgroup_root: &Path, thresholds: IdleThresholds, cpus: u32) -> Self {
        Self {
            reader: CgroupCpuReader::new(cgroup_root, VM_SLICE_UNIT),
            window: IdleWindow::new(thresholds, cpus),
            read_failed: false,
        }
    }

    fn sample_if_due(&mut self, now: SampleTime) {
        if self.window.is_due(now) {
            match self.reader.read(now) {
                Ok(sample) => {
                    self.read_failed = false;
                    self.window.push(sample);
                }
                Err(err) => {
                    let was_failed = self.read_failed;
                    self.read_failed = true;
                    self.window.clear();
                    if !was_failed {
                        eprintln!("aegis-runner: CPU usage read failed: {err:#}");
                    }
                }
            }
        }
    }

    fn reading(&self) -> IdleReading {
        if self.read_failed {
            return IdleReading {
                state: HostState::Unreadable,
                busy_percent: None,
            };
        }
        self.window.reading()
    }
}

struct BackgroundState {
    core: SamplerCore,
    clock: Box<dyn Fn() -> SampleTime + Send>,
    stopped: bool,
}

struct SharedSampler {
    state: Mutex<BackgroundState>,
    wake: Condvar,
    poison_logged: AtomicBool,
}

pub struct CgroupIdleSignal {
    shared: Arc<SharedSampler>,
    thread: Option<JoinHandle<()>>,
}

impl CgroupIdleSignal {
    pub fn new(cgroup_root: &Path, online_cpus: &Path, thresholds: IdleThresholds) -> Result<Self> {
        Self::spawn_with_clock(
            cgroup_root,
            online_cpus,
            thresholds,
            Box::new(SampleTime::now),
            BACKGROUND_TICK,
        )
    }

    pub fn spawn_with_clock(
        cgroup_root: &Path,
        online_cpus: &Path,
        thresholds: IdleThresholds,
        clock: Box<dyn Fn() -> SampleTime + Send>,
        tick: Duration,
    ) -> Result<Self> {
        if tick.is_zero() {
            bail!("idle sampler tick must be greater than zero");
        }
        let cpus = read_online_cpus(online_cpus)?;
        let mut core = SamplerCore::new(cgroup_root, thresholds, cpus);
        core.sample_if_due(clock());
        let shared = Arc::new(SharedSampler {
            state: Mutex::new(BackgroundState {
                core,
                clock,
                stopped: false,
            }),
            wake: Condvar::new(),
            poison_logged: AtomicBool::new(false),
        });
        let worker = Arc::clone(&shared);
        let thread = thread::Builder::new()
            .name("aegis-idle-sampler".to_owned())
            .spawn(move || background_loop(&worker, tick))
            .context("failed to start idle CPU sampler thread")?;
        Ok(Self {
            shared,
            thread: Some(thread),
        })
    }
}

impl Drop for CgroupIdleSignal {
    fn drop(&mut self) {
        {
            let mut guard = self
                .shared
                .state
                .lock()
                .unwrap_or_else(PoisonError::into_inner);
            guard.stopped = true;
        }
        self.shared.wake.notify_all();
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl IdleSignal for CgroupIdleSignal {
    fn observe(&mut self) -> IdleReading {
        let Ok(mut guard) = self.shared.state.lock() else {
            if !self.shared.poison_logged.swap(true, Ordering::AcqRel) {
                eprintln!("aegis-runner: idle CPU sampler stopped unexpectedly");
            }
            return IdleReading {
                state: HostState::Unreadable,
                busy_percent: None,
            };
        };
        let now = (guard.clock)();
        guard.core.sample_if_due(now);
        guard.core.reading()
    }
}

fn background_loop(shared: &SharedSampler, tick: Duration) {
    let Ok(mut guard) = shared.state.lock() else {
        return;
    };
    while !guard.stopped {
        let Ok((next_guard, _)) = shared
            .wake
            .wait_timeout_while(guard, tick, |state| !state.stopped)
        else {
            return;
        };
        guard = next_guard;
        if guard.stopped {
            break;
        }
        let now = (guard.clock)();
        guard.core.sample_if_due(now);
    }
}
