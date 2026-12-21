mod judge_service_setup;

use std::{fs, thread, time::Duration};

use approval_queue::{
    answer::Answer, judge_deadlines::judge_decline, judge_state::JudgeState, outcome::Outcome,
};
use command_center_backend::CommandCenter;
use judge_service_setup::{
    ACCEPTED, AUTO_ANSWER, GO, Hook, JUDGE_DECLINE, Queue, STARTED, TITLE_CALL_WANTED, request,
    verdict,
};
use serde_json::{Value, json};

const SILENCE: Duration = Duration::from_millis(120);
const SHORT_GRACE: Duration = Duration::from_millis(60);
const REOPEN_GRACE: Duration = Duration::from_millis(800);
const VERDICT_AFTER: u64 = 1_000;
const NO_LIST: &str = r#"{"error":"No list is open"}"#;
const WINDOW_WAIT: Duration = Duration::from_secs(3);

fn run_command(mode: &str, command: &str, list_only: bool, execution: Value) -> Value {
    let mut prompt = request("run_command", mode, list_only);
    prompt["host"] = json!("antigravity");
    prompt["folder"] = json!("/project");
    let mut input = json!({ "CommandLine": command });
    input["execution"] = execution;
    prompt["input"] = input;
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
fn should_hold_no_list_grace_during_closed_list_safe_once_antigravity_review() {
    let queue = Queue::new();
    let prompt = run_command("safe-once", "pwd", true, json!({"mode": "sandbox"}));
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &prompt, SHORT_GRACE);
        let go = begin(&mut hook);
        let token = go["safe_approval"].as_str().expect("one-call grant");
        thread::sleep(SHORT_GRACE + Duration::from_millis(80));
        hook.no_line_for(SILENCE);
        hook.send(
            &json!({
                "judge": "verdict", "verdict": "safe", "reason": "Read only",
                "summary": "Safe command", "safe_approval": token
            })
            .to_string(),
        );
        assert_eq!(hook.line(), r#"{"judge":"approved"}"#);
        assert_eq!(hook.outcome(), Outcome::ApprovedByJudge);
    });

    let queue = Queue::new();
    let held = [
        queue.folder.take_judge_slot().unwrap(),
        queue.folder.take_judge_slot().unwrap(),
    ];
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &prompt, SHORT_GRACE);
        hook.send(STARTED);
        assert_eq!(hook.line(), ACCEPTED);
        thread::sleep(SHORT_GRACE + Duration::from_millis(80));
        hook.no_line_for(SILENCE);
        drop(held);
        let go: Value = serde_json::from_str(&hook.line()).unwrap();
        let token = go["safe_approval"].as_str().expect("one-call grant");
        hook.send(
            &json!({
                "judge": "verdict", "verdict": "safe", "reason": "Read only",
                "summary": "Safe command", "safe_approval": token
            })
            .to_string(),
        );
        assert_eq!(hook.line(), r#"{"judge":"approved"}"#);
        assert_eq!(hook.outcome(), Outcome::ApprovedByJudge);
    });

    for word in ["suspicious", "capped"] {
        let queue = Queue::new();
        thread::scope(|scope| {
            let mut hook = queue.serve(scope, &prompt, SHORT_GRACE);
            begin(&mut hook);
            thread::sleep(SHORT_GRACE + Duration::from_millis(80));
            hook.send(&verdict(word));
            assert_eq!(hook.line(), TITLE_CALL_WANTED);
            assert_eq!(hook.line(), NO_LIST);
            assert_eq!(hook.outcome(), Outcome::NoList);
        });
    }

    let queue = Queue::new();
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &prompt, SHORT_GRACE);
        begin(&mut hook);
        thread::sleep(SHORT_GRACE + Duration::from_millis(80));
        queue.advance_to(VERDICT_AFTER);
        hook.send(&verdict("dangerous"));
        thread::sleep(SHORT_GRACE + Duration::from_millis(80));
        hook.no_line_for(SILENCE);
        queue.advance_to(VERDICT_AFTER + 12_500);
        assert_eq!(hook.line(), AUTO_ANSWER);
        assert_eq!(hook.line(), JUDGE_DECLINE);
        assert_eq!(
            hook.outcome(),
            Outcome::DeclinedByJudge(judge_decline("Not its worktree"))
        );
    });
}

#[test]
fn should_return_no_list_without_taking_slot_for_closed_manual_antigravity() {
    let mut write_safe = run_command("safe-once", "pwd", true, json!({"mode": "sandbox"}));
    write_safe["tool"] = json!("write_file");
    let cases = [
        run_command("review", "cargo test", true, json!({"mode": "host"})),
        write_safe,
        run_command(
            "safe-once",
            "cargo test",
            true,
            json!({"mode": "host", "bound_host": true}),
        ),
    ];
    for prompt in cases {
        let queue = Queue::new();
        thread::scope(|scope| {
            let mut hook = queue.serve(scope, &prompt, SHORT_GRACE);
            hook.send(STARTED);
            assert_eq!(hook.line(), ACCEPTED);
            let s1 = queue.folder.take_judge_slot();
            let s2 = queue.folder.take_judge_slot();
            assert!(s1.is_some() && s2.is_some());
            drop((s1, s2));
            assert_eq!(hook.line(), NO_LIST);
            assert_eq!(hook.outcome(), Outcome::NoList);
        });
    }
}

