use std::{
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use approval_queue::clock_reading::ClockReading;

const TIME_SINCE_ORIGIN: Duration = Duration::from_secs(60);
const SLEEP: Duration = Duration::from_millis(50);

fn wall_millis_now() -> u64 {
    u64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap()
}

#[test]
fn should_read_the_steady_milliseconds_since_the_origin() {
    let origin = Instant::now().checked_sub(TIME_SINCE_ORIGIN).unwrap();
    let earlier = ClockReading::since(origin).steady_millis;
    assert!(earlier >= 60_000, "{earlier} ms");
    assert!(earlier < 120_000, "{earlier} ms");
    thread::sleep(SLEEP);
    let later = ClockReading::since(origin).steady_millis;
    assert!(later >= earlier + 50, "{earlier} ms, then {later} ms");
}

#[test]
fn should_read_the_wall_milliseconds_of_the_system_clock() {
    let before = wall_millis_now();
    let reading = ClockReading::since(Instant::now()).wall_millis;
    let after = wall_millis_now();
    assert!(
        (before..=after).contains(&reading),
        "{reading} ms, not between {before} ms and {after} ms"
    );
}
