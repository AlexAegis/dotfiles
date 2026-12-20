use std::{
    fs,
    path::Path,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

use github_runner::idle::{
    cgroup_signal::CgroupIdleSignal,
    sample_time::SampleTime,
    signal::{HostState, IdleReading, IdleSignal},
    window::{IdleThresholds, SAMPLE_CADENCE},
};
use tempfile::{TempDir, tempdir};

const CPUS: u32 = 32;
const HOST_BASE_USEC: u64 = 972_276_799_851;
const CADENCE_USEC: u64 = 15_000_000;
const AWAKE_BASE: Duration = Duration::from_hours(20);
const BOOT_BASE: Duration = Duration::from_hours(24);
const FAST_TICK: Duration = Duration::from_millis(2);
const WAIT_TIMEOUT: Duration = Duration::from_secs(5);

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

fn write_cpu_stat_raw(dir: &Path, content: &str) {
    fs::create_dir_all(dir).unwrap();
    let tmp = dir.join(".cpu.stat.tmp");
    fs::write(&tmp, content).unwrap();
    fs::rename(&tmp, dir.join("cpu.stat")).unwrap();
}

fn write_cpu_stat(dir: &Path, usage_usec: u64) {
    write_cpu_stat_raw(
        dir,
        &format!("usage_usec {usage_usec}\nuser_usec 1\nsystem_usec 1\n"),
    );
}

fn cgroup_root() -> TempDir {
    let root = tempdir().unwrap();
    write_cpu_stat(root.path(), HOST_BASE_USEC);
    fs::write(root.path().join("online"), "0-31\n").unwrap();
    root
}

struct SharedClockState {
    now: SampleTime,
    reads_at_current: u64,
}

#[derive(Clone)]
struct SharedClock {
    inner: Arc<(Mutex<SharedClockState>, Condvar)>,
}

impl SharedClock {
    fn new(initial: SampleTime) -> Self {
        Self {
            inner: Arc::new((
                Mutex::new(SharedClockState {
                    now: initial,
                    reads_at_current: 0,
                }),
                Condvar::new(),
            )),
        }
    }

    fn read(&self) -> SampleTime {
        let (lock, wake) = &*self.inner;
        let mut guard = lock.lock().unwrap();
        guard.reads_at_current += 1;
        wake.notify_all();
        guard.now
    }

    fn set_and_wait_sampled(&self, now: SampleTime) {
        let (lock, wake) = &*self.inner;
        let mut guard = lock.lock().unwrap();
        guard.now = now;
        guard.reads_at_current = 0;
        let (guard, timeout) = wake
            .wait_timeout_while(guard, WAIT_TIMEOUT, |state| state.reads_at_current < 2)
            .unwrap();
        assert!(
            !timeout.timed_out(),
            "background sampler did not complete a cycle within {WAIT_TIMEOUT:?} (reads={})",
            guard.reads_at_current
        );
    }

    fn set(&self, now: SampleTime) {
        let (lock, _) = &*self.inner;
        let mut guard = lock.lock().unwrap();
        guard.now = now;
        guard.reads_at_current = 0;
    }
}

#[test]
fn should_reach_idle_on_the_background_thread_without_observe_calls() {
    let root = cgroup_root();
    let clock = SharedClock::new(awake_for(Duration::ZERO, Duration::ZERO));
    let reader_clock = clock.clone();
    let mut signal = CgroupIdleSignal::spawn_with_clock(
        root.path(),
        &root.path().join("online"),
        thresholds(),
        Box::new(move || reader_clock.read()),
        FAST_TICK,
    )
    .unwrap();

    let mut host = HOST_BASE_USEC;
    for step in 1..=20 {
        host += busy_usec(5);
        write_cpu_stat(root.path(), host);
        clock.set_and_wait_sampled(awake_for(SAMPLE_CADENCE * step, Duration::ZERO));
    }

    assert_eq!(
        signal.observe(),
        IdleReading {
            state: HostState::Idle,
            busy_percent: Some(5),
        }
    );
}

#[test]
fn should_detect_a_cpu_peak_sampled_on_the_background_thread() {
    let root = cgroup_root();
    let clock = SharedClock::new(awake_for(Duration::ZERO, Duration::ZERO));
    let reader_clock = clock.clone();
    let mut signal = CgroupIdleSignal::spawn_with_clock(
        root.path(),
        &root.path().join("online"),
        thresholds(),
        Box::new(move || reader_clock.read()),
        FAST_TICK,
    )
    .unwrap();

    let mut host = HOST_BASE_USEC;
    for step in 1..=20 {
        host += busy_usec(if step == 10 { 60 } else { 5 });
        write_cpu_stat(root.path(), host);
        clock.set_and_wait_sampled(awake_for(SAMPLE_CADENCE * step, Duration::ZERO));
    }

    let reading = signal.observe();
    assert_eq!(reading.state, HostState::CpuPeak);
    assert!(reading.busy_percent.is_some_and(|percent| percent < 25));
}

#[test]
fn should_recover_after_a_background_read_failure() {
    let root = cgroup_root();
    let clock = SharedClock::new(awake_for(Duration::ZERO, Duration::ZERO));
    let reader_clock = clock.clone();
    let mut signal = CgroupIdleSignal::spawn_with_clock(
        root.path(),
        &root.path().join("online"),
        thresholds(),
        Box::new(move || reader_clock.read()),
        FAST_TICK,
    )
    .unwrap();

    let mut host = HOST_BASE_USEC;
    for step in 1..=20 {
        host += busy_usec(5);
        write_cpu_stat(root.path(), host);
        clock.set_and_wait_sampled(awake_for(SAMPLE_CADENCE * step, Duration::ZERO));
    }
    assert_eq!(signal.observe().state, HostState::Idle);

    write_cpu_stat_raw(root.path(), "user_usec 1\n");
    clock.set_and_wait_sampled(awake_for(SAMPLE_CADENCE * 21, Duration::ZERO));
    assert_eq!(
        signal.observe(),
        IdleReading {
            state: HostState::Unreadable,
            busy_percent: None,
        }
    );

    write_cpu_stat(root.path(), host);
    clock.set_and_wait_sampled(awake_for(SAMPLE_CADENCE * 21, Duration::ZERO));
    assert_eq!(signal.observe(), IdleReading::default());

    for step in 22..=40 {
        host += busy_usec(5);
        write_cpu_stat(root.path(), host);
        clock.set_and_wait_sampled(awake_for(SAMPLE_CADENCE * step, Duration::ZERO));
    }
    assert_eq!(signal.observe().state, HostState::Measuring);

    host += busy_usec(5);
    write_cpu_stat(root.path(), host);
    clock.set_and_wait_sampled(awake_for(SAMPLE_CADENCE * 41, Duration::ZERO));
    assert_eq!(
        signal.observe(),
        IdleReading {
            state: HostState::Idle,
            busy_percent: Some(5),
        }
    );
}

#[test]
fn should_start_as_unreadable_when_cpu_stat_is_missing_and_recover() {
    let root = tempdir().unwrap();
    fs::write(root.path().join("online"), "0-31\n").unwrap();
    let clock = SharedClock::new(awake_for(Duration::ZERO, Duration::ZERO));
    let reader_clock = clock.clone();
    let mut signal = CgroupIdleSignal::spawn_with_clock(
        root.path(),
        &root.path().join("online"),
        thresholds(),
        Box::new(move || reader_clock.read()),
        FAST_TICK,
    )
    .expect("missing cpu.stat must not fail startup");

    assert_eq!(
        signal.observe(),
        IdleReading {
            state: HostState::Unreadable,
            busy_percent: None,
        }
    );

    let mut host = HOST_BASE_USEC;
    write_cpu_stat(root.path(), host);
    clock.set_and_wait_sampled(awake_for(Duration::ZERO, Duration::ZERO));
    assert_eq!(signal.observe(), IdleReading::default());

    for step in 1..=20 {
        host += busy_usec(5);
        write_cpu_stat(root.path(), host);
        clock.set_and_wait_sampled(awake_for(SAMPLE_CADENCE * step, Duration::ZERO));
    }
    assert_eq!(
        signal.observe(),
        IdleReading {
            state: HostState::Idle,
            busy_percent: Some(5),
        }
    );
}

#[test]
fn should_reset_on_observe_after_a_suspend_before_the_next_background_tick() {
    let root = cgroup_root();
    let clock = SharedClock::new(awake_for(Duration::ZERO, Duration::ZERO));
    let reader_clock = clock.clone();
    let mut signal = CgroupIdleSignal::spawn_with_clock(
        root.path(),
        &root.path().join("online"),
        thresholds(),
        Box::new(move || reader_clock.read()),
        Duration::from_secs(60),
    )
    .unwrap();

    let mut host = HOST_BASE_USEC;
    for step in 1..=20 {
        host += busy_usec(5);
        write_cpu_stat(root.path(), host);
        clock.set(awake_for(SAMPLE_CADENCE * step, Duration::ZERO));
        assert_eq!(signal.observe().is_idle(), step == 20, "step {step}");
    }

    clock.set(awake_for(
        SAMPLE_CADENCE * 20 + Duration::from_secs(1),
        Duration::from_secs(10),
    ));
    assert_eq!(signal.observe(), IdleReading::default());

    let started = Instant::now();
    drop(signal);
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "dropping the background sampler waited too long: {:?}",
        started.elapsed()
    );
}

