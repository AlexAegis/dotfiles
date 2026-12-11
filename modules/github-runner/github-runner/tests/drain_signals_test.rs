use std::sync::atomic::Ordering;

use github_runner::{slot::state::SupervisorMode, supervisor::DrainSignals};

fn signals(drain_or_stop: bool, drain_only: bool) -> DrainSignals {
    let signals = DrainSignals::default();
    signals
        .drain_or_stop
        .store(drain_or_stop, Ordering::Release);
    signals.drain_only.store(drain_only, Ordering::Release);
    signals
}

#[test]
fn should_apply_each_combination_of_the_drain_flags_to_each_mode() {
    use SupervisorMode::{Active, Draining, ShuttingDown};
    let rows = [
        (Active, false, false, Active),
        (Active, true, false, Draining),
        (Active, false, true, Draining),
        (Active, true, true, Draining),
        (Draining, false, false, Draining),
        (Draining, true, false, ShuttingDown),
        (Draining, false, true, Draining),
        (Draining, true, true, ShuttingDown),
        (ShuttingDown, false, false, ShuttingDown),
        (ShuttingDown, true, false, ShuttingDown),
        (ShuttingDown, false, true, ShuttingDown),
        (ShuttingDown, true, true, ShuttingDown),
    ];
    for (mode, drain_or_stop, drain_only, expected) in rows {
        let flags = signals(drain_or_stop, drain_only);
        assert_eq!(
            flags.apply(mode),
            expected,
            "{mode:?} with SIGUSR1 {drain_or_stop} and SIGUSR2 {drain_only}"
        );
        assert!(!flags.drain_or_stop.load(Ordering::Acquire));
        assert!(!flags.drain_only.load(Ordering::Acquire));
    }
}
