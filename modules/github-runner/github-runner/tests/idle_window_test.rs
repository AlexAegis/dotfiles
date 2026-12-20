use std::{
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

use github_runner::idle::{
    cgroup_signal::CgroupIdleSignal,
    cpu_sample::{CgroupCpuReader, CpuSample, parse_online_cpus, slice_cgroup_path},
    sample_time::SampleTime,
    signal::{HostState, IdleReading, IdleSignal},
    window::{IdleThresholds, IdleWindow, SAMPLE_CADENCE},
};
use tempfile::{TempDir, tempdir};

const CPUS: u32 = 32;
const HOST_BASE_USEC: u64 = 972_276_799_851;
const VM_BASE_USEC: u64 = 27_931_575_880;
const CADENCE_USEC: u64 = 15_000_000;
const AWAKE_BASE: Duration = Duration::from_hours(20);
const BOOT_BASE: Duration = Duration::from_hours(24);
const VM_SLICE_PATH: &str = "aegis.slice/aegis-runner.slice/aegis-runner-vm.slice";

fn thresholds() -> IdleThresholds {
    IdleThresholds {
        cpu_percent: 25,
        peak_percent: 50,
        window: Duration::from_secs(300),
    }
}

fn busy_usec(percent: u64) -> u64 {
    CADENCE_USEC * u64::from(CPUS) * percent / 100
}

fn awake_for(elapsed: Duration, suspended: Duration) -> SampleTime {
    SampleTime {
        awake: AWAKE_BASE + elapsed,
        since_boot: BOOT_BASE + elapsed + suspended,
    }
}

struct Feed {
    window: IdleWindow,
    step: u32,
    suspended: Duration,
    host_usec: u64,
    vm_usec: u64,
}

impl Feed {
    fn new() -> Self {
        let mut feed = Self {
            window: IdleWindow::new(thresholds(), CPUS),
            step: 0,
            suspended: Duration::ZERO,
            host_usec: HOST_BASE_USEC,
            vm_usec: VM_BASE_USEC,
        };
        feed.push();
        feed
    }

    fn push(&mut self) {
        self.window.push(CpuSample {
            at: awake_for(SAMPLE_CADENCE * self.step, self.suspended),
            host_usec: self.host_usec,
            vm_usec: self.vm_usec,
        });
    }

    fn interval(&mut self, host_percent: u64, vm_percent: u64) -> IdleReading {
        self.step += 1;
        self.vm_usec += busy_usec(vm_percent);
        self.host_usec += busy_usec(host_percent) + busy_usec(vm_percent);
        self.push();
        self.window.reading()
    }

    fn intervals(&mut self, count: u32, host_percent: u64, vm_percent: u64) -> IdleReading {
        let mut reading = IdleReading::default();
        for _ in 0..count {
            reading = self.interval(host_percent, vm_percent);
        }
        reading
    }
}

#[test]
fn should_report_idle_once_a_quiet_host_covers_the_whole_window() {
    let mut feed = Feed::new();
    let before = feed.intervals(19, 10, 0);
    assert_eq!(
        before.state,
        HostState::Measuring,
        "19 intervals cover 285 s of 300 s"
    );
    let after = feed.interval(10, 0);
    assert_eq!(
        after,
        IdleReading {
            state: HostState::Idle,
            busy_percent: Some(10),
        }
    );
}

#[test]
fn should_stay_busy_when_the_average_reaches_the_limit() {
    let mut feed = Feed::new();
    let reading = feed.intervals(20, 25, 0);
    assert_eq!(reading.busy_percent, Some(25));
    assert_eq!(reading.state, HostState::Busy);
}

#[test]
fn should_not_count_the_cpu_time_of_the_vms() {
    let mut feed = Feed::new();
    let reading = feed.intervals(20, 5, 90);
    assert_eq!(reading.busy_percent, Some(5));
    assert!(reading.is_idle());
}

#[test]
fn should_count_zero_when_the_vm_delta_exceeds_the_host_delta() {
    let mut feed = Feed::new();
    feed.intervals(20, 0, 0);
    feed.step += 1;
    feed.vm_usec += busy_usec(40);
    feed.host_usec += busy_usec(30);
    feed.push();
    assert_eq!(feed.window.reading().busy_percent, Some(0));
}

#[test]
fn should_stay_busy_after_a_burst_above_the_peak_with_a_low_average() {
    let mut feed = Feed::new();
    feed.intervals(10, 5, 0);
    feed.interval(60, 0);
    let reading = feed.intervals(9, 5, 0);
    assert!(reading.busy_percent.is_some_and(|percent| percent < 25));
    assert_eq!(reading.state, HostState::CpuPeak);
    let later = feed.intervals(11, 5, 0);
    assert!(later.is_idle(), "the burst left the window");
}

#[test]
fn should_stay_idle_with_an_interval_exactly_at_the_peak() {
    let mut feed = Feed::new();
    feed.intervals(10, 5, 0);
    feed.interval(50, 0);
    assert!(feed.intervals(9, 5, 0).is_idle());
}

#[test]
fn should_restart_the_window_when_the_vm_counter_decreases() {
    let mut feed = Feed::new();
    assert!(feed.intervals(20, 5, 0).is_idle());
    feed.vm_usec = 1_000;
    let reading = feed.interval(5, 0);
    assert_eq!(reading, IdleReading::default());
    assert!(!feed.intervals(19, 5, 0).is_idle());
    assert!(feed.interval(5, 0).is_idle());
}

#[test]
fn should_restart_the_window_when_the_host_counter_decreases() {
    let mut feed = Feed::new();
    assert!(feed.intervals(20, 5, 0).is_idle());
    feed.host_usec = VM_BASE_USEC;
    assert_eq!(feed.interval(5, 0), IdleReading::default());
}

#[test]
fn should_restart_the_window_after_a_gap_of_more_than_two_cadences() {
    let mut feed = Feed::new();
    assert!(feed.intervals(20, 5, 0).is_idle());
    feed.step += 2;
    let reading = feed.interval(5, 0);
    assert_eq!(reading, IdleReading::default());
}

#[test]
fn should_keep_the_window_after_a_gap_of_exactly_two_cadences() {
    let mut feed = Feed::new();
    assert!(feed.intervals(20, 5, 0).is_idle());
    feed.step += 1;
    assert!(feed.interval(5, 0).is_idle());
}

#[test]
fn should_stay_idle_when_the_clocks_drift_apart_by_microseconds() {
    let mut feed = Feed::new();
    let mut reading = IdleReading::default();
    for step in 0..20 {
        feed.suspended = Duration::from_micros(if step % 2 == 0 { 300 } else { 0 });
        reading = feed.interval(5, 0);
    }
    assert!(reading.is_idle());
}

#[test]
fn should_keep_the_window_after_a_suspend_of_exactly_one_second() {
    let mut feed = Feed::new();
    assert!(feed.intervals(20, 5, 0).is_idle());
    feed.suspended = Duration::from_secs(1);
    assert!(feed.interval(5, 0).is_idle());
    feed.suspended += Duration::from_millis(1_001);
    assert_eq!(feed.interval(5, 0), IdleReading::default());
}

#[test]
fn should_restart_the_window_after_a_suspend_shorter_than_the_gap() {
    let mut feed = Feed::new();
    assert!(feed.intervals(20, 5, 0).is_idle());
    feed.suspended = Duration::from_secs(10);
    assert_eq!(feed.interval(5, 0), IdleReading::default());
}

#[test]
fn should_take_a_sample_only_once_per_cadence_or_after_a_suspend() {
    let mut window = IdleWindow::new(thresholds(), CPUS);
    assert!(window.is_due(awake_for(Duration::ZERO, Duration::ZERO)));
    window.push(CpuSample {
        at: awake_for(Duration::ZERO, Duration::ZERO),
        host_usec: HOST_BASE_USEC,
        vm_usec: VM_BASE_USEC,
    });
    for second in 1..15 {
        assert!(!window.is_due(awake_for(Duration::from_secs(second), Duration::ZERO)));
    }
    assert!(window.is_due(awake_for(SAMPLE_CADENCE, Duration::ZERO)));
    assert!(window.is_due(awake_for(Duration::from_secs(1), Duration::from_secs(5))));
}

#[test]
fn should_parse_the_online_cpu_list() {
    assert_eq!(parse_online_cpus("0-31\n").unwrap(), 32);
    assert_eq!(parse_online_cpus("0-3,8-11").unwrap(), 8);
    assert_eq!(parse_online_cpus("5").unwrap(), 1);
    assert!(parse_online_cpus("3-1").is_err());
    assert!(parse_online_cpus("").is_err());
}

#[test]
fn should_map_a_dashed_slice_name_to_its_cgroup_path() {
    assert_eq!(
        slice_cgroup_path("aegis-runner-vm.slice"),
        PathBuf::from(VM_SLICE_PATH)
    );
}

fn write_cpu_stat(dir: &Path, usage_usec: u64) {
    fs::create_dir_all(dir).unwrap();
    fs::write(
        dir.join("cpu.stat"),
        format!("usage_usec {usage_usec}\nuser_usec 1\nsystem_usec 1\n"),
    )
    .unwrap();
}

fn cgroup_root() -> TempDir {
    let root = tempdir().unwrap();
    write_cpu_stat(root.path(), HOST_BASE_USEC);
    fs::write(root.path().join("online"), "0-31\n").unwrap();
    root
}

struct ManualClock(Arc<Mutex<SampleTime>>);

impl ManualClock {
    fn set(&self, time: SampleTime) {
        *self.0.lock().unwrap() = time;
    }
}

fn signal_with_clock(root: &TempDir) -> (CgroupIdleSignal, ManualClock) {
    let now = Arc::new(Mutex::new(awake_for(Duration::ZERO, Duration::ZERO)));
    let clock = Arc::clone(&now);
    let signal = CgroupIdleSignal::spawn_with_clock(
        root.path(),
        &root.path().join("online"),
        thresholds(),
        Box::new(move || *clock.lock().unwrap()),
        Duration::from_secs(60),
    )
    .unwrap();
    (signal, ManualClock(now))
}

fn observe_quiet_window(root: &TempDir, signal: &mut CgroupIdleSignal, now: &ManualClock) -> u64 {
    let mut host = HOST_BASE_USEC;
    for step in 0..=20 {
        write_cpu_stat(root.path(), host);
        host += busy_usec(5);
        now.set(awake_for(SAMPLE_CADENCE * step, Duration::ZERO));
        assert_eq!(signal.observe().is_idle(), step == 20, "step {step}");
    }
    host
}

#[test]
fn should_read_a_missing_vm_slice_as_zero() {
    let root = cgroup_root();
    let reader = CgroupCpuReader::new(root.path(), "aegis-runner-vm.slice");
    let at = awake_for(Duration::ZERO, Duration::ZERO);
    let sample = reader.read(at).unwrap();
    assert_eq!(sample.host_usec, HOST_BASE_USEC);
    assert_eq!(sample.vm_usec, 0);
    write_cpu_stat(&root.path().join(VM_SLICE_PATH), VM_BASE_USEC);
    assert_eq!(reader.read(at).unwrap().vm_usec, VM_BASE_USEC);
}

#[test]
fn should_restart_the_window_after_a_failed_read() {
    let root = cgroup_root();
    let (mut signal, now) = signal_with_clock(&root);
    let host = observe_quiet_window(&root, &mut signal, &now);
    fs::write(root.path().join("cpu.stat"), "user_usec 1\n").unwrap();
    now.set(awake_for(SAMPLE_CADENCE * 21, Duration::ZERO));
    assert_eq!(
        signal.observe(),
        IdleReading {
            state: HostState::Unreadable,
            busy_percent: None,
        }
    );
    write_cpu_stat(root.path(), host);
    now.set(awake_for(SAMPLE_CADENCE * 22, Duration::ZERO));
    assert_eq!(signal.observe().state, HostState::Measuring);
}

#[test]
fn should_restart_the_window_at_the_first_observation_after_a_short_suspend() {
    let root = cgroup_root();
    let (mut signal, now) = signal_with_clock(&root);
    let host = observe_quiet_window(&root, &mut signal, &now);
    write_cpu_stat(root.path(), host);
    now.set(awake_for(
        SAMPLE_CADENCE * 20 + Duration::from_secs(1),
        Duration::from_secs(28),
    ));
    assert_eq!(signal.observe(), IdleReading::default());
}

#[test]
fn should_sample_a_signal_observed_every_second_only_at_the_cadence() {
    let root = cgroup_root();
    let (mut signal, now) = signal_with_clock(&root);
    let quiet_second = u64::from(CPUS) * 1_000_000 * 5 / 100;
    let busy_second = u64::from(CPUS) * 1_000_000;
    let mut host = HOST_BASE_USEC;
    let mut reading = IdleReading::default();
    for second in 0..=300 {
        write_cpu_stat(root.path(), host);
        now.set(awake_for(Duration::from_secs(second), Duration::ZERO));
        reading = signal.observe();
        host += if second == 150 {
            busy_second
        } else {
            quiet_second
        };
    }
    assert_eq!(reading.state, HostState::Idle);
}

#[test]
fn should_refuse_to_start_without_the_online_cpu_list() {
    let root = cgroup_root();
    let missing = root.path().join("missing");
    assert!(CgroupIdleSignal::new(root.path(), &missing, thresholds()).is_err());
}