#[test]
fn should_acquire_slot_when_list_opens_during_manual_antigravity_grace() {
    let queue = Queue::new();
    let prompt = run_command("review", "cargo test", true, json!({"mode": "host"}));
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &prompt, REOPEN_GRACE);
        hook.send(STARTED);
        assert_eq!(hook.line(), ACCEPTED);
        hook.no_line_for(SILENCE);
        let s1 = queue.folder.take_judge_slot();
        let s2 = queue.folder.take_judge_slot();
        assert!(s1.is_some() && s2.is_some());
        drop((s1, s2));
        let window = CommandCenter::new(queue.folder.clone())
            .open_window()
            .unwrap();
        let _ = window.receive(WINDOW_WAIT);
        assert_eq!(hook.line(), GO);
        let id = queue.waiting()[0].id.clone();
        queue.folder.answer(&id, &Answer::ALLOW).unwrap();
        assert_eq!(hook.line(), r#"{"behavior":"allow"}"#);
        assert_eq!(hook.outcome(), Outcome::Answered(Answer::ALLOW));
        assert_eq!(window.close(WINDOW_WAIT), []);
    });
}

#[test]
fn should_return_no_list_and_free_slot_when_list_closes_during_manual_review() {
    let queue = Queue::new();
    let window = CommandCenter::new(queue.folder.clone())
        .open_window()
        .unwrap();
    let _ = window.receive(WINDOW_WAIT);
    let prompt = run_command("review", "cargo test", true, json!({"mode": "host"}));
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &prompt, SHORT_GRACE);
        hook.send(STARTED);
        assert_eq!(hook.line(), ACCEPTED);
        assert_eq!(hook.line(), GO);
        assert_eq!(window.close(WINDOW_WAIT), []);
        assert_eq!(hook.line(), NO_LIST);
        assert_eq!(hook.outcome(), Outcome::NoList);
        let s1 = queue.folder.take_judge_slot();
        let s2 = queue.folder.take_judge_slot();
        assert!(s1.is_some() && s2.is_some());
    });
}

#[test]
fn should_hold_no_list_grace_for_active_dangerous_deadline_on_manual_antigravity() {
    let queue = Queue::new();
    let window = CommandCenter::new(queue.folder.clone())
        .open_window()
        .unwrap();
    let _ = window.receive(WINDOW_WAIT);
    let prompt = run_command("review", "rm -rf /tmp/x", true, json!({"mode": "host"}));
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &prompt, SHORT_GRACE);
        hook.send(STARTED);
        assert_eq!(hook.line(), ACCEPTED);
        assert_eq!(hook.line(), GO);
        queue.advance_to(VERDICT_AFTER);
        hook.send(&verdict("dangerous"));
        queue.wait_until(|q| {
            matches!(
                q.waiting()[0].entry.judge.as_ref().map(|j| &j.state),
                Some(JudgeState::Judged(_))
            )
        });
        assert_eq!(window.close(WINDOW_WAIT), []);
        thread::sleep(SHORT_GRACE + Duration::from_millis(60));
        hook.no_line_for(SILENCE);
        queue.advance_to(VERDICT_AFTER + 12_500);
        assert_eq!(hook.line(), AUTO_ANSWER);
        assert_eq!(hook.line(), JUDGE_DECLINE);
        assert_eq!(
            hook.outcome(),
            Outcome::DeclinedByJudge(judge_decline("Not its worktree"))
        );
    });
}

#[test]
fn should_continue_manual_antigravity_review_when_list_reopens_within_grace() {
    let queue = Queue::new();
    let first = CommandCenter::new(queue.folder.clone())
        .open_window()
        .unwrap();
    let _ = first.receive(WINDOW_WAIT);
    let prompt = run_command("review", "cargo test", true, json!({"mode": "host"}));
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &prompt, REOPEN_GRACE);
        hook.send(STARTED);
        assert_eq!(hook.line(), ACCEPTED);
        assert_eq!(hook.line(), GO);
        assert_eq!(first.close(WINDOW_WAIT), []);
        thread::sleep(Duration::from_millis(60));
        let second = CommandCenter::new(queue.folder.clone())
            .open_window()
            .unwrap();
        let _ = second.receive(WINDOW_WAIT);
        thread::sleep(REOPEN_GRACE + Duration::from_millis(60));
        hook.no_line_for(SILENCE);
        let id = queue.waiting()[0].id.clone();
        queue.folder.answer(&id, &Answer::ALLOW).unwrap();
        assert_eq!(hook.line(), r#"{"behavior":"allow"}"#);
        assert_eq!(hook.outcome(), Outcome::Answered(Answer::ALLOW));
        assert_eq!(second.close(WINDOW_WAIT), []);
    });
}

#[test]
fn should_deliver_ready_owner_answer_even_if_lists_folder_is_broken() {
    let queue = Queue::new();
    let lists = queue.runtime_folder.path().join("approval-queue/lists");
    let marker = lists.join("stale-marker");
    fs::write(&marker, b"").unwrap();
    let prompt = request("Bash", "default", true);
    thread::scope(|scope| {
        let mut hook = queue.serve_with_limits(
            scope,
            &prompt,
            REOPEN_GRACE,
            |_| {},
            Duration::from_secs(2),
            Duration::from_secs(10),
        );
        queue.wait_until(|_| !marker.exists());
        let id = queue.wait_for_entries(1)[0].id.clone();
        queue.folder.answer(&id, &Answer::ALLOW).unwrap();
        fs::remove_dir_all(&lists).unwrap();
        fs::write(&lists, b"not-a-dir").unwrap();
        hook.send(STARTED);
        assert_eq!(hook.line(), ACCEPTED);
        assert_eq!(hook.line(), r#"{"behavior":"allow"}"#);
        assert_eq!(hook.outcome(), Outcome::Answered(Answer::ALLOW));
    });
}
