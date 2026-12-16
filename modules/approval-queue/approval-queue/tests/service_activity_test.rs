mod end_to_end_setup;

use std::{
    fs::{self, File},
    io::Write,
    net::Shutdown,
    os::unix::fs::PermissionsExt,
    process, thread,
    time::{Duration, Instant, UNIX_EPOCH},
};

use approval_queue::{
    alerts::Alerts,
    queue_folder::{MAX_SESSIONS_OF_USER, QueueFolder},
    session_state::SessionReport,
};
use end_to_end_setup::{ServedHook, USER};
use serde_json::{Value, json};
use tempfile::TempDir;

const FIRST: &str = "0123456789abcdef0123456789abcdef";
const NEXT: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

#[test]
fn should_ping_once_per_idle_period_even_with_identical_timestamps() {
    let runtime = TempDir::new().unwrap();
    let queue = queue(&runtime);
    let mut alerts = Alerts::new(queue.clone(), runtime.path().join("settings"));
    let start = Instant::now();
    for (period, elapsed, expected) in [
        (FIRST, 100, Some(1)),
        (FIRST, 200, None),
        (NEXT, 300, Some(1)),
    ] {
        let line = SessionReport::parse(&report("idle", period).to_string()).unwrap();
        queue.report_session(&line, 1000, true).unwrap();
        let refreshed = alerts
            .refresh(
                start + Duration::from_secs(elapsed),
                UNIX_EPOCH + Duration::from_secs(1000 + elapsed),
                true,
            )
            .unwrap();
        assert_eq!(refreshed.pinged, expected);
    }
}

fn report(state: &str, id: &str) -> Value {
    json!({
        "version":1,"kind":"session","host":"opencode","user":USER,"session":"ses_1",
        "folder":"/project","pid":process::id(),"state":state,"sent_at":1000,"activity_id":id
    })
}

fn send(runtime: &TempDir, line: &Value) -> ServedHook {
    let mut hook = ServedHook::connect(runtime.path());
    hook.send(&line.to_string());
    hook
}

fn receive(mut hook: ServedHook) -> Value {
    let result = hook.line();
    hook.leave();
    serde_json::from_str(&result).unwrap()
}

fn wait_for_directory(hook: &mut ServedHook, runtime: &TempDir) {
    let folder = runtime
        .path()
        .join("approval-queue/sessions")
        .canonicalize()
        .unwrap();
    let descriptors = format!("/proc/{}/fd", hook.service.id());
    while !fs::read_dir(&descriptors)
        .unwrap()
        .flatten()
        .any(|entry| fs::read_link(entry.path()).is_ok_and(|path| path == folder))
    {
        assert!(hook.service.try_wait().unwrap().is_none());
        assert!(hook.connected.elapsed() < end_to_end_setup::LINE_WAIT);
        thread::yield_now();
    }
}

fn queue(runtime: &TempDir) -> QueueFolder {
    let queue = QueueFolder::in_runtime_folder(runtime.path());
    queue.create().unwrap();
    queue
}

#[test]
fn should_acknowledge_only_applied_reports_and_restart_the_timer_for_a_new_period() {
    let runtime = TempDir::new().unwrap();
    let queue = queue(&runtime);
    let mut line = report("idle", FIRST);
    line["seconds_ago"] = json!(123);
    assert_eq!(receive(send(&runtime, &line)), json!({"activity_id":FIRST}));
    let first = queue.sessions().unwrap().remove(0).state;
    line["seconds_ago"] = json!(0);
    assert_eq!(receive(send(&runtime, &line)), json!({"activity_id":FIRST}));
    assert_eq!(queue.sessions().unwrap()[0].state.since, first.since);
    line["sent_at"] = json!(999);
    assert!(receive(send(&runtime, &line))["error"].is_string());
    assert_eq!(queue.sessions().unwrap()[0].state.sent_at, 1000);
    assert_eq!(
        receive(send(&runtime, &report("idle", NEXT))),
        json!({"activity_id":NEXT})
    );
    assert!(queue.sessions().unwrap()[0].state.since >= first.since + 123);
    for _ in 0..2 {
        assert_eq!(
            receive(send(&runtime, &report("ended", FIRST))),
            json!({"activity_id":FIRST})
        );
        assert_eq!(queue.sessions().unwrap(), []);
    }
}

#[test]
fn should_reject_invalid_periods_and_buffered_trailing_bytes() {
    for invalid in [
        Value::Null,
        json!(""),
        json!(FIRST.to_uppercase()),
        json!("g".repeat(32)),
    ] {
        let mut line = report("active", FIRST);
        line["activity_id"] = invalid;
        assert!(SessionReport::parse(&line.to_string()).is_err());
    }
    let runtime = TempDir::new().unwrap();
    let mut hook = ServedHook::connect(runtime.path());
    hook.send(&format!("{}\nextra", report("active", FIRST)));
    assert!(receive(hook)["error"].is_string());
    assert_eq!(queue(&runtime).sessions().unwrap(), []);
}

