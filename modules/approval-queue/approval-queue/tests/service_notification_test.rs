use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    net::Shutdown,
    os::{fd::OwnedFd, unix::net::UnixStream},
    path::Path,
    process::{self, Child, Command, Stdio},
    sync::{Barrier, mpsc},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::Result;
use approval_queue::{
    clock_reading::ClockReading,
    log_text,
    notification::{
        NotificationOutcome, NotificationReport, NotificationStatus, StoredNotification,
    },
    queue_folder::QueueFolder,
    service::{Sender, Served, Service},
};
use serde_json::{Value, json};
use tempfile::TempDir;

const OWNER: &str = "alex";
const NO_PROCESS: u32 = u32::MAX;

fn queue() -> (TempDir, QueueFolder) {
    let runtime_folder = TempDir::new().unwrap();
    let queue = QueueFolder::in_runtime_folder(runtime_folder.path());
    queue.create().unwrap();
    (runtime_folder, queue)
}

fn active_line(user: &str, id: &str, sent_at: u64) -> Value {
    json!({
        "version": 1,
        "kind": "notification",
        "state": "active",
        "id": id,
        "host": "antigravity",
        "user": user,
        "pid": process::id(),
        "sent_at": sent_at,
        "title": "Antigravity needs approval",
        "body": "Run cargo test",
    })
}

fn send_raw(
    queue: &QueueFolder,
    line: &str,
    sender: Sender,
    own_uid: u32,
    wall_millis: u64,
) -> (Result<Served>, String) {
    let (mut client, mut server) = UnixStream::pair().unwrap();
    client.write_all(format!("{line}\n").as_bytes()).unwrap();
    client.shutdown(Shutdown::Write).unwrap();
    let service = Service {
        queue,
        own_user: OWNER,
        own_uid,
        poll_interval: Duration::from_millis(5),
        longest_wait: Duration::from_millis(100),
        no_list_grace: Duration::from_millis(100),
    };
    let result = service.serve_at(&mut server, sender, &|| ClockReading {
        wall_millis,
        steady_millis: 0,
    });
    drop(server);
    let mut reply = String::new();
    client.read_to_string(&mut reply).unwrap();
    (result, reply)
}

fn send_as(
    queue: &QueueFolder,
    line: &str,
    sender_is_own_user: bool,
    wall_millis: u64,
) -> (Result<Served>, String) {
    let uid = rustix::process::getuid().as_raw();
    let own_uid = uid.wrapping_add(u32::from(!sender_is_own_user));
    send_raw(
        queue,
        line,
        Sender {
            uid,
            pid: process::id(),
        },
        own_uid,
        wall_millis,
    )
}

#[test]
fn should_store_and_remotely_dismiss_notifications_over_the_socket() {
    let (_dir, queue) = queue();
    let (served, reply) = send_as(
        &queue,
        &active_line("agent", "n1", 1_000_000).to_string(),
        false,
        1_000_000,
    );
    assert_eq!(reply, "");
    assert_eq!(
        served.unwrap(),
        Served::Notification(
            "n1".to_owned(),
            NotificationOutcome::Active {
                user: "agent".to_owned(),
                user_is_verified: false,
                host: "antigravity".to_owned(),
            }
        )
    );
    let listed = queue.notifications(1000).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, "n1");
    assert_eq!(
        listed[0].notification.content.title,
        "Antigravity needs approval"
    );

    let dismissed = json!({
        "version": 1,
        "kind": "notification",
        "state": "dismissed",
        "id": "n1",
        "user": "agent",
        "pid": process::id(),
        "sent_at": 1_000_100,
    });
    let (served, reply) = send_as(&queue, &dismissed.to_string(), false, 1_000_100);
    assert_eq!(reply, "");
    assert_eq!(
        served.unwrap(),
        Served::Notification(
            "n1".to_owned(),
            NotificationOutcome::Dismissed {
                user: "agent".to_owned(),
                user_is_verified: false,
            }
        )
    );
    assert_eq!(queue.notifications(1001).unwrap(), []);
}

