use std::{
    sync::{Arc, Barrier},
    thread,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use command_center_api::{Command, Decision, FieldValue, Outcome};
use serde_json::json;

use super::{
    Answer, CommandCenter, GivenVerdict, JudgeState, Judgment, Verdict, WAIT, entry, queue,
};

#[test]
fn should_expose_the_same_command_and_preserve_connector_details() {
    let (_runtime, queue) = queue();
    let command = "pwd\npwd";
    let expected = [
        ("claude-code", true, "verified-claude"),
        ("claude-code", false, "unverified-claude"),
        ("opencode", true, "verified-opencode"),
        ("opencode", false, "unverified-opencode"),
    ];
    let mut guards = Vec::new();
    for (host, verified, user) in expected {
        let mut item = entry(if host == "claude-code" {
            "Bash"
        } else {
            "OpenCode: shell (sandbox)"
        });
        item.host = host.into();
        item.user = user.into();
        item.user_is_verified = verified;
        if host == "claude-code" {
            item.input.insert("command".into(), json!(command));
        } else {
            item.mode = "review".into();
            item.input
                .insert("arguments".into(), json!({"command":command,"timeout":800}));
        }
        guards.push(queue.add(&item).unwrap());
    }
    let window = CommandCenter::new(queue).open_window().unwrap();
    let prompts = window.receive(WAIT).unwrap().snapshot.unwrap().prompts;
    let mut actual: Vec<_> = prompts
        .iter()
        .map(|prompt| {
            (
                prompt.details.host.as_str(),
                prompt.details.user_is_verified,
                prompt.details.user.as_str(),
            )
        })
        .collect();
    let mut expected_sorted = expected.to_vec();
    actual.sort_unstable();
    expected_sorted.sort_unstable();
    assert_eq!(actual, expected_sorted);
    for prompt in &prompts {
        assert_eq!(prompt.details.summary, command);
        assert!(
            prompt.details.fields.iter().any(|field| {
                matches!(&field.value, FieldValue::Command(text) if text == command)
            })
        );
        let has_timeout = prompt.details.fields.iter().any(|field| {
            matches!(&field.value, FieldValue::Structured(text) if text.contains("\"timeout\":800"))
        });
        assert_eq!(has_timeout, prompt.details.host == "opencode");
    }
}

#[test]
fn should_open_concurrent_windows_in_one_process_with_distinct_leases() {
    let (runtime, queue) = queue();
    let center = Arc::new(CommandCenter::new(queue));
    let barrier = Arc::new(Barrier::new(8));
    let windows: Vec<_> = (0..8)
        .map(|_| {
            let center = Arc::clone(&center);
            let barrier = Arc::clone(&barrier);
            thread::spawn(move || {
                barrier.wait();
                center.open_window().unwrap()
            })
        })
        .collect::<Vec<_>>()
        .into_iter()
        .map(|handle| handle.join().unwrap())
        .collect();
    let leases = std::fs::read_dir(runtime.path().join("approval-queue/lists"))
        .unwrap()
        .count();
    assert_eq!(leases, 8);
    for window in windows {
        assert_eq!(window.close(WAIT), []);
    }
}

#[test]
fn should_submit_commands_from_another_thread_while_receiving_updates() {
    let (_runtime, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    let window = CommandCenter::new(queue.clone()).open_window().unwrap();
    let target = window
        .receive(WAIT)
        .unwrap()
        .snapshot
        .unwrap()
        .prompts
        .remove(0)
        .target;
    let sender = window.commands();
    let submitted = thread::spawn(move || {
        sender
            .submit(Command::Decide {
                target,
                decision: Decision::ApproveOnce,
                message: None,
            })
            .unwrap()
    });
    let sequence = submitted.join().unwrap();
    let outcome = loop {
        let update = window.receive(WAIT).unwrap();
        if let Some(result) = update.results.into_iter().find(|r| r.sequence == sequence) {
            break result.outcome;
        }
    };
    assert_eq!(outcome, Outcome::Recorded);
    assert_eq!(queue.answer_for(waiting.id()).unwrap(), Some(Answer::ALLOW));
    assert_eq!(window.close(WAIT), []);
}

#[test]
fn should_record_a_decline_started_at_9_6s_and_submitted_at_10_3s_across_approve_activation() {
    let (_runtime, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    let now = u64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis(),
    )
    .unwrap();
    let judged_at = now.saturating_sub(9_600);
    queue
        .set_judgment(
            waiting.id(),
            &Judgment {
                state: JudgeState::Judged(GivenVerdict {
                    verdict: Verdict::Dangerous,
                    reason: "Destructive".into(),
                    summary: "Remove".into(),
                }),
                at: judged_at,
            },
        )
        .unwrap();
    let window = CommandCenter::new(queue.clone()).open_window().unwrap();
    let prompt = window
        .receive(WAIT)
        .unwrap()
        .snapshot
        .unwrap()
        .prompts
        .remove(0);
    assert!(!prompt.details.actions.can_approve(judged_at + 9_600));
    assert!(prompt.details.actions.decline);
    thread::sleep(Duration::from_millis(700));
    assert!(prompt.details.actions.can_approve(judged_at + 10_300));
    let seq = window
        .submit(Command::Decide {
            target: prompt.target,
            decision: Decision::Decline,
            message: None,
        })
        .unwrap();
    let outcome = loop {
        let update = window.receive(WAIT).unwrap();
        if let Some(result) = update.results.into_iter().find(|r| r.sequence == seq) {
            break result.outcome;
        }
    };
    assert_eq!(outcome, Outcome::Recorded);
    assert_eq!(
        queue.answer_for(waiting.id()).unwrap(),
        Some(Answer::Deny { message: None })
    );
    assert_eq!(window.close(WAIT), []);
}