#[test]
fn should_recheck_the_sender_under_the_same_lock_as_pruning_and_removal() {
    let runtime = TempDir::new().unwrap();
    let queue = queue(&runtime);
    let folder = runtime.path().join("approval-queue/sessions");
    let invalid = folder.join("bad.json");
    fs::write(&invalid, b"{").unwrap();
    let lock = File::open(&folder).unwrap();
    lock.lock().unwrap();
    assert_eq!(queue.sessions().unwrap(), []);
    assert!(invalid.exists());
    let mut closed = send(&runtime, &report("active", FIRST));
    let mut extra = send(&runtime, &report("active", NEXT));
    for hook in [&mut closed, &mut extra] {
        wait_for_directory(hook, &runtime);
    }
    closed.client.shutdown(Shutdown::Write).unwrap();
    extra.client.write_all(b"x").unwrap();
    lock.unlock().unwrap();
    assert!(receive(closed)["error"].is_string());
    assert!(receive(extra)["error"].is_string());
    assert_eq!(queue.sessions().unwrap(), []);
    assert!(!invalid.exists());
}

#[test]
fn should_preserve_an_acknowledged_period_after_a_read_error() {
    let runtime = TempDir::new().unwrap();
    let queue = queue(&runtime);
    let line = report("idle", FIRST);
    assert_eq!(receive(send(&runtime, &line)), json!({"activity_id":FIRST}));
    let stored = queue.sessions().unwrap();
    assert_eq!(stored.len(), 1);
    let path = runtime.path().join("approval-queue/sessions/ses_1.json");
    let original = fs::metadata(&path).unwrap().permissions();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
    if File::open(&path).is_err() {
        assert_eq!(queue.sessions().unwrap(), []);
        queue.forget_session("ses_1", None);
        assert!(receive(send(&runtime, &report("ended", NEXT)))["error"].is_string());
    }
    fs::set_permissions(&path, original).unwrap();
    assert_eq!(queue.sessions().unwrap(), stored);
}

fn with_unreadable_session(runtime: &TempDir, check: impl FnOnce()) {
    let path = runtime.path().join("approval-queue/sessions/ses_1.json");
    let saved = runtime.path().join("saved");
    fs::rename(&path, &saved).unwrap();
    fs::create_dir(&path).unwrap();
    check();
    fs::remove_dir(&path).unwrap();
    fs::rename(saved, path).unwrap();
}

#[test]
fn should_not_repeat_an_idle_ping_after_a_read_error() {
    let runtime = TempDir::new().unwrap();
    let queue = queue(&runtime);
    let mut alerts = Alerts::new(queue.clone(), runtime.path().join("settings"));
    let start = Instant::now();
    let mut refresh = |elapsed| {
        let time = Duration::from_secs(elapsed);
        let result = alerts
            .refresh(
                start + time,
                UNIX_EPOCH + Duration::from_secs(1000) + time,
                true,
            )
            .unwrap();
        (result.view.idle_sessions, result.pinged)
    };
    let idle = |period| {
        let line = SessionReport::parse(&report("idle", period).to_string()).unwrap();
        queue.report_session(&line, 1000, true).unwrap();
    };
    idle(FIRST);
    assert_eq!(refresh(100), (1, Some(1)));
    with_unreadable_session(&runtime, || assert_eq!(refresh(200), (0, None)));
    assert_eq!(refresh(300), (1, None));
    idle(NEXT);
    assert_eq!(refresh(400), (1, Some(1)));
}

#[test]
fn should_ping_only_once_when_the_clock_moves_back_below_the_idle_threshold() {
    for legacy in [false, true] {
        let runtime = TempDir::new().unwrap();
        let queue = queue(&runtime);
        let mut alerts = Alerts::new(queue.clone(), runtime.path().join("settings"));
        let mut line = report("idle", FIRST);
        if legacy {
            line.as_object_mut().unwrap().remove("activity_id");
        }
        let report = SessionReport::parse(&line.to_string()).unwrap();
        queue.report_session(&report, 1000, true).unwrap();
        let start = Instant::now();
        for (elapsed, wall, count, ping) in [
            (60, 1060, 1, Some(1)),
            (61, 1059, 0, None),
            (183, 1180, 1, None),
        ] {
            let result = alerts
                .refresh(
                    start + Duration::from_secs(elapsed),
                    UNIX_EPOCH + Duration::from_secs(wall),
                    true,
                )
                .unwrap();
            assert_eq!((result.view.idle_sessions, result.pinged), (count, ping));
        }
    }
}

#[test]
fn should_count_an_unreadable_session_against_both_quotas_until_recovery() {
    let runtime = TempDir::new().unwrap();
    let queue = queue(&runtime);
    let add = |session: &str, owner: bool| {
        let mut line = report("active", FIRST);
        line["user"] = json!(if owner { USER } else { "other" });
        line["session"] = json!(session);
        queue.report_session(
            &SessionReport::parse(&line.to_string()).unwrap(),
            1000,
            owner,
        )
    };
    for i in 1..MAX_SESSIONS_OF_USER {
        add(&format!("owner_{i}"), true).unwrap();
        add(&format!("other_{i}"), false).unwrap();
    }
    add("ses_1", true).unwrap();
    with_unreadable_session(&runtime, || {
        for owner in [true, false] {
            let error = add("extra", owner).unwrap_err();
            assert!(error.to_string().contains("sessions with a state"));
        }
    });
    assert!(add("extra", true).is_err());
    add("extra", false).unwrap();
    assert_eq!(queue.sessions().unwrap().len(), 2 * MAX_SESSIONS_OF_USER);
}

