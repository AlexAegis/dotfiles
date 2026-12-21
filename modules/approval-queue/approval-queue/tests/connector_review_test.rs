mod judge_service_setup;

use std::{thread, time::Duration};

use approval_queue::{answer::Answer, judge_state::JudgeState, outcome::Outcome};
use command_center_api::{Command, Decision, Outcome as CommandOutcome};
use command_center_backend::CommandCenter;
use judge_service_setup::{ACCEPTED, Hook, LINE_WAIT, Queue, START, STARTED, request, verdict};
use serde_json::{Value, json};

fn shell(mode: &str) -> Value {
    let mut prompt = request("OpenCode: shell (sandbox)", mode, false);
    prompt["host"] = json!("opencode");
    prompt["input"] = json!({
        "action": "aegis_hook_ask",
        "arguments": {"command": "pwd"},
        "resources": ["pwd"],
        "execution": {"mode": "sandbox", "cwd": "/project"}
    });
    prompt
}

fn host_shell(mode: &str, command: &str) -> Value {
    let mut prompt = request("OpenCode: shell (host)", mode, false);
    prompt["host"] = json!("opencode");
    prompt["input"] = json!({
        "action": "aegis_hook_ask",
        "arguments": {"command": command},
        "resources": [command],
        "execution": {"mode": "host", "cwd": "/project"}
    });
    prompt
}

fn bash(mode: &str) -> Value {
    let mut prompt = request("Bash", mode, false);
    prompt["input"] = json!({"command":"pwd"});
    prompt
}

fn begin(hook: &mut Hook) -> Value {
    hook.send(STARTED);
    assert_eq!(hook.line(), ACCEPTED);
    let go: Value = serde_json::from_str(&hook.line()).unwrap();
    assert_eq!(go["judge"], "go");
    go
}

