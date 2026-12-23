#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum HostState {
    #[default]
    Measuring,
    Unreadable,
    Busy,
    FirstVmOnly,
    CpuPeak,
    Idle,
}

impl HostState {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Measuring => "measuring",
            Self::Unreadable => "unreadable",
            Self::Busy => "busy",
            Self::FirstVmOnly => "first_vm_only",
            Self::CpuPeak => "cpu_peak",
            Self::Idle => "idle",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct IdleReading {
    pub state: HostState,
    pub busy_percent: Option<u32>,
}

impl IdleReading {
    #[must_use]
    pub fn is_idle(self) -> bool {
        self.state == HostState::Idle
    }

    /// The number of VMs that may run at this load, of `max` VMs.
    #[must_use]
    pub fn vm_limit(self, max: usize) -> usize {
        match self.state {
            HostState::Idle => max,
            HostState::FirstVmOnly | HostState::CpuPeak => max.min(1),
            HostState::Measuring | HostState::Unreadable | HostState::Busy => 0,
        }
    }
}

pub trait IdleSignal {
    fn observe(&mut self) -> IdleReading;
}