#[test]
fn should_keep_an_acknowledged_replacement_after_a_prune_or_an_abandoned_write() {
    let runtime = TempDir::new().unwrap();
    let queue = queue(&runtime);
    let mut stale = report("active", FIRST);
    stale["pid"] = json!(u32::MAX);
    let read = queue
        .report_session(
            &SessionReport::parse(&stale.to_string()).unwrap(),
            1000,
            true,
        )
        .unwrap();
    let lock = File::open(runtime.path().join("approval-queue/sessions")).unwrap();
    lock.lock().unwrap();
    let mut abandoned = send(&runtime, &report("ended", FIRST));
    wait_for_directory(&mut abandoned, &runtime);
    abandoned.client.shutdown(Shutdown::Write).unwrap();
    let mut replacement = send(&runtime, &report("idle", NEXT));
    wait_for_directory(&mut replacement, &runtime);
    assert_eq!(queue.sessions().unwrap(), []);
    lock.unlock().unwrap();
    assert_eq!(receive(replacement), json!({"activity_id":NEXT}));
    assert!(receive(abandoned)["error"].is_string());
    queue.forget_session("ses_1", read.as_ref());
    assert_eq!(
        queue.sessions().unwrap()[0].state.activity_id.as_deref(),
        Some(NEXT)
    );
}

#[test]
fn should_admit_one_of_two_writers_for_the_last_slot() {
    let runtime = TempDir::new().unwrap();
    let queue = queue(&runtime);
    let mut line = report("active", FIRST);
    for i in 1..MAX_SESSIONS_OF_USER {
        line["session"] = json!(format!("busy_{i}"));
        queue
            .report_session(
                &SessionReport::parse(&line.to_string()).unwrap(),
                1000,
                true,
            )
            .unwrap();
    }
    let lock = File::open(runtime.path().join("approval-queue/sessions")).unwrap();
    lock.lock().unwrap();
    let mut first = send(&runtime, &report("active", FIRST));
    line["session"] = json!("ses_2");
    let mut second = send(&runtime, &line);
    for hook in [&mut first, &mut second] {
        wait_for_directory(hook, &runtime);
    }
    lock.unlock().unwrap();
    let replies = [receive(first), receive(second)];
    assert_eq!(
        replies.iter().filter(|v| v["activity_id"] == FIRST).count(),
        1
    );
    assert_eq!(replies.iter().filter(|v| v["error"].is_string()).count(), 1);
    assert_eq!(queue.sessions().unwrap().len(), MAX_SESSIONS_OF_USER);
}

#[test]
fn should_not_restore_an_ended_session_from_a_delayed_disconnected_writer() {
    let runtime = TempDir::new().unwrap();
    let queue = queue(&runtime);
    let line = report("active", FIRST);
    assert_eq!(receive(send(&runtime, &line)), json!({"activity_id":FIRST}));
    let mut delayed = ServedHook::connect(runtime.path());
    delayed
        .client
        .write_all(line.to_string().as_bytes())
        .unwrap();
    assert_eq!(
        receive(send(&runtime, &report("ended", NEXT))),
        json!({"activity_id":NEXT})
    );
    let lock = File::open(runtime.path().join("approval-queue/sessions")).unwrap();
    lock.lock().unwrap();
    delayed.client.write_all(b"\n").unwrap();
    wait_for_directory(&mut delayed, &runtime);
    delayed.client.shutdown(Shutdown::Write).unwrap();
    lock.unlock().unwrap();
    assert!(receive(delayed)["error"].is_string());
    assert_eq!(queue.sessions().unwrap(), []);
}

#[test]
fn should_keep_the_timer_when_the_sender_cannot_read_the_first_receipt() {
    let runtime = TempDir::new().unwrap();
    let queue = queue(&runtime);
    let mut line = report("idle", FIRST);
    line["seconds_ago"] = json!(120);
    let mut hook = ServedHook::connect(runtime.path());
    hook.client.shutdown(Shutdown::Read).unwrap();
    hook.send(&line.to_string());
    hook.service.wait().unwrap();
    assert_eq!(hook.line(), "");
    let stored = queue.sessions().unwrap().remove(0).state;
    assert_eq!(stored.activity_id.as_deref(), Some(FIRST));
    line["sent_at"] = json!(1001);
    line["seconds_ago"] = json!(0);
    assert_eq!(receive(send(&runtime, &line)), json!({"activity_id":FIRST}));
    let retried = queue.sessions().unwrap().remove(0).state;
    assert_eq!(retried.sent_at, 1001);
    assert_eq!(retried.since, stored.since);
}
