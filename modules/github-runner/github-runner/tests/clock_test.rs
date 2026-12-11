use std::{
    fs,
    time::{Duration, Instant},
};

use github_runner::clock::{Clock, SystemClock, monotonic};

const PROC_UPTIME_RESOLUTION: Duration = Duration::from_millis(10);

struct InstantOnlyClock;

impl Clock for InstantOnlyClock {
    fn now(&self) -> Instant {
        Instant::now()
    }
    fn wall_unix_secs(&self) -> u64 {
        0
    }
    fn sleep(&self, _duration: Duration) {}
}

fn proc_uptime() -> Duration {
    let text = fs::read_to_string("/proc/uptime").expect("/proc/uptime must be readable");
    let seconds: f64 = text
        .split_whitespace()
        .next()
        .and_then(|field| field.parse().ok())
        .expect("/proc/uptime must start with the uptime in seconds");
    Duration::from_secs_f64(seconds)
}

#[test]
#[should_panic(expected = "clock without since_boot")]
fn should_panic_when_a_clock_without_an_override_reads_the_boot_time() {
    InstantOnlyClock.since_boot();
}

#[test]
fn should_read_a_boot_time_that_contains_the_awake_time_and_never_decreases() {
    let awake = monotonic();
    let first = SystemClock.since_boot();
    let second = SystemClock.since_boot();
    assert!(first >= awake, "boot time {first:?}, awake time {awake:?}");
    assert!(second >= first, "second {second:?}, first {first:?}");
}

#[test]
fn should_read_the_boot_time_that_proc_uptime_reports() {
    let before = proc_uptime();
    let boot_time = SystemClock.since_boot();
    let after = proc_uptime();
    assert!(
        boot_time + PROC_UPTIME_RESOLUTION >= before && boot_time <= after + PROC_UPTIME_RESOLUTION,
        "boot time {boot_time:?}, /proc/uptime before {before:?}, after {after:?}"
    );
}
