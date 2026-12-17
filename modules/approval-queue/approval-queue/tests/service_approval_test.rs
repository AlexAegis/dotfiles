mod judge_service_setup;

use std::{
    fs, process, thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use approval_queue::{alerts::Alerts, answer::Answer, judge_state::JudgeState, outcome::Outcome};
use judge_service_setup::{
    ACCEPTED, GO, Hook, LINE_WAIT, Queue, STARTED, TITLE_CALL_WANTED, request, verdict,
};
use serde_json::{Value, json};

const APPROVED: &str = r#"{"judge":"approved"}"#;

fn prompt(list_only: bool) -> Value {
    let mut prompt = request("Bash", "auto", list_only);
    prompt["input"] = json!({"command":"pwd"});
    prompt
}

fn start(hook: &mut Hook) -> String {
    hook.send(STARTED);
    assert_eq!(hook.line(), ACCEPTED);
    let go: Value = serde_json::from_str(&hook.line()).unwrap();
    assert_eq!(go["judge"], "go");
    let token = go["safe_approval"].as_str().expect("approval token");
    assert_eq!(token.len(), 32);
    assert!(
        token
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
    );
    token.to_owned()
}

fn safe(token: &str) -> String {
    json!({"judge":"verdict","verdict":"safe","reason":"Read only","summary":"Print folder","safe_approval":token}).to_string()
}

#[test]
fn should_approve_once_without_a_list_and_retain_only_the_judgment() {
    for list_only in [false, true] {
        let queue = Queue::new();
        thread::scope(|scope| {
            let mut hook = queue.serve(scope, &prompt(list_only), LINE_WAIT);
            let token = start(&mut hook);
            let id = queue.waiting()[0].id.clone();
            let line = safe(&token);
            hook.send(&format!("{line}\n{line}"));
            assert_eq!(hook.line(), APPROVED);
            assert_eq!(hook.line(), "");
            assert_eq!(hook.outcome().to_string(), "approved by the judge");
            assert_eq!(queue.waiting(), []);
            let judgment = serde_json::to_value(queue.folder.judgment_of(&id).unwrap()).unwrap();
            assert_eq!(judgment["state"], "approved_by_judge");
            assert_eq!(judgment["verdict"], "safe");
            assert!(!judgment.to_string().contains(&token));
        });
    }
}

#[test]
fn should_reject_a_token_from_another_connection_and_a_second_verdict() {
    let queue = Queue::new();
    thread::scope(|scope| {
        let mut first = queue.serve(scope, &prompt(false), LINE_WAIT);
        let mut second = queue.serve(scope, &prompt(false), LINE_WAIT);
        let token = start(&mut first);
        let other = start(&mut second);
        assert_ne!(token, other);
        first.send(&safe(&other));
        assert_eq!(first.line(), TITLE_CALL_WANTED);
        first.send(&safe(&token));
        first.close();
        assert_eq!(first.outcome(), Outcome::ClientLeft);
        second.send(&verdict("capped"));
        assert_eq!(second.line(), TITLE_CALL_WANTED);
        second.close();
    });
}

#[test]
fn should_not_accept_a_safe_verdict_buffered_with_started_or_waiting_for_a_slot() {
    for busy in [true, false] {
        let queue = Queue::new();
        let _slots = busy.then(|| {
            [
                queue.folder.take_judge_slot().unwrap(),
                queue.folder.take_judge_slot().unwrap(),
            ]
        });
        thread::scope(|scope| {
            let mut hook = queue.serve(scope, &prompt(false), LINE_WAIT);
            hook.send(&format!("{STARTED}\n{}", safe(&"0".repeat(32))));
            assert_eq!(hook.line(), ACCEPTED);
            if !busy {
                let go: Value = serde_json::from_str(&hook.line()).unwrap();
                assert_eq!(go["judge"], "go");
            }
            assert_eq!(hook.line(), TITLE_CALL_WANTED);
            assert_eq!(
                queue.waiting()[0].entry.judge.as_ref().unwrap().state,
                JudgeState::NotJudged
            );
            hook.close();
        });
    }
}

#[test]
fn should_require_an_auto_mode_bash_command_from_claude_code() {
    let mut blank = prompt(false);
    blank["input"]["command"] = json!("  ");
    let mut other_host = prompt(false);
    other_host["host"] = json!("codex");
    for input in [
        blank,
        other_host,
        request("Read", "auto", false),
        request("Bash", "bypassPermissions", false),
    ] {
        let queue = Queue::new();
        thread::scope(|scope| {
            let mut hook = queue.serve(scope, &input, LINE_WAIT);
            hook.send(STARTED);
            assert_eq!(hook.line(), ACCEPTED);
            assert_eq!(hook.line(), GO);
            hook.send(&safe(&"0".repeat(32)));
            assert_eq!(hook.line(), TITLE_CALL_WANTED);
            hook.close();
        });
    }
}

#[test]
fn should_ignore_a_safe_verdict_at_the_review_limit() {
    let queue = Queue::new();
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &prompt(false), LINE_WAIT);
        let token = start(&mut hook);
        queue.advance_to(125_000);
        hook.send(&safe(&token));
        assert_eq!(hook.line(), TITLE_CALL_WANTED);
        hook.close();
        assert_eq!(hook.outcome(), Outcome::ClientLeft);
    });
}

