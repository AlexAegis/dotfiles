use std::{
    os::unix::process::ExitStatusExt,
    path::Path,
    thread,
    time::{Duration, Instant},
};

use github_runner::tray::{
    children::{ChildEnd, ChildOutcome, ChildRunner, MAX_CHILDREN, NotStarted},
    launch::{ChildCommand, CommandSpec},
};
use tempfile::TempDir;

use crate::executable_script::write_executable_out_of_process;

fn program(folder: &Path, name: &str, body: &str) -> CommandSpec {
    let path = folder.join(name);
    write_executable_out_of_process(&path, &format!("#!/bin/sh\n{body}\n"));
    CommandSpec {
        argv: vec![path.to_str().unwrap().to_owned()],
        timeout: Duration::from_secs(10),
    }
}

fn ends(runner: &mut ChildRunner, count: usize, now: Instant) -> Vec<ChildEnd> {
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut ended = Vec::new();
    while ended.len() < count {
        assert!(Instant::now() < deadline, "children did not end");
        ended.extend(runner.reap(now));
        thread::sleep(Duration::from_millis(5));
    }
    ended
}

fn outcome(spec: &CommandSpec, now: Instant, reap_at: Instant) -> ChildOutcome {
    let mut runner = ChildRunner::default();
    runner.start(ChildCommand::ShowLogs, spec, now).unwrap();
    let mut ended = ends(&mut runner, 1, reap_at);
    assert_eq!(ended[0].command, ChildCommand::ShowLogs);
    ended.remove(0).outcome
}

#[test]
fn should_report_the_exit_status_of_each_child() {
    let folder = TempDir::new().unwrap();
    let now = Instant::now();
    let success = outcome(&program(folder.path(), "ok", "exit 0"), now, now);
    assert_eq!(success, ChildOutcome::Exited(ExitStatusExt::from_raw(0)));
    let failure = outcome(&program(folder.path(), "fails", "exit 1"), now, now);
    assert!(matches!(failure, ChildOutcome::Exited(status) if status.code() == Some(1)));
    let signal = outcome(&program(folder.path(), "term", "kill -TERM $$"), now, now);
    assert!(matches!(signal, ChildOutcome::Exited(status) if status.signal() == Some(15)));
}

#[test]
fn should_kill_a_child_past_its_time_limit_and_report_it_as_timed_out() {
    let folder = TempDir::new().unwrap();
    let now = Instant::now();
    let sleeper = program(folder.path(), "sleeper", "exec sleep 30");
    let timed_out = outcome(&sleeper, now, now + Duration::from_secs(11));
    assert_eq!(timed_out, ChildOutcome::TimedOut);
    let at_deadline = outcome(&sleeper, now, now + sleeper.timeout);
    assert_eq!(at_deadline, ChildOutcome::TimedOut);
}

#[test]
fn should_refuse_a_fifth_child_and_a_missing_program() {
    let folder = TempDir::new().unwrap();
    let now = Instant::now();
    let sleeper = program(folder.path(), "sleeper", "exec sleep 30");
    let mut runner = ChildRunner::default();
    for _ in 0..MAX_CHILDREN {
        runner.start(ChildCommand::ShowLogs, &sleeper, now).unwrap();
    }
    assert_eq!(
        runner.start(ChildCommand::ShowLogs, &sleeper, now),
        Err(NotStarted::Full)
    );
    let ended = ends(&mut runner, MAX_CHILDREN, now + Duration::from_secs(11));
    assert!(
        ended
            .iter()
            .all(|end| end.outcome == ChildOutcome::TimedOut)
    );
    let missing = CommandSpec {
        argv: vec![folder.path().join("missing").to_str().unwrap().to_owned()],
        timeout: Duration::from_secs(10),
    };
    assert!(matches!(
        runner.start(ChildCommand::ShowLogs, &missing, now),
        Err(NotStarted::Spawn(_))
    ));
}

#[test]
fn should_return_from_start_and_reap_without_a_wait_for_a_running_child() {
    let folder = TempDir::new().unwrap();
    let sleeper = program(folder.path(), "sleeper", "exec sleep 30");
    let mut runner = ChildRunner::default();
    let began = Instant::now();
    runner
        .start(ChildCommand::ShowLogs, &sleeper, began)
        .unwrap();
    assert_eq!(runner.reap(began), Vec::new());
    assert!(began.elapsed() < Duration::from_secs(1));
    ends(&mut runner, 1, began + Duration::from_secs(11));
}
