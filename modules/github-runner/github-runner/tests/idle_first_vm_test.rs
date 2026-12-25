use std::time::Duration;

use github_runner::{
    config::{AuthConfig, Config},
    idle::{
        cpu_sample::CpuSample,
        sample_time::SampleTime,
        signal::{HostState, IdleReading},
        window::{IdleThresholds, IdleWindow, SAMPLE_CADENCE},
    },
};

const CPUS: u32 = 32;

fn sample(step: u32, host_usec: u64) -> CpuSample {
    let elapsed = SAMPLE_CADENCE * step;
    CpuSample {
        at: SampleTime {
            awake: elapsed,
            since_boot: elapsed,
        },
        host_usec,
        vm_usec: 0,
    }
}

/// The reading after one interval for each given CPU use, over a window of four
/// intervals.
fn reading(percents: &[u64], first_vm_percent: Option<u32>) -> IdleReading {
    let thresholds = IdleThresholds {
        cpu_percent: 40,
        peak_percent: 60,
        first_vm_percent,
        window: SAMPLE_CADENCE * 4,
    };
    let interval_usec = u64::try_from(SAMPLE_CADENCE.as_micros()).unwrap() * u64::from(CPUS);
    let mut window = IdleWindow::new(thresholds, CPUS);
    let mut host_usec = 0;
    window.push(sample(0, host_usec));
    for (step, percent) in (1..).zip(percents) {
        host_usec += interval_usec * percent / 100;
        window.push(sample(step, host_usec));
    }
    window.reading()
}

#[test]
fn should_map_each_load_to_its_state_and_its_number_of_vms() {
    for (percents, state, vms) in [
        ([100, 100, 100, 100], HostState::Busy, 0),
        ([50, 50, 50, 50], HostState::Busy, 0),
        ([49, 49, 49, 49], HostState::FirstVmOnly, 1),
        ([20, 40, 61, 60], HostState::FirstVmOnly, 1),
        ([40, 40, 40, 40], HostState::FirstVmOnly, 1),
        ([0, 0, 0, 61], HostState::CpuPeak, 1),
        ([0, 0, 0, 60], HostState::Idle, 3),
        ([39, 39, 39, 39], HostState::Idle, 3),
    ] {
        let reading = reading(&percents, Some(50));
        assert_eq!(reading.state, state, "{percents:?}");
        assert_eq!(reading.vm_limit(3), vms, "{percents:?}");
    }
}

#[test]
fn should_allow_the_first_vm_at_any_load_without_a_limit() {
    for (percents, state, vms) in [
        ([100, 100, 100, 100], HostState::FirstVmOnly, 1),
        ([40, 40, 40, 40], HostState::FirstVmOnly, 1),
        ([0, 0, 0, 61], HostState::CpuPeak, 1),
        ([39, 39, 39, 39], HostState::Idle, 3),
    ] {
        let reading = reading(&percents, None);
        assert_eq!(reading.state, state, "{percents:?}");
        assert_eq!(reading.vm_limit(3), vms, "{percents:?}");
    }
}

#[test]
fn should_take_each_threshold_from_its_setting() {
    let auth = AuthConfig::Pat {
        credential_name: "github-auth".to_owned(),
    };
    let mut config = Config::with_defaults("box".to_owned(), None, auth, Vec::new());
    config.idle_cpu_peak_percent = 33;
    config.idle_window_secs = 44;
    for (cpu_percent, first_vm_cpu_percent) in [(11, Some(22)), (11, None)] {
        config.idle_cpu_percent = cpu_percent;
        config.first_vm_cpu_percent = first_vm_cpu_percent;
        assert_eq!(
            IdleThresholds::from(&config),
            IdleThresholds {
                cpu_percent,
                first_vm_percent: first_vm_cpu_percent,
                peak_percent: 33,
                window: Duration::from_secs(44),
            }
        );
    }
}

#[test]
fn should_never_allow_more_vms_than_the_maximum() {
    let at = |state| IdleReading {
        state,
        busy_percent: None,
    };
    for (state, one, none) in [
        (HostState::Measuring, 0, 0),
        (HostState::Unreadable, 0, 0),
        (HostState::Busy, 0, 0),
        (HostState::FirstVmOnly, 1, 0),
        (HostState::CpuPeak, 1, 0),
        (HostState::Idle, 1, 0),
    ] {
        assert_eq!(at(state).vm_limit(1), one, "{state:?}");
        assert_eq!(at(state).vm_limit(0), none, "{state:?}");
    }
}
