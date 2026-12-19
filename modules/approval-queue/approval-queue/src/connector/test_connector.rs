use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    process, thread,
    time::Duration,
};

use serde_json::{Value, json};

use super::{ApprovalScope, Entry, ReviewPolicy};
use crate::{
    outcome::Outcome,
    queue_folder::QueueFolder,
    service::{Sender, Served, Service},
};

pub(super) fn policy(entry: &Entry) -> ReviewPolicy {
    ReviewPolicy {
        approval: if entry.mode == "delegated" && entry.input["operation"] == "pwd" {
            ApprovalScope::Once
        } else {
            ApprovalScope::Manual
        },
        ..ReviewPolicy::MANUAL
    }
}

#[test]
fn should_settle_or_cancel_a_registered_connector_independently_of_display_name() {
    for (name, complete) in [("Shell", true), ("Read", true), ("Shell", false)] {
        let runtime = tempfile::tempdir().unwrap();
        let queue = QueueFolder::in_runtime_folder(runtime.path());
        queue.create().unwrap();
        let (client, mut server) = UnixStream::pair().unwrap();
        client
            .set_read_timeout(Some(Duration::from_secs(5)))
            .unwrap();
        let mut reader = BufReader::new(client);
        thread::scope(|scope| {
            let service = scope.spawn(|| {
                Service {
                    queue: &queue,
                    own_user: "owner",
                    own_uid: 1,
                    poll_interval: Duration::from_millis(5),
                    longest_wait: Duration::from_secs(5),
                    no_list_grace: Duration::from_secs(3),
                }
                .serve(
                    &mut server,
                    Sender {
                        uid: 2,
                        pid: process::id(),
                    },
                )
                .unwrap()
            });
            let prompt = json!({
                "version":1, "host":"test-shell", "user":"sender", "session":"one",
                "folder":"/project", "mode":"delegated", "tool":name, "reason":null,
                "list_only":false, "input":{"operation":"pwd"}
            });
            writeln!(reader.get_mut(), "{prompt}\n{{\"judge\":\"started\"}}").unwrap();
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            assert_eq!(line.trim(), r#"{"judge":"accepted"}"#);
            line.clear();
            reader.read_line(&mut line).unwrap();
            let go: Value = serde_json::from_str(&line).unwrap();
            let token = go["safe_approval"].as_str().unwrap();
            let expected = if complete {
                let verdict = json!({
                    "judge":"verdict","verdict":"safe","reason":"","summary":"","safe_approval":token
                });
                writeln!(reader.get_mut(), "{verdict}").unwrap();
                line.clear();
                reader.read_line(&mut line).unwrap();
                assert_eq!(line.trim(), r#"{"judge":"approved"}"#);
                Outcome::ApprovedByJudge
            } else {
                drop(reader);
                Outcome::ClientLeft
            };
            let Served::Prompt(entry, outcome) = service.join().unwrap() else {
                panic!("expected permission");
            };
            assert!(!entry.user_is_verified);
            assert_eq!(outcome, expected);
            assert_eq!(queue.waiting().unwrap(), []);
        });
    }
}
