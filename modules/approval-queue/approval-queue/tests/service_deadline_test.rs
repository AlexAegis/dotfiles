mod judge_service_setup;

use std::{
    fs, process,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::Duration,
};

use approval_queue::{
    answer::Answer, judge_deadlines::judge_decline, judge_state::JudgeState, outcome::Outcome,
};
use judge_service_setup::{
    ACCEPTED, AUTO_ANSWER, GO, Hook, JUDGE_DECLINE, LINE_WAIT, Queue, START, STARTED,
    TITLE_CALL_WANTED, request, verdict,
};

const SILENCE: Duration = Duration::from_millis(150);
const SHORT_GRACE: Duration = Duration::from_millis(50);
const VERDICT_AFTER: u64 = 1_000;
const NO_LIST: &str = r#"{"error":"No list is open"}"#;

fn judge(queue: &Queue, hook: &mut Hook, given: &str) {
    hook.send(STARTED);
    assert_eq!(hook.line(), ACCEPTED);
    let go: serde_json::Value = serde_json::from_str(&hook.line()).unwrap();
    assert_eq!(go["judge"], "go");
    queue.advance_to(VERDICT_AFTER);
    hook.send(&verdict(given));
    queue.wait_until(|queue| {
        matches!(
            queue.waiting()[0]
                .entry
                .judge
                .as_ref()
                .map(|judgment| &judgment.state),
            Some(JudgeState::Judged(_))
        )
    });
}

#[test]
fn should_decline_a_dangerous_verdict_after_12_5_seconds_without_an_open_list() {
    for list_only in [false, true] {
        let queue = Queue::new();
        thread::scope(|scope| {
            let mut hook = queue.serve(scope, &request("Bash", "default", list_only), SHORT_GRACE);
            judge(&queue, &mut hook, "dangerous");
            let id = queue.waiting()[0].id.clone();
            queue.advance_to(VERDICT_AFTER + 12_499);
            hook.no_line_for(SILENCE);
            queue.advance_to(VERDICT_AFTER + 12_500);
            assert_eq!(hook.line(), AUTO_ANSWER);
            assert_eq!(hook.line(), JUDGE_DECLINE);
            assert_eq!(
                hook.outcome(),
                Outcome::DeclinedByJudge(judge_decline("Not its worktree"))
            );
            assert_eq!(queue.waiting(), []);
            assert!(matches!(
                queue.folder.judgment_of(&id).map(|judgment| judgment.state),
                Some(JudgeState::DeclinedByJudge(_))
            ));
        });
    }
}

#[test]
fn should_send_the_decline_and_remove_the_judgment_when_the_write_of_the_decline_fails() {
    let queue = Queue::new();
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &request("Bash", "default", false), LINE_WAIT);
        judge(&queue, &mut hook, "dangerous");
        let id = queue.waiting()[0].id.clone();
        let judgments = queue.runtime_folder.path().join("approval-queue/judgments");
        fs::create_dir(judgments.join(format!(".{id}.{}.tmp", process::id()))).unwrap();
        queue.advance_to(VERDICT_AFTER + 12_500);
        assert_eq!(hook.line(), AUTO_ANSWER);
        assert_eq!(hook.line(), JUDGE_DECLINE);
        assert_eq!(
            hook.outcome(),
            Outcome::DeclinedByJudge(judge_decline("Not its worktree"))
        );
        assert!(!judgments.join(&id).exists());
    });
}

#[test]
fn should_decline_a_suspicious_verdict_after_65_seconds_in_auto_mode() {
    let queue = Queue::new();
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &request("Bash", "auto", true), SHORT_GRACE);
        judge(&queue, &mut hook, "suspicious");
        assert_eq!(hook.line(), TITLE_CALL_WANTED);
        queue.advance_to(VERDICT_AFTER + 64_999);
        hook.no_line_for(SILENCE);
        queue.advance_to(VERDICT_AFTER + 65_000);
        assert_eq!(hook.line(), AUTO_ANSWER);
        assert_eq!(hook.line(), JUDGE_DECLINE);
    });
}

#[test]
fn should_never_decline_a_suspicious_verdict_in_default_mode() {
    let queue = Queue::new();
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &request("Bash", "default", false), LINE_WAIT);
        judge(&queue, &mut hook, "suspicious");
        assert_eq!(hook.line(), TITLE_CALL_WANTED);
        queue.advance_to(VERDICT_AFTER + 1_000_000);
        hook.no_line_for(SILENCE);
        let id = queue.waiting()[0].id.clone();
        queue.folder.answer(&id, &Answer::ALLOW).unwrap();
        assert_eq!(hook.line(), r#"{"behavior":"allow"}"#);
    });
}

