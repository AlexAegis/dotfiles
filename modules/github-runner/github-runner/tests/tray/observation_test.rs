use std::time::Duration;

use github_runner::{
    runtime_state::{StatusFile, StatusMode, Untrusted},
    tray::observation::{RunnerObservation, StatusReading},
};

use crate::fixtures::{Scene, WALL};

fn untrusted(observation: &RunnerObservation) -> Option<&Untrusted> {
    match &observation.status {
        StatusReading::Untrusted(untrusted) => Some(untrusted),
        StatusReading::Trusted(_) | StatusReading::Unreadable(_) => None,
    }
}

#[test]
fn should_trust_only_a_status_file_of_the_main_process() {
    let trusted = Scene::active(StatusMode::Active, &[]).observe();
    assert!(trusted.snapshot().is_some());
    let other = Scene::active(StatusMode::Active, &[])
        .with_snapshot(|snapshot| snapshot.pid = 7)
        .observe();
    assert_eq!(untrusted(&other), Some(&Untrusted::OtherPid(7)));
    let stopped = Scene::unit("inactive")
        .with_file(StatusMode::Active, &[])
        .observe();
    assert_eq!(untrusted(&stopped), Some(&Untrusted::NoMainProcess));
    let not_loaded = Scene::not_loaded()
        .with_file(StatusMode::Active, &[])
        .observe();
    assert_eq!(untrusted(&not_loaded), Some(&Untrusted::NoMainProcess));
}

#[test]
fn should_keep_the_errors_of_an_unreadable_file_and_of_a_failed_unit_read() {
    let unreadable = Scene {
        file: Err("permission denied".to_owned()),
        ..Scene::active(StatusMode::Active, &[])
    }
    .observe();
    assert_eq!(
        unreadable.status,
        StatusReading::Unreadable("permission denied".to_owned())
    );
    let failed_read = Scene {
        unit: Err("no answer".to_owned()),
        ..Scene::active(StatusMode::Active, &[])
    }
    .observe();
    assert_eq!(failed_read.unit, Err("no answer".to_owned()));
    assert_eq!(untrusted(&failed_read), Some(&Untrusted::NoMainProcess));
    assert_eq!(failed_read.main_age, None);
}

#[test]
fn should_measure_the_status_age_on_the_wall_clock_and_stop_at_zero() {
    let fresh = Scene::active(StatusMode::Active, &[])
        .with_status_age(42)
        .observe();
    assert_eq!(fresh.status_age, Some(Duration::from_secs(42)));
    let future = Scene::active(StatusMode::Active, &[])
        .with_snapshot(|snapshot| snapshot.updated_unix_secs = WALL + 60)
        .observe();
    assert_eq!(future.status_age, Some(Duration::ZERO));
    let missing = Scene::unit("active").observe();
    assert_eq!(missing.status_age, None);
    assert_eq!(untrusted(&missing), Some(&Untrusted::Missing));
    let corrupt = Scene {
        file: Ok(StatusFile::Corrupt("bad".to_owned())),
        ..Scene::unit("active")
    }
    .observe();
    assert_eq!(
        untrusted(&corrupt),
        Some(&Untrusted::Corrupt("bad".to_owned()))
    );
}

#[test]
fn should_measure_the_main_age_only_for_a_start_stamp_before_now() {
    let never = Scene::unit("active").with_main_age(None).observe();
    assert_eq!(never.main_age, None);
    let recent = Scene::unit("active")
        .with_main_age(Some(Duration::from_secs(5)))
        .observe();
    assert_eq!(recent.main_age, Some(Duration::from_secs(5)));
    let after_now = Scene::unit("active")
        .with_reading(|reading| {
            reading.main_start_monotonic_micros =
                u64::try_from(crate::fixtures::MONOTONIC.as_micros()).unwrap() + 1;
        })
        .observe();
    assert_eq!(after_now.main_age, None);
}

#[test]
fn should_show_connecting_before_the_first_read() {
    let connecting = RunnerObservation::connecting();
    assert_eq!(connecting.unit, Err("connecting".to_owned()));
    assert_eq!(connecting.snapshot(), None);
}
