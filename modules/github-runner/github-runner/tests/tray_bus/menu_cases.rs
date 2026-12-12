use std::{sync::atomic::Ordering, thread, time::Duration};

use github_runner::{
    config::RepoKey,
    job_page::job_url,
    runtime_state::StatusMode,
    slot::state::{RunningJob, SlotState},
    tray::launch::{ChildCommand, child_spec},
};

use crate::{
    harness::{MenuNode, TrayRun, WAIT, until},
    look_cases::running_slot,
    systemd_stand_in::SystemdState,
};

fn job_entries(run: &TrayRun) -> Vec<MenuNode> {
    run.menu().find("Active jobs").unwrap().children.clone()
}

fn visible_labels(run: &TrayRun) -> Vec<String> {
    job_entries(run)
        .into_iter()
        .filter(|entry| entry.visible)
        .map(|entry| entry.label)
        .collect()
}

fn wait_for_jobs(run: &TrayRun, labels: &[&str]) {
    until(WAIT, || (visible_labels(run) == labels).then_some(()));
}

fn spec_line(command: &ChildCommand) -> String {
    child_spec(command).argv[1..].join(" ")
}

fn active_run(run_exit: i32) -> TrayRun {
    let run = TrayRun::start(SystemdState::active(), run_exit);
    run.write_status(StatusMode::Active, &[SlotState::Idle], true);
    run.wait_for_icon(WAIT, |icon| icon == "aegis-runner-idle");
    run
}

const CHECK: &str = "example-owner/example-repo: Check";

#[test]
fn should_keep_the_layout_and_the_item_ids_while_the_jobs_change() {
    let run = TrayRun::start(SystemdState::active(), 0);
    assert_eq!(job_entries(&run).len(), 64);
    assert!(job_entries(&run).iter().all(|entry| !entry.visible));
    let show_logs = run.item_id("Show the log");
    let updates = run.count_layout_updates();
    run.write_status(StatusMode::Active, &[SlotState::Idle], true);
    run.wait_for_icon(WAIT, |icon| icon == "aegis-runner-idle");
    run.write_status(
        StatusMode::Active,
        &[SlotState::Idle, SlotState::Idle],
        true,
    );
    run.write_status(
        StatusMode::Active,
        &[SlotState::Idle, running_slot("Check")],
        true,
    );
    wait_for_jobs(&run, &[CHECK]);
    run.write_status(
        StatusMode::Active,
        &[SlotState::Idle, SlotState::Idle],
        true,
    );
    wait_for_jobs(&run, &[]);
    thread::sleep(Duration::from_millis(300));
    assert_eq!(updates.load(Ordering::SeqCst), 0);
    assert_eq!(job_entries(&run).len(), 64);
    run.click_id(show_logs);
    until(WAIT, || (run.run_calls().len() == 1).then_some(()));
    assert_eq!(run.run_calls(), [spec_line(&ChildCommand::ShowLogs)]);
}

#[test]
fn should_refuse_the_entry_of_a_slot_that_turned_idle() {
    let run = active_run(0);
    run.write_status(StatusMode::Active, &[running_slot("Check")], true);
    wait_for_jobs(&run, &[CHECK]);
    let entry = run.item_id(CHECK);
    run.write_status(StatusMode::Active, &[SlotState::Idle], true);
    wait_for_jobs(&run, &[]);
    run.click_id(entry);
    until(WAIT, || {
        run.desktop
            .shown()
            .iter()
            .any(|shown| shown.summary == "Open the job page of slot 0 not sent")
            .then_some(())
    });
    assert_eq!(run.run_calls(), Vec::<String>::new());
}

#[test]
fn should_start_the_log_and_the_job_page_through_systemd_run() {
    let run = active_run(0);
    run.write_status(StatusMode::Active, &[running_slot("Check")], true);
    wait_for_jobs(&run, &[CHECK]);
    run.click(CHECK);
    until(WAIT, || (run.run_calls().len() == 1).then_some(()));
    run.click("Show the log");
    until(WAIT, || (run.run_calls().len() == 2).then_some(()));
    let job = RunningJob {
        job_id: 222,
        run_id: Some(111),
        name: "Check".to_owned(),
    };
    let page = job_url(&RepoKey::parse("example-owner/example-repo").unwrap(), &job);
    assert_eq!(
        run.run_calls(),
        [
            spec_line(&ChildCommand::OpenPage(page)),
            spec_line(&ChildCommand::ShowLogs)
        ]
    );
}

#[test]
fn should_notify_the_exit_status_of_a_failed_child() {
    let run = active_run(1);
    run.click("Show the log");
    let body = until(WAIT, || {
        run.desktop
            .shown()
            .into_iter()
            .find(|shown| shown.summary == "Show the log failed")
            .map(|shown| shown.body)
    });
    assert!(body.starts_with("exit status: 1; "), "{body}");
}