#[test]
fn should_expire_a_request_that_reaches_its_limit_during_the_verdict_read() {
    let queue = Queue::new();
    thread::scope(|scope| {
        let limit = Duration::from_millis(300);
        let mut hook =
            queue.serve_with_limits(scope, &prompt(false), LINE_WAIT, |_| {}, LINE_WAIT, limit);
        let token = start(&mut hook);
        let id = queue.waiting()[0].id.clone();
        hook.no_line_for(limit);
        hook.send(&safe(&token));
        assert_eq!(hook.line(), "");
        assert_eq!(hook.outcome(), Outcome::Expired);
        assert_eq!(queue.folder.judgment_of(&id), None);
    });
}

#[test]
fn should_keep_an_approval_when_the_judgment_cannot_be_saved() {
    let queue = Queue::new();
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &prompt(false), LINE_WAIT);
        let token = start(&mut hook);
        let id = queue.waiting()[0].id.clone();
        let judgments = queue.runtime_folder.path().join("approval-queue/judgments");
        fs::create_dir(judgments.join(format!(".{id}.{}.tmp", process::id()))).unwrap();
        hook.send(&safe(&token));
        assert_eq!(hook.line(), APPROVED);
        assert_eq!(hook.outcome().to_string(), "approved by the judge");
        assert!(!judgments.join(id).exists());
    });
}

#[test]
fn should_keep_the_approval_when_the_hook_cannot_receive_the_reply() {
    let queue = Queue::new();
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &prompt(false), LINE_WAIT);
        let token = start(&mut hook);
        let id = queue.waiting()[0].id.clone();
        hook.stop_reading();
        hook.send(&safe(&token));
        assert_eq!(hook.outcome(), Outcome::ApprovedByJudge);
        assert_eq!(queue.waiting(), []);
        assert!(matches!(
            queue.folder.judgment_of(&id).unwrap().state,
            JudgeState::ApprovedByJudge(_)
        ));
    });
}

#[test]
fn should_refresh_the_tray_even_when_cleanup_fails() {
    let queue = Queue::new();
    let mut alerts = Alerts::new(
        queue.folder.clone(),
        queue.runtime_folder.path().join("settings"),
    );
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &prompt(true), LINE_WAIT);
        start(&mut hook);
        let judgments = queue.runtime_folder.path().join("approval-queue/judgments");
        fs::rename(&judgments, judgments.with_extension("saved")).unwrap();
        let refreshed = alerts.refresh(Instant::now(), SystemTime::now(), true);
        hook.close();
        assert_eq!(refreshed.unwrap().view.permissions, 1);
    });
}

#[test]
fn should_ask_for_a_manual_answer_when_linking_fails() {
    let queue = Queue::new();
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &prompt(false), LINE_WAIT);
        let token = start(&mut hook);
        let id = queue.waiting()[0].id.clone();
        let answers = queue.runtime_folder.path().join("approval-queue/answers");
        let saved = answers.with_extension("saved");
        fs::rename(&answers, &saved).unwrap();
        hook.send(&safe(&token));
        assert_eq!(hook.line(), TITLE_CALL_WANTED);
        fs::rename(&saved, &answers).unwrap();
        let deny = Answer::Deny { message: None };
        queue.folder.answer(&id, &deny).unwrap();
        assert_eq!(hook.line(), r#"{"behavior":"deny"}"#);
        assert_eq!(hook.outcome(), Outcome::Answered(deny));
    });
}

#[test]
fn should_prune_old_approvals_but_keep_the_active_review_without_a_list() {
    for tray in [false, true] {
        let queue = Queue::new();
        thread::scope(|scope| {
            let mut active = queue.serve(scope, &prompt(false), LINE_WAIT);
            start(&mut active);
            let active_id = queue.waiting()[0].id.clone();
            let folder = queue.runtime_folder.path().join("approval-queue/judgments");
            let mut approved = Vec::new();
            for _ in 0..2 {
                let mut hook = queue.serve(scope, &prompt(false), LINE_WAIT);
                let token = start(&mut hook);
                let id = queue
                    .waiting()
                    .into_iter()
                    .find(|e| e.id != active_id)
                    .unwrap()
                    .id;
                approved.push(folder.join(id));
                hook.send(&safe(&token));
                assert_eq!(hook.outcome(), Outcome::ApprovedByJudge);
            }
            let pending = folder.join(active_id);
            for path in approved.iter().chain([&pending]) {
                fs::File::open(path)
                    .unwrap()
                    .set_modified(UNIX_EPOCH)
                    .unwrap();
            }
            if tray {
                let mut alerts = Alerts::new(
                    queue.folder.clone(),
                    queue.runtime_folder.path().join("settings"),
                );
                alerts
                    .refresh(Instant::now(), SystemTime::now(), false)
                    .unwrap();
            } else {
                let mut next = queue.serve(scope, &prompt(false), LINE_WAIT);
                start(&mut next);
                next.close();
            }
            assert!(pending.is_file());
            assert!(approved.iter().all(|path| !path.exists()));
            active.close();
        });
    }
}
