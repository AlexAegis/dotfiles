use std::{
    io::{Read, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    process,
    time::Duration,
};

use approval_queue::{
    queue_folder::{MAX_SESSIONS_OF_USER, QueueFolder},
    service::{Sender, Service},
};
use serde_json::{Value, json};
use tempfile::TempDir;

const OWNER: &str = "alex";

fn queue() -> (TempDir, QueueFolder) {
    let runtime_folder = TempDir::new().unwrap();
    let queue = QueueFolder::in_runtime_folder(runtime_folder.path());
    queue.create().unwrap();
    (runtime_folder, queue)
}

fn session_report(session: &str, user: &str) -> Value {
    json!({
        "version": 1,
        "kind": "session",
        "host": "claude-code",
        "user": user,
        "session": session,
        "folder": "/home/agent/git/pont",
        "pid": process::id(),
        "state": "idle",
        "sent_at": 1000,
    })
}

fn send(queue: &QueueFolder, line: &Value, sender_is_own_user: bool) -> (bool, String) {
    let (mut client, mut server) = UnixStream::pair().unwrap();
    client.write_all(format!("{line}\n").as_bytes()).unwrap();
    client.shutdown(Shutdown::Write).unwrap();
    let current_uid = rustix::process::getuid().as_raw();
    let service = Service {
        queue,
        own_user: OWNER,
        own_uid: if sender_is_own_user {
            current_uid
        } else {
            current_uid.wrapping_add(1)
        },
        poll_interval: Duration::from_millis(5),
        longest_wait: Duration::from_millis(100),
        no_list_grace: Duration::from_millis(100),
    };
    let sender = Sender {
        uid: current_uid,
        pid: process::id(),
    };
    let result = service.serve(&mut server, sender);
    drop(server);
    let mut reply = String::new();
    client.read_to_string(&mut reply).unwrap();
    (result.is_ok(), reply)
}

#[test]
fn should_refuse_65th_unverified_session_even_when_user_names_rotate() {
    let (_runtime_folder, queue) = queue();
    for number in 0..MAX_SESSIONS_OF_USER {
        let (ok, reply) = send(
            &queue,
            &session_report(&format!("s{number}"), &format!("fake{number}")),
            false,
        );
        assert!(ok, "session {number} failed: {reply}");
        assert_eq!(reply, "");
    }
    let (ok, reply) = send(&queue, &session_report("s-over", "fake-over"), false);
    assert!(!ok);
    assert_eq!(reply, "{\"error\":\"User has 64 sessions with a state\"}\n");
    assert_eq!(queue.sessions().unwrap().len(), MAX_SESSIONS_OF_USER);

    let (owner_ok, owner_reply) = send(&queue, &session_report("owner-s0", OWNER), true);
    assert!(owner_ok, "owner session failed: {owner_reply}");
    assert_eq!(owner_reply, "");
    assert_eq!(queue.sessions().unwrap().len(), MAX_SESSIONS_OF_USER + 1);
}

#[test]
fn should_refuse_unverified_sender_claiming_root() {
    let (_runtime_folder, queue) = queue();
    let (ok, reply) = send(&queue, &session_report("root-s", "root"), false);
    assert!(!ok);
    assert_eq!(
        reply,
        "{\"error\":\"Line names a user other than its sender\"}\n"
    );

    let prompt = json!({
        "version": 1,
        "host": "claude-code",
        "user": "root",
        "session": "root-p",
        "folder": "/home/agent/git/pont",
        "mode": "auto",
        "tool": "Bash",
        "input": { "command": "true" },
        "reason": null,
        "list_only": false,
    });
    let (ok, reply) = send(&queue, &prompt, false);
    assert!(!ok);
    assert_eq!(
        reply,
        "{\"error\":\"Line names a user other than its sender\"}\n"
    );
    assert_eq!(queue.sessions().unwrap(), []);
}

#[test]
fn should_enforce_owner_session_cap_independently() {
    let (_runtime_folder, queue) = queue();
    for number in 0..MAX_SESSIONS_OF_USER {
        let (ok, reply) = send(
            &queue,
            &session_report(&format!("own-{number}"), OWNER),
            true,
        );
        assert!(ok, "owner session {number} failed: {reply}");
    }
    let (ok, reply) = send(&queue, &session_report("own-over", OWNER), true);
    assert!(!ok);
    assert_eq!(reply, "{\"error\":\"User has 64 sessions with a state\"}\n");

    let (other_ok, other_reply) = send(&queue, &session_report("agent-s0", "agent"), false);
    assert!(other_ok, "non-owner session failed: {other_reply}");
}
