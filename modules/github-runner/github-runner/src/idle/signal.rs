#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum HostState {
    #[default]
    Measuring,
    Unreadable,
    Busy,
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
}

pub trait IdleSignal {
    fn observe(&mut self) -> IdleReading;
}
