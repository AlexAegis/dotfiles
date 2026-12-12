use std::{process, time::Duration};

use github_runner::{
    clock,
    config::RepoKey,
    runtime_state::StatusMode,
    slot::state::{RunnerRef, RunningJob, SlotState},
};

use crate::{
    harness::{TrayRun, WAIT},
    systemd_stand_in::{SystemdState, UNIT_PATH, UnitRow},
};

pub fn running_slot(name: &str) -> SlotState {
    let now = std::time::Instant::now();
    SlotState::Running {
        runner: RunnerRef {
            repo: RepoKey::parse("example-owner/example-repo").unwrap(),
            runner_id: 42,
            runner_name: "aegis-vm-box-s0-1-1".to_owned(),
        },
        busy_since: now,
        job: Some(RunningJob {
            job_id: 222,
            run_id: Some(111),
            name: name.to_owned(),
        }),
        deadline: now,
    }
}

fn row(active_state: &str, change: impl FnOnce(&mut UnitRow)) -> SystemdState {
    let mut row = UnitRow::new(active_state);
    change(&mut row);
    SystemdState::unit(row)
}

fn shows(state: SystemdState, icon: &str) -> TrayRun {
    let run = TrayRun::start(state, 0);
    run.wait_for_icon(WAIT, |shown| shown == icon);
    run
}

fn has_no_property_read(run: &TrayRun) -> bool {
    run.systemd
        .call_texts()
        .iter()
        .all(|text| text.starts_with("ListUnitsByPatterns("))
}

#[test]
fn should_show_a_unit_that_systemd_has_not_loaded_as_stopped_without_a_property_read() {
    let run = shows(SystemdState::default(), "aegis-runner-stopped");
    assert!(has_no_property_read(&run), "{:?}", run.systemd.call_texts());
    assert_eq!(
        run.systemd.call_texts()[0],
        r#"ListUnitsByPatterns([], ["aegis-runner.service"])"#
    );
}

#[test]
fn should_show_an_inactive_unit_as_stopped_without_a_property_read() {
    let run = shows(row("inactive", |_| {}), "aegis-runner-stopped");
    assert!(has_no_property_read(&run), "{:?}", run.systemd.call_texts());
}

#[test]
fn should_spin_for_a_running_job_with_the_properties_read_on_the_path_of_the_row() {
    let run = TrayRun::start(SystemdState::active(), 0);
    run.write_status(StatusMode::Active, &[running_slot("Check")], true);
    run.wait_for_icon(WAIT, |icon| icon.starts_with("aegis-runner-working-"));
    let reads: Vec<_> = run
        .systemd
        .calls()
        .into_iter()
        .filter(|call| call.text.starts_with("Get("))
        .collect();
    assert_ne!(reads.len(), 0);
    assert!(reads.iter().all(|call| call.path == UNIT_PATH));
}

#[test]
fn should_show_a_unit_in_auto_restart_as_failed_with_its_tooltip_as_markup() {
    let run = shows(
        row("activating", |row| {
            row.sub_state = "auto-restart".to_owned();
        }),
        "aegis-runner-failed",
    );
    assert_eq!(run.attention_icon().unwrap(), "aegis-runner-failed");
    assert_eq!(
        run.tooltip().unwrap(),
        (
            "Aegis runner".to_owned(),
            "<span>failed, restarting after a failure</span>".to_owned()
        )
    );
}

#[test]
fn should_show_an_inactive_unit_with_a_job_as_busy() {
    shows(row("inactive", |row| row.job_id = 5), "aegis-runner-busy");
}

#[test]
fn should_show_a_unit_without_its_unit_file_as_unknown() {
    for state in ["inactive", "failed"] {
        shows(
            row(state, |row| row.load_state = "not-found".to_owned()),
            "aegis-runner-unknown",
        );
    }
}

#[test]
fn should_show_a_recent_automatic_restart_as_failed() {
    let started = clock::monotonic().saturating_sub(Duration::from_secs(5));
    let run = TrayRun::start(
        SystemdState {
            n_restarts: 2,
            main_pid: process::id(),
            start_monotonic_micros: u64::try_from(started.as_micros()).unwrap(),
            ..SystemdState::active()
        },
        0,
    );
    run.write_status(StatusMode::Active, &[SlotState::Idle], true);
    run.wait_for_icon(WAIT, |icon| icon == "aegis-runner-failed");
}