#[test]
fn should_report_unreadable_if_the_background_sampler_panics() {
    let root = cgroup_root();
    let main_thread = std::thread::current().id();
    let should_panic = Arc::new(AtomicBool::new(false));
    let panicked = Arc::new((Mutex::new(false), Condvar::new()));
    let worker_panic = Arc::clone(&should_panic);
    let worker_done = Arc::clone(&panicked);
    let mut signal = CgroupIdleSignal::spawn_with_clock(
        root.path(),
        &root.path().join("online"),
        thresholds(),
        Box::new(move || {
            if std::thread::current().id() != main_thread && worker_panic.load(Ordering::Acquire) {
                let (lock, wake) = &*worker_done;
                *lock.lock().unwrap() = true;
                wake.notify_all();
                panic!("injected sampler clock panic");
            }
            awake_for(Duration::ZERO, Duration::ZERO)
        }),
        FAST_TICK,
    )
    .unwrap();

    should_panic.store(true, Ordering::Release);
    let (lock, wake) = &*panicked;
    let (_guard, timeout) = wake
        .wait_timeout_while(lock.lock().unwrap(), WAIT_TIMEOUT, |done| !*done)
        .unwrap();
    assert!(!timeout.timed_out());

    assert_eq!(
        signal.observe(),
        IdleReading {
            state: HostState::Unreadable,
            busy_percent: None,
        }
    );
}

#[test]
fn should_reject_a_zero_tick_and_cleanly_stop_the_default_background_sampler() {
    let root = cgroup_root();
    let zero_tick = CgroupIdleSignal::spawn_with_clock(
        root.path(),
        &root.path().join("online"),
        thresholds(),
        Box::new(SampleTime::now),
        Duration::ZERO,
    );
    assert!(zero_tick.is_err());

    let mut signal =
        CgroupIdleSignal::new(root.path(), &root.path().join("online"), thresholds()).unwrap();
    assert_eq!(signal.observe(), IdleReading::default());
    let started = Instant::now();
    drop(signal);
    assert!(started.elapsed() < Duration::from_secs(2));
}