#[test]
fn should_dispatch_unknown_and_non_object_kind_lines_explicitly() {
    let (_dir, queue) = queue();
    for (line, expected) in [
        ("{\"kind\":1}", "Report has another form"),
        ("{\"kind\":\"unknown\"}", "Report has another form"),
        ("[\"kind\"]", "Request has another form"),
        ("kind", "Request has another form"),
    ] {
        let (served, reply) = send_as(&queue, line, false, 1_000_000);
        assert!(served.is_err(), "{line}");
        assert_eq!(
            reply,
            format!("{}\n", json!({ "error": expected })),
            "{line}"
        );
    }
}

#[test]
fn should_verify_user_and_pid_ancestry_and_allow_ttl_without_pid() {
    let (_dir, queue) = queue();
    for (user, sender_is_own_user) in [("agent", true), (OWNER, false), ("root", false)] {
        let (served, reply) = send_as(
            &queue,
            &active_line(user, "u1", 1_000_000).to_string(),
            sender_is_own_user,
            1_000_000,
        );
        assert!(served.is_err(), "{user}");
        assert_eq!(
            reply,
            "{\"error\":\"Line names a user other than its sender\"}\n"
        );
    }

    let parent = rustix::process::getppid().unwrap().as_raw_nonzero().get();
    let mut with_parent = active_line("agent", "parent", 1_000_000);
    with_parent["pid"] = json!(parent);
    let (served, reply) = send_as(&queue, &with_parent.to_string(), false, 1_000_000);
    assert!(served.is_ok());
    assert_eq!(reply, "");

    let mut child = Command::new("sleep").arg("30").spawn().unwrap();
    for bad_pid in [child.id(), 1, NO_PROCESS] {
        let mut line = active_line("agent", "badpid", 1_000_000);
        line["pid"] = json!(bad_pid);
        let (served, reply) = send_as(&queue, &line.to_string(), false, 1_000_000);
        assert!(served.is_err(), "{bad_pid}");
        assert_eq!(
            reply,
            "{\"error\":\"Report field pid names neither its sender nor a process above it\"}\n"
        );
    }
    let bad_dismiss = json!({
        "version": 1,
        "kind": "notification",
        "state": "dismissed",
        "id": "badpid",
        "user": "agent",
        "pid": 1,
        "sent_at": 1_000_000,
    });
    let (served, reply) = send_as(&queue, &bad_dismiss.to_string(), false, 1_000_000);
    assert!(served.is_err());
    assert_eq!(
        reply,
        "{\"error\":\"Report field pid names neither its sender nor a process above it\"}\n"
    );
    child.kill().unwrap();
    child.wait().unwrap();

    let own_uid = rustix::process::getuid().as_raw();
    let (served, reply) = send_raw(
        &queue,
        &active_line("agent", "ownproc", 1_000_000).to_string(),
        Sender {
            uid: own_uid + 1,
            pid: process::id(),
        },
        own_uid,
        1_000_000,
    );
    assert!(served.is_err());
    assert_eq!(
        reply,
        "{\"error\":\"Report field pid names neither its sender nor a process above it\"}\n"
    );

    let ttl_only = json!({
        "version": 1,
        "kind": "notification",
        "state": "active",
        "id": "oneshot",
        "host": "cron",
        "user": OWNER,
        "ttl_secs": 30,
        "sent_at": 1_000_000,
        "title": "Build finished",
    });
    let (served, reply) = send_as(&queue, &ttl_only.to_string(), true, 1_000_000);
    assert!(served.is_ok());
    assert_eq!(reply, "");
    assert_eq!(queue.notifications(1029).unwrap().len(), 2);
    assert_eq!(queue.notifications(1030).unwrap().len(), 1);
}

#[test]
fn should_use_injected_clock_for_skew_and_format_journal_logs() {
    let (_dir, queue) = queue();
    let (served, reply) = send_as(
        &queue,
        &active_line("agent", "skew", 1_005_001).to_string(),
        false,
        1_000_000,
    );
    assert!(served.is_err());
    assert_eq!(
        reply,
        "{\"error\":\"Report field sent_at is after the time of the service\"}\n"
    );

    assert_eq!(
        log_text::notified(
            "n\n1",
            &NotificationOutcome::Active {
                user: "agent".to_owned(),
                user_is_verified: false,
                host: "agy\rhost".to_owned(),
            }
        ),
        "Notification n\\n1 of ?agent from agy\\rhost: active"
    );
    assert_eq!(
        log_text::notified(
            "n1",
            &NotificationOutcome::Dismissed {
                user: OWNER.to_owned(),
                user_is_verified: true,
            }
        ),
        "Notification n1 of alex: dismissed"
    );
    assert_eq!(
        log_text::notified("n1", &NotificationOutcome::Kept),
        "Notification n1: kept"
    );
}