#[test]
fn should_approve_the_same_delegated_call_once_with_either_rejection_scope() {
    for (prompt, batch) in [
        (bash("auto"), false),
        (shell("safe-once"), true),
        (host_shell("safe-once", "git push origin feat"), true),
        (
            host_shell("safe-once", "git -C /project/wt push origin feat"),
            true,
        ),
        (
            host_shell("safe-once", "aegis_worktree remove /project/wt"),
            true,
        ),
    ] {
        let queue = Queue::new();
        thread::scope(|scope| {
            let mut hook = queue.serve(scope, &prompt, LINE_WAIT);
            let go = begin(&mut hook);
            assert_eq!(
                go.get("manual_decline"),
                batch.then_some(&Value::Bool(true))
            );
            let token = go["safe_approval"].as_str().expect("one-call grant");
            let id = queue.waiting()[0].id.clone();
            hook.send(
                &json!({
                    "judge":"verdict", "verdict":"safe", "reason":"Read only",
                    "summary":"Print folder", "safe_approval":token
                })
                .to_string(),
            );
            assert_eq!(hook.line(), r#"{"judge":"approved"}"#);
            assert_eq!(hook.outcome(), Outcome::ApprovedByJudge);
            assert!(matches!(
                queue.folder.judgment_of(&id).unwrap().state,
                JudgeState::ApprovedByJudge(_)
            ));
        });
    }
}

#[test]
fn should_require_the_complete_opencode_shell_envelope() {
    for (mut prompt, pointer, value) in [
        (shell("safe-once"), "/mode", json!("review")),
        (shell("safe-once"), "/tool", json!("OpenCode: read")),
        (shell("safe-once"), "/input/action", json!("read")),
        (shell("safe-once"), "/input/arguments/command", json!(" ")),
        (
            shell("safe-once"),
            "/input/resources",
            json!(["pwd", "pwd"]),
        ),
        (shell("safe-once"), "/input/resources", json!(["pwd "])),
        (shell("safe-once"), "/input/execution/mode", json!("host")),
        (
            shell("safe-once"),
            "/input/execution/cwd",
            json!("relative"),
        ),
        (shell("safe-once"), "/input/execution/cwd", json!("/a\0b")),
        (
            host_shell("safe-once", "git push origin feat"),
            "/input/action",
            json!("aegis_unsandboxed_shell"),
        ),
        (
            host_shell("safe-once", "git push origin feat"),
            "/input/execution/mode",
            json!("sandbox"),
        ),
        (
            host_shell("safe-once", "git push origin feat"),
            "/mode",
            json!("review"),
        ),
    ] {
        let queue = Queue::new();
        *prompt.pointer_mut(pointer).unwrap() = value;
        thread::scope(|scope| {
            let mut hook = queue.serve(scope, &prompt, LINE_WAIT);
            assert_eq!(
                begin(&mut hook),
                json!({"judge":"go","manual_decline":true}),
                "{pointer}"
            );
            hook.close();
        });
    }
    for command in [
        "pwd",
        "aegis_worktree list",
        "aegis_worktree remove ~-",
        "aegis_worktree remove foo+=~/wt",
        "git checkout feat",
        "git -C /tmp\\ push reset --hard",
        "git -C {/tmp,-c,core.fsmonitor=evil,status} push",
        "git push origin feat #comment",
        "git push --receive-pack=evil /local HEAD",
        "git push --exec=evil /local HEAD",
        "git push origin feat && id",
    ] {
        let queue = Queue::new();
        let prompt = host_shell("safe-once", command);
        thread::scope(|scope| {
            let mut hook = queue.serve(scope, &prompt, LINE_WAIT);
            assert_eq!(
                begin(&mut hook),
                json!({"judge":"go","manual_decline":true}),
                "{command}"
            );
            hook.close();
        });
    }
}

#[test]
fn should_delay_approval_independently_of_delegation_and_decline_scope() {
    for prompt in [
        bash("default"),
        bash("auto"),
        shell("review"),
        shell("safe-once"),
    ] {
        let queue = Queue::new();
        thread::scope(|scope| {
            let mut hook = queue.serve(scope, &prompt, LINE_WAIT);
            begin(&mut hook);
            let reviewing = queue.waiting()[0].entry.actions();
            assert!(!reviewing.can_approve(START));
            assert!(!reviewing.decline);
            hook.send(&verdict("dangerous"));
            queue.wait_until(|q| {
                matches!(
                    q.waiting()[0].entry.judge.as_ref().unwrap().state,
                    JudgeState::Judged(_)
                )
            });
            let listed = &queue.waiting()[0];
            let actions = listed.entry.actions();
            assert!(!actions.can_approve(START + 9_999));
            assert!(actions.decline);
            assert_eq!(actions.deadline.is_some(), prompt["host"] == "claude-code");
            assert!(actions.can_approve(START + 10_000));
            hook.close();
        });
    }
}

#[test]
fn should_never_time_out_a_batch_rejection_or_unknown_sender() {
    for mode in ["auto", "safe-once"] {
        let mut unknown = bash(mode);
        unknown["host"] = json!("test-shell");
        unknown["input"]["operation"] = json!("pwd");
        for prompt in [unknown, shell(mode)] {
            for word in ["dangerous", "suspicious", "capped", "safe"] {
                let queue = Queue::new();
                thread::scope(|scope| {
                    let mut hook = queue.serve(scope, &prompt, LINE_WAIT);
                    let go = begin(&mut hook);
                    if prompt["host"] == "test-shell" {
                        assert!(go.get("safe_approval").is_none());
                    }
                    hook.send(&verdict(word));
                    queue.wait_until(|q| {
                        q.waiting()[0]
                            .entry
                            .judge
                            .as_ref()
                            .unwrap()
                            .state
                            .is_final()
                    });
                    if word != "dangerous" {
                        assert_eq!(hook.line(), judge_service_setup::TITLE_CALL_WANTED);
                    }
                    let listed = &queue.waiting()[0];
                    assert!(listed.entry.actions().deadline.is_none());
                    queue.advance_to(70_000);
                    hook.no_line_for(Duration::from_millis(25));
                    queue.folder.answer(&listed.id, &Answer::ALLOW).unwrap();
                    assert_eq!(hook.outcome(), Outcome::Answered(Answer::ALLOW));
                });
            }
        }
    }
}

#[test]
fn should_expose_equal_actions_notices_and_decisions_through_a_headless_window() {
    let wait = Duration::from_secs(3);
    for (prompt, has_deadline) in [(bash("auto"), true), (shell("safe-once"), false)] {
        let queue = Queue::new();
        let window = CommandCenter::new(queue.folder.clone())
            .open_window()
            .unwrap();
        let _ = window.receive(wait);
        thread::scope(|scope| {
            let mut hook = queue.serve(scope, &prompt, LINE_WAIT);
            let go = begin(&mut hook);
            let token = go["safe_approval"].as_str().unwrap();
            hook.send(
                &json!({
                    "judge": "verdict", "verdict": "safe", "reason": "Read only",
                    "summary": "Print folder", "safe_approval": token
                })
                .to_string(),
            );
            assert_eq!(hook.line(), r#"{"judge":"approved"}"#);
            assert_eq!(hook.outcome(), Outcome::ApprovedByJudge);
        });
        let mut saw_notice = false;
        for _ in 0..8 {
            if let Some(update) = window.receive(wait)
                && !update.notices.is_empty()
            {
                saw_notice = true;
                break;
            }
        }
        assert!(saw_notice);
        thread::scope(|scope| {
            let mut list_only_prompt = prompt.clone();
            list_only_prompt["list_only"] = json!(true);
            let mut hook = queue.serve(scope, &list_only_prompt, LINE_WAIT);
            let _ = begin(&mut hook);
            let mut seen_review = None;
            for _ in 0..10 {
                if let Some(update) = window.receive(wait)
                    && let Some(snapshot) = update.snapshot
                    && let Some(item) = snapshot.prompts.first()
                    && matches!(
                        item.details.judge.as_ref().map(|j| &j.state),
                        Some(command_center_api::review::JudgeState::InReview {
                            judging: true,
                            ..
                        })
                    )
                {
                    seen_review = Some(item.clone());
                    break;
                }
            }
            let item = seen_review.expect("prompt in review");
            assert!(!item.details.actions.can_approve(START));
            assert!(item.details.actions.decline);
            hook.send(&verdict("dangerous"));
            let mut judged = None;
            for _ in 0..10 {
                if let Some(update) = window.receive(wait)
                    && let Some(snapshot) = update.snapshot
                    && let Some(item) = snapshot.prompts.first()
                    && matches!(
                        item.details.judge.as_ref().map(|j| &j.state),
                        Some(command_center_api::review::JudgeState::Judged(_))
                    )
                {
                    judged = Some(item.clone());
                    break;
                }
            }
            let judged = judged.expect("judged prompt");
            assert!(!judged.details.actions.can_approve(START + 9_999));
            assert!(judged.details.actions.can_approve(START + 10_000));
            assert_eq!(judged.details.actions.deadline.is_some(), has_deadline);
            let seq = window
                .submit(Command::Decide {
                    target: judged.target,
                    decision: Decision::Decline,
                    message: None,
                })
                .unwrap();
            let mut outcome = None;
            for _ in 0..10 {
                if let Some(update) = window.receive(wait)
                    && let Some(result) = update.results.into_iter().find(|r| r.sequence == seq)
                {
                    outcome = Some(result.outcome);
                    break;
                }
            }
            assert_eq!(outcome, Some(CommandOutcome::Recorded));
            assert_eq!(
                hook.outcome(),
                Outcome::Answered(Answer::Deny { message: None })
            );
        });
        assert_eq!(window.close(wait), []);
    }
}

#[test]
fn should_keep_distinct_non_owner_names_unverified_through_the_service() {
    use approval_queue::service::{Sender, Service};
    use std::{io::Write, os::unix::net::UnixStream};

    let queue = Queue::new();
    let service = Service {
        queue: &queue.folder,
        own_user: "owner",
        own_uid: 1000,
        poll_interval: Duration::from_millis(5),
        longest_wait: Duration::from_secs(5),
        no_list_grace: Duration::from_secs(5),
    };
    for claimed in ["alice", "bob"] {
        let mut req = shell("review");
        req["user"] = json!(claimed);
        let (mut client, mut server) = UnixStream::pair().unwrap();
        client.write_all(format!("{req}\n").as_bytes()).unwrap();
        let entry = thread::scope(|scope| {
            let task = scope.spawn(|| {
                service
                    .serve(
                        &mut server,
                        Sender {
                            uid: 2000,
                            pid: std::process::id(),
                        },
                    )
                    .unwrap()
            });
            let listed = queue.wait_for_entries(1);
            let entry = listed[0].entry.clone();
            queue.folder.answer(&listed[0].id, &Answer::ALLOW).unwrap();
            let _ = task.join().unwrap();
            entry
        });
        assert_eq!(entry.user, claimed);
        assert!(!entry.user_is_verified);
    }
}
