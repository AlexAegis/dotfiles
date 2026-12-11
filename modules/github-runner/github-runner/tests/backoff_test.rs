use std::{
    fmt::Debug,
    time::{Duration, Instant},
};

use github_runner::backoff::{Backoff, TimePoint, exponential_backoff};

const BASE: Duration = Duration::from_secs(10);
const MAX: Duration = Duration::from_secs(300);

fn secs(value: u64) -> Duration {
    Duration::from_secs(value)
}

#[test]
fn should_double_from_the_base_up_to_the_maximum_and_the_shift_cap() {
    let rows = [
        (BASE, MAX, 0, secs(10)),
        (BASE, MAX, 1, secs(10)),
        (BASE, MAX, 2, secs(20)),
        (BASE, MAX, 5, secs(160)),
        (BASE, MAX, 6, MAX),
        (BASE, MAX, u32::MAX, MAX),
        (secs(15), MAX, 5, secs(240)),
        (secs(15), MAX, 6, MAX),
        (secs(1), Duration::MAX, 10, secs(512)),
        (secs(1), Duration::MAX, 11, secs(1024)),
        (secs(1), Duration::MAX, 12, secs(1024)),
        (secs(1), Duration::MAX, u32::MAX, secs(1024)),
        (Duration::MAX, Duration::MAX, 3, Duration::MAX),
    ];
    for (base, max, attempts, expected) in rows {
        assert_eq!(
            exponential_backoff(base, max, attempts),
            expected,
            "base {base:?}, max {max:?}, attempts {attempts}"
        );
    }
}

fn assert_doubles_from_the_base<T: TimePoint + Debug>(start: T) {
    let mut backoff = Backoff::default();
    assert_eq!(
        backoff.record_failure(start, BASE, MAX),
        start.plus(secs(10))
    );
    let second = start.plus(secs(10));
    assert_eq!(
        backoff.record_failure(second, BASE, MAX),
        second.plus(secs(20))
    );
    let third = second.plus(secs(20));
    assert_eq!(
        backoff.record_failure(third, BASE, MAX),
        third.plus(secs(40))
    );
}

fn assert_keeps_the_later_end<T: TimePoint + Debug>(start: T) {
    let mut backoff = Backoff::default();
    let first_end = backoff.record_failure(start, secs(100), MAX);
    assert_eq!(
        backoff.record_failure(start.plus(secs(1)), BASE, BASE),
        first_end
    );
    assert_eq!(backoff.time_left(start.plus(secs(1))), secs(99));
}

fn assert_success_ends_the_backoff<T: TimePoint + Debug>(start: T) {
    let mut backoff = Backoff::default();
    backoff.record_failure(start, BASE, MAX);
    backoff.record_failure(start, BASE, MAX);
    backoff.record_success();
    assert_eq!(backoff, Backoff::default());
    assert!(!backoff.is_waiting(start));
    assert_eq!(backoff.record_failure(start, BASE, MAX), start.plus(BASE));
}

fn assert_reports_the_time_left<T: TimePoint + Debug>(start: T) {
    let mut backoff = Backoff::default();
    assert!(!backoff.is_waiting(start));
    assert_eq!(backoff.time_left(start), Duration::ZERO);
    backoff.record_failure(start, BASE, MAX);
    assert!(backoff.is_waiting(start.plus(secs(9))));
    assert_eq!(backoff.time_left(start.plus(secs(3))), secs(7));
    assert!(!backoff.is_waiting(start.plus(BASE)));
    assert_eq!(backoff.time_left(start.plus(secs(20))), Duration::ZERO);
}

#[test]
fn should_double_the_end_of_an_instant_backoff() {
    assert_doubles_from_the_base(Instant::now());
}

#[test]
fn should_double_the_end_of_a_boot_time_backoff() {
    assert_doubles_from_the_base(secs(3600));
}

#[test]
fn should_keep_the_later_end_of_an_instant_backoff() {
    assert_keeps_the_later_end(Instant::now());
}

#[test]
fn should_keep_the_later_end_of_a_boot_time_backoff() {
    assert_keeps_the_later_end(secs(3600));
}

#[test]
fn should_end_an_instant_backoff_on_success() {
    assert_success_ends_the_backoff(Instant::now());
}

#[test]
fn should_end_a_boot_time_backoff_on_success() {
    assert_success_ends_the_backoff(secs(3600));
}

#[test]
fn should_report_the_time_left_of_an_instant_backoff() {
    assert_reports_the_time_left(Instant::now());
}

#[test]
fn should_report_the_time_left_of_a_boot_time_backoff() {
    assert_reports_the_time_left(secs(3600));
}

#[test]
fn should_saturate_a_boot_time_backoff_at_the_largest_duration() {
    let mut backoff = Backoff::default();
    assert_eq!(
        backoff.record_failure(Duration::MAX, BASE, MAX),
        Duration::MAX
    );
    assert_eq!(backoff.time_left(secs(0)), Duration::MAX);
}