fn spawn_serve(runtime_dir: &Path) -> (UnixStream, Child) {
    let (client, server) = UnixStream::pair().unwrap();
    let child = Command::new(env!("CARGO_BIN_EXE_approval-queue-serve"))
        .env("XDG_RUNTIME_DIR", runtime_dir)
        .env("USER", "tester")
        .stdin(Stdio::from(OwnedFd::from(server)))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    (client, child)
}

fn read_record(runtime_dir: &Path, key: &str) -> StoredNotification {
    let path = runtime_dir.join(format!("approval-queue/notifications/{key}.json"));
    serde_json::from_slice(&fs::read(path).unwrap()).unwrap()
}

#[test]
fn should_serialize_concurrent_multi_process_report_and_local_dismiss_writers() {
    let (dir, queue) = queue();
    let base_ms = u64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap()
    .saturating_sub(10_000);

    let initial =
        NotificationReport::parse(&active_line("tester", "lock-check", base_ms).to_string())
            .unwrap();
    queue.report_notification(&initial, base_ms, true).unwrap();
    let lock = OpenOptions::new()
        .write(true)
        .open(dir.path().join("approval-queue/notifications.lock"))
        .unwrap();
    lock.lock().unwrap();
    let (mut client, mut child) = spawn_serve(dir.path());
    let update = active_line("tester", "lock-check", base_ms + 1);
    client.write_all(format!("{update}\n").as_bytes()).unwrap();
    let _ = client.shutdown(Shutdown::Write);
    let (done_tx, done_rx) = mpsc::channel();
    thread::scope(|scope| {
        scope.spawn(|| {
            let dismissed = queue
                .dismiss_notification("own.lock-check", base_ms, base_ms / 1000)
                .unwrap();
            done_tx.send(dismissed).unwrap();
        });
        thread::sleep(Duration::from_millis(80));
        assert!(child.try_wait().unwrap().is_none());
        assert!(done_rx.try_recv().is_err());
        let unchanged = read_record(dir.path(), "own.lock-check");
        assert!(unchanged.is_active());
        assert_eq!(unchanged.last_sent_at, base_ms);
        drop(lock);
        assert!(child.wait().unwrap().success());
        assert!(done_rx.recv_timeout(Duration::from_secs(5)).unwrap());
    });
    let after_lock = read_record(dir.path(), "own.lock-check");
    assert!(matches!(
        after_lock.status,
        NotificationStatus::DismissedLocally { .. }
    ));
    assert_eq!(after_lock.last_sent_at, base_ms + 1);

    for round in 0..4u64 {
        let id = format!("race-{round}");
        let key = format!("own.{id}");
        let start_ts = base_ms + (round + 1) * 100;
        let report =
            NotificationReport::parse(&active_line("tester", &id, start_ts).to_string()).unwrap();
        queue.report_notification(&report, start_ts, true).unwrap();
        let (mut client, mut child) = spawn_serve(dir.path());
        let barrier = Barrier::new(2);
        thread::scope(|scope| {
            let reporter = scope.spawn(|| {
                let line = active_line("tester", &id, start_ts + 1);
                barrier.wait();
                client.write_all(format!("{line}\n").as_bytes()).unwrap();
                let _ = client.shutdown(Shutdown::Write);
                assert!(child.wait().unwrap().success());
            });
            let dismisser = scope.spawn(|| {
                barrier.wait();
                assert!(
                    queue
                        .dismiss_notification(&key, start_ts, start_ts / 1000)
                        .unwrap()
                );
            });
            reporter.join().unwrap();
            dismisser.join().unwrap();
        });
        let stored = read_record(dir.path(), &key);
        assert!(matches!(
            stored.status,
            NotificationStatus::DismissedLocally { .. }
        ));
        assert_eq!(stored.last_sent_at, start_ts + 1);
    }
}
