use std::sync::atomic::Ordering;

use github_runner::supervisor::DrainSignals;
use signal_hook::{
    consts::signal::{SIGUSR1, SIGUSR2},
    low_level::raise,
};

fn raised_flags(drain: &DrainSignals) -> (bool, bool) {
    (
        drain.drain_or_stop.swap(false, Ordering::AcqRel),
        drain.drain_only.swap(false, Ordering::AcqRel),
    )
}

#[test]
fn should_set_only_the_flag_of_each_raised_drain_signal() {
    let drain = DrainSignals::register().unwrap();

    raise(SIGUSR2).unwrap();
    assert_eq!(raised_flags(&drain), (false, true), "SIGUSR2");

    raise(SIGUSR1).unwrap();
    assert_eq!(raised_flags(&drain), (true, false), "SIGUSR1");
}
