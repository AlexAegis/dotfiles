mod end_to_end_setup;

use std::{
    path::Path,
    process, thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use approval_queue::{CommandCenter, queue_folder::QueueFolder};
use command_center_api::{Command, Outcome, Snapshot, Update, Window};
use end_to_end_setup::{LINE_WAIT, ServedHook, USER};
use serde_json::json;
use tempfile::TempDir;

fn now_millis() -> u64 {
    u64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap()
}

fn send_active(runtime_folder: &Path, id: &str, sent_at: u64, title: &str, body: Option<&str>) {
    let mut payload = json!({
        "version": 1,
        "kind": "notification",
        "state": "active",
        "id": id,
        "host": "antigravity",
        "user": USER,
        "pid": process::id(),
        "sent_at": sent_at,
        "title": title,
    });
    if let Some(body) = body {
        payload["body"] = json!(body);
    }
    let mut hook = ServedHook::connect(runtime_folder);
    hook.send(&payload.to_string());
    assert_eq!(hook.line_within(Duration::from_secs(5)), None);
    hook.leave();
}

fn send_dismissed(runtime_folder: &Path, id: &str, sent_at: u64) {
    let payload = json!({
        "version": 1,
        "kind": "notification",
        "state": "dismissed",
        "id": id,
        "user": USER,
        "pid": process::id(),
        "sent_at": sent_at,
    });
    let mut hook = ServedHook::connect(runtime_folder);
    hook.send(&payload.to_string());
    assert_eq!(hook.line_within(Duration::from_secs(5)), None);
    hook.leave();
}

fn wait_snapshot(window: &Window, ready: impl Fn(&Snapshot) -> bool) -> Snapshot {
    let deadline = Instant::now() + LINE_WAIT;
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "Expected snapshot did not arrive in time");
        if let Some(snapshot) = window.receive(left).and_then(|update| update.snapshot)
            && ready(&snapshot)
        {
            return snapshot;
        }
    }
}

#[test]
fn should_auto_dismiss_remotely_and_suppress_local_dismissal_until_next_incident() {
    let runtime_folder = TempDir::new().unwrap();
    let queue = QueueFolder::in_runtime_folder(runtime_folder.path());
    queue.create().unwrap();
    let window = CommandCenter::new(queue.clone()).open_window().unwrap();
    assert!(window.receive(LINE_WAIT).unwrap().snapshot.is_some());
    assert!(queue.has_open_list().unwrap());

    let t1 = now_millis();
    send_active(
        runtime_folder.path(),
        "agy-e2e-1",
        t1,
        "Antigravity-needs-approval",
        Some("Run-cargo-test"),
    );
    wait_snapshot(&window, |snapshot| {
        snapshot.notifications.first().is_some_and(|item| {
            item.notification.content.title == "Antigravity-needs-approval"
                && item.notification.content.body.as_deref() == Some("Run-cargo-test")
        })
    });

    send_dismissed(runtime_folder.path(), "agy-e2e-1", t1 + 1);
    wait_snapshot(&window, |snapshot| snapshot.notifications.is_empty());

    let t2 = now_millis().max(t1 + 2);
    send_active(
        runtime_folder.path(),
        "agy-e2e-2",
        t2,
        "First-local-dismiss",
        None,
    );
    let shown = wait_snapshot(&window, |snapshot| {
        snapshot
            .notifications
            .first()
            .is_some_and(|item| item.notification.content.title == "First-local-dismiss")
    });
    let item = &shown.notifications[0];
    let seq = window
        .submit(Command::Dismiss {
            key: item.key.clone(),
            incident_sent_at: item.notification.incident_sent_at,
        })
        .unwrap();
    let deadline = Instant::now() + LINE_WAIT;
    let mut recorded = false;
    let mut cleared = false;
    while !(recorded && cleared) {
        let left = deadline.saturating_duration_since(Instant::now());
        assert!(!left.is_zero(), "Dismissal did not complete in time");
        let Update {
            snapshot, results, ..
        } = window.receive(left).unwrap();
        if results
            .iter()
            .any(|result| result.sequence == seq && result.outcome == Outcome::Recorded)
        {
            recorded = true;
        }
        if snapshot.is_some_and(|s| s.notifications.is_empty()) {
            cleared = true;
        }
    }

    send_active(
        runtime_folder.path(),
        "agy-e2e-2",
        t2 + 1,
        "Should-stay-suppressed",
        None,
    );
    thread::sleep(Duration::from_millis(600));
    assert_eq!(queue.notifications(now_millis() / 1000).unwrap(), []);

    send_dismissed(runtime_folder.path(), "agy-e2e-2", t2 + 2);
    send_active(
        runtime_folder.path(),
        "agy-e2e-2",
        t2 + 3,
        "Second-incident-reappeared",
        None,
    );
    wait_snapshot(&window, |snapshot| {
        snapshot
            .notifications
            .first()
            .is_some_and(|item| item.notification.content.title == "Second-incident-reappeared")
    });
    window.close(LINE_WAIT);
    assert!(!queue.has_open_list().unwrap());
}
