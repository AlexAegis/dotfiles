mod end_to_end_setup;

use std::{
    path::Path,
    process, thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use approval_queue::queue_folder::QueueFolder;
use end_to_end_setup::{ListInTerminal, ServedHook, USER};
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

#[test]
fn should_auto_dismiss_remotely_and_suppress_local_dismissal_until_next_incident() {
    let runtime_folder = TempDir::new().unwrap();
    let queue = QueueFolder::in_runtime_folder(runtime_folder.path());
    queue.create().unwrap();
    let mut list = ListInTerminal::open(runtime_folder.path());
    let opened = Instant::now();
    while !queue.has_open_list().unwrap() {
        assert!(opened.elapsed() < Duration::from_secs(30), "no list opened");
        thread::sleep(Duration::from_millis(20));
    }

    let t1 = now_millis();
    send_active(
        runtime_folder.path(),
        "agy-e2e-1",
        t1,
        "Antigravity-needs-approval",
        Some("Run-cargo-test"),
    );
    list.wait_for_text("NOTIFICATION");
    list.wait_for_text("Antigravity-needs-approval");
    list.wait_for_text("Run-cargo-test");

    send_dismissed(runtime_folder.path(), "agy-e2e-1", t1 + 1);
    list.wait_for_text("waits");

    let t2 = now_millis().max(t1 + 2);
    send_active(
        runtime_folder.path(),
        "agy-e2e-2",
        t2,
        "First-local-dismiss",
        None,
    );
    list.wait_for_text("First-local-dismiss");
    thread::sleep(Duration::from_millis(1200));
    list.press("d");
    list.wait_for_text("waits");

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
    list.wait_for_text("Second-incident-reappeared");
    list.close();
}