#[test]
fn should_never_answer_a_capped_verdict_by_itself() {
    let queue = Queue::new();
    thread::scope(|scope| {
        let mut hook = queue.serve(
            scope,
            &request("Bash", "bypassPermissions", false),
            LINE_WAIT,
        );
        judge(&queue, &mut hook, "capped");
        assert_eq!(hook.line(), TITLE_CALL_WANTED);
        for later in [12_500, 65_000, 125_000, 10_000_000] {
            queue.advance_to(VERDICT_AFTER + later);
            hook.no_line_for(SILENCE);
        }
        assert_eq!(queue.waiting().len(), 1);
        hook.close();
        assert_eq!(hook.outcome(), Outcome::ClientLeft);
    });
}

#[test]
fn should_send_the_answer_of_the_owner_at_11_seconds_without_auto_answer() {
    let queue = Queue::new();
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &request("Bash", "auto", true), SHORT_GRACE);
        judge(&queue, &mut hook, "dangerous");
        queue.advance_to(VERDICT_AFTER + 11_000);
        let id = queue.waiting()[0].id.clone();
        queue.folder.answer(&id, &Answer::ALLOW).unwrap();
        assert_eq!(hook.line(), r#"{"behavior":"allow"}"#);
        queue.advance_to(VERDICT_AFTER + 12_500);
        hook.no_line_for(SILENCE);
        assert_eq!(hook.outcome(), Outcome::Answered(Answer::ALLOW));
    });
}

#[test]
fn should_send_the_answer_of_the_owner_stored_between_the_last_poll_and_the_link_of_the_deadline() {
    let queue = Queue::new();
    let answered = AtomicBool::new(false);
    let answer_at_the_deadline = |queue: &Queue| {
        if queue.clock.load(Ordering::SeqCst) >= START + VERDICT_AFTER + 12_500
            && !answered.swap(true, Ordering::SeqCst)
        {
            let id = queue.folder.waiting_ids().unwrap().remove(0);
            queue.folder.answer(&id, &Answer::ALLOW).unwrap();
        }
    };
    thread::scope(|scope| {
        let mut hook = queue.serve_with(
            scope,
            &request("Bash", "default", false),
            LINE_WAIT,
            answer_at_the_deadline,
        );
        judge(&queue, &mut hook, "dangerous");
        queue.advance_to(VERDICT_AFTER + 12_500);
        assert_eq!(hook.line(), r#"{"behavior":"allow"}"#);
        assert_eq!(hook.outcome(), Outcome::Answered(Answer::ALLOW));
    });
    assert!(answered.load(Ordering::SeqCst));
}

#[test]
fn should_send_a_list_only_prompt_of_a_hook_without_a_judge_back_after_the_window_and_the_grace() {
    let queue = Queue::new();
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &request("Bash", "default", true), SHORT_GRACE);
        queue.wait_for_entries(1);
        hook.no_line_for(SILENCE);
        queue.advance_to(2_000);
        assert_eq!(hook.line(), NO_LIST);
        assert_eq!(hook.outcome(), Outcome::NoList);
    });
}

#[test]
fn should_send_a_list_only_question_dialog_back_after_the_grace_alone() {
    let queue = Queue::new();
    let mut question = request("AskUserQuestion", "default", true);
    question["input"] = serde_json::json!({ "questions": [] });
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &question, SHORT_GRACE);
        assert_eq!(hook.line(), NO_LIST);
        assert_eq!(hook.outcome(), Outcome::NoList);
    });
}

#[test]
fn should_keep_a_list_only_prompt_through_its_review_and_send_it_back_after_the_verdict() {
    let queue = Queue::new();
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &request("Bash", "default", true), SHORT_GRACE);
        hook.send(STARTED);
        assert_eq!(hook.line(), ACCEPTED);
        assert_eq!(hook.line(), GO);
        queue.advance_to(80_000);
        hook.no_line_for(SILENCE);
        hook.send(&verdict("capped"));
        assert_eq!(hook.line(), TITLE_CALL_WANTED);
        assert_eq!(hook.line(), NO_LIST);
    });
}

#[test]
fn should_send_the_decline_of_the_judge_in_the_form_of_an_answer_file() {
    let decline: Answer = serde_json::from_str(JUDGE_DECLINE).unwrap();
    assert_eq!(decline, judge_decline("Not its worktree"));
    assert_eq!(serde_json::to_string(&decline).unwrap(), JUDGE_DECLINE);
}
