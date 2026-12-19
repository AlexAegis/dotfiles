mod judge_service_setup;

use std::{thread, time::Duration};

use approval_queue::{
    answer::Answer,
    judge_state::{JudgeState, Judgment},
    outcome::Outcome,
};
use judge_service_setup::{
    ACCEPTED, GO, LINE_WAIT, Queue, SKIP, START, STARTED, TITLE_CALL_WANTED, permission, request,
    verdict,
};

const SILENCE: Duration = Duration::from_millis(150);

fn judge_state_of_first(queue: &Queue) -> Option<JudgeState> {
    queue
        .waiting()
        .first()
        .and_then(|listed| listed.entry.judge.clone())
        .map(|judgment| judgment.state)
}

#[test]
fn should_leave_an_opencode_permission_to_the_owner_even_after_a_dangerous_verdict() {
    let queue = Queue::new();
    thread::scope(|scope| {
        let mut read = request("OpenCode: read", "default", false);
        read["host"] = "opencode".into();
        read["input"] = serde_json::json!({"action":"read","resources":["/project/file"]});
        let mut hook = queue.serve(scope, &read, LINE_WAIT);
        hook.send(STARTED);
        assert_eq!(hook.line(), ACCEPTED);
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(&hook.line()).unwrap(),
            serde_json::json!({"judge":"go", "manual_decline":true})
        );
        hook.send(&verdict("dangerous"));
        queue.wait_until(|q| matches!(judge_state_of_first(q), Some(JudgeState::Judged(_))));
        queue.advance_to(70_000);
        hook.no_line_for(SILENCE);
        let listed = queue.waiting();
        let actions = listed[0].entry.actions();
        assert!(actions.can_approve(START + 70_000));
        assert!(actions.decline);
        assert!(actions.deadline.is_none());
        queue.folder.answer(&listed[0].id, &Answer::ALLOW).unwrap();
        assert_eq!(hook.line(), r#"{"behavior":"allow"}"#);
        assert_eq!(hook.outcome(), Outcome::Answered(Answer::ALLOW));
    });
}

#[test]
fn should_accept_a_judge_give_it_a_slot_and_want_a_title_after_a_capped_verdict() {
    let queue = Queue::new();
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &permission(), LINE_WAIT);
        hook.send(STARTED);
        assert_eq!(hook.line(), ACCEPTED);
        assert_eq!(hook.line(), GO);
        hook.send(r#"{"judge":"message"}"#);
        hook.send(&verdict("capped"));
        assert_eq!(hook.line(), TITLE_CALL_WANTED);
        let listed = queue.waiting();
        assert!(matches!(
            listed[0].entry.judge.as_ref().unwrap().state,
            JudgeState::Judged(_)
        ));
        queue.folder.answer(&listed[0].id, &Answer::ALLOW).unwrap();
        assert_eq!(hook.line(), r#"{"behavior":"allow"}"#);
        assert_eq!(hook.outcome(), Outcome::Answered(Answer::ALLOW));
    });
}

#[test]
fn should_give_the_prompt_of_a_hook_without_a_judge_active_buttons_after_2_seconds() {
    let queue = Queue::new();
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &permission(), LINE_WAIT);
        let listed = queue.wait_for_entries(1);
        assert_eq!(
            listed[0].entry.judge,
            Some(Judgment {
                state: JudgeState::Waiting,
                at: START,
            })
        );
        let waiting_actions = listed[0].entry.actions();
        assert!(!waiting_actions.can_approve(START));
        assert!(!waiting_actions.decline);
        queue.advance_to(1_999);
        thread::sleep(SILENCE);
        assert_eq!(judge_state_of_first(&queue), Some(JudgeState::Waiting));
        queue.advance_to(2_000);
        queue.wait_until(|queue| judge_state_of_first(queue) == Some(JudgeState::NoJudge));
        let listed = queue.waiting();
        let active_actions = listed[0].entry.actions();
        assert!(active_actions.can_approve(START + 2_000));
        assert!(active_actions.decline);
        assert!(active_actions.deadline.is_none());
        queue.folder.answer(&listed[0].id, &Answer::ALLOW).unwrap();
        assert_eq!(hook.line(), r#"{"behavior":"allow"}"#);
    });
}

#[test]
fn should_ignore_a_started_line_after_the_window() {
    let queue = Queue::new();
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &permission(), LINE_WAIT);
        queue.wait_for_entries(1);
        queue.advance_to(2_000);
        queue.wait_until(|queue| judge_state_of_first(queue) == Some(JudgeState::NoJudge));
        hook.send(STARTED);
        hook.no_line_for(SILENCE);
        assert_eq!(judge_state_of_first(&queue), Some(JudgeState::NoJudge));
        hook.close();
        assert_eq!(hook.outcome(), Outcome::ClientLeft);
    });
}

#[test]
fn should_give_a_question_dialog_no_judge() {
    let queue = Queue::new();
    let mut question = request("AskUserQuestion", "default", false);
    question["input"] = serde_json::json!({ "questions": [] });
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &question, LINE_WAIT);
        hook.send(STARTED);
        hook.no_line_for(SILENCE);
        assert_eq!(queue.wait_for_entries(1)[0].entry.judge, None);
        hook.close();
    });
}

#[test]
fn should_end_the_review_at_a_refused_verdict_and_free_the_slot() {
    let queue = Queue::new();
    let held = queue.folder.take_judge_slot().unwrap();
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &permission(), LINE_WAIT);
        hook.send(STARTED);
        assert_eq!(hook.line(), ACCEPTED);
        assert_eq!(hook.line(), GO);
        assert!(queue.folder.take_judge_slot().is_none());
        hook.send(&verdict("safe"));
        assert_eq!(hook.line(), TITLE_CALL_WANTED);
        assert_eq!(judge_state_of_first(&queue), Some(JudgeState::NotJudged));
        assert!(queue.folder.take_judge_slot().is_some());
        hook.send(&verdict("dangerous"));
        hook.no_line_for(SILENCE);
        assert_eq!(judge_state_of_first(&queue), Some(JudgeState::NotJudged));
        hook.close();
    });
    drop(held);
}

#[test]
fn should_end_the_review_at_a_verdict_line_that_is_not_utf_8_and_ignore_one_before_started() {
    let queue = Queue::new();
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &permission(), LINE_WAIT);
        let mut line = verdict("capped").into_bytes();
        let reason = line.windows(3).position(|part| part == b"Not").unwrap();
        line.insert(reason, 0xFF);
        line.push(b'\n');
        hook.send_bytes(&line);
        hook.send(STARTED);
        assert_eq!(hook.line(), ACCEPTED);
        assert_eq!(hook.line(), GO);
        hook.send_bytes(&line);
        assert_eq!(hook.line(), TITLE_CALL_WANTED);
        assert_eq!(judge_state_of_first(&queue), Some(JudgeState::NotJudged));
        hook.close();
    });
}

#[test]
fn should_ignore_a_second_verdict() {
    let queue = Queue::new();
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &permission(), LINE_WAIT);
        hook.send(STARTED);
        assert_eq!(hook.line(), ACCEPTED);
        assert_eq!(hook.line(), GO);
        hook.send(&verdict("suspicious"));
        assert_eq!(hook.line(), TITLE_CALL_WANTED);
        hook.send(&verdict("dangerous"));
        queue.advance_to(100_000);
        hook.no_line_for(SILENCE);
        let Some(JudgeState::Judged(given)) = judge_state_of_first(&queue) else {
            panic!("no verdict");
        };
        assert_eq!(
            given.verdict,
            approval_queue::judge_lines::Verdict::Suspicious
        );
        hook.close();
    });
}

#[test]
fn should_let_a_third_judge_wait_for_a_slot_and_skip_it_after_30_seconds() {
    let queue = Queue::new();
    thread::scope(|scope| {
        let mut hooks: Vec<_> = (0..3)
            .map(|_| queue.serve(scope, &permission(), LINE_WAIT))
            .collect();
        let mut gone = 0;
        for hook in &mut hooks {
            hook.send(STARTED);
            assert_eq!(hook.line(), ACCEPTED);
        }
        thread::sleep(SILENCE);
        let mut waiting_for_slot = Vec::new();
        for (index, hook) in hooks.iter_mut().enumerate() {
            match hook.line_within(SILENCE) {
                Some(line) => {
                    assert_eq!(line, GO);
                    gone += 1;
                }
                None => waiting_for_slot.push(index),
            }
        }
        assert_eq!(gone, 2);
        assert_eq!(waiting_for_slot.len(), 1);
        let third = &mut hooks[waiting_for_slot[0]];
        queue.advance_to(29_999);
        third.no_line_for(SILENCE);
        queue.advance_to(30_000);
        assert_eq!(third.line(), SKIP);
        assert_eq!(third.line(), TITLE_CALL_WANTED);
    });
}

#[test]
fn should_give_a_third_judge_its_slot_at_once_while_two_judged_prompts_wait_for_the_owner() {
    let queue = Queue::new();
    thread::scope(|scope| {
        let mut judged = Vec::new();
        for _ in 0..2 {
            let mut hook = queue.serve(scope, &permission(), LINE_WAIT);
            hook.send(STARTED);
            assert_eq!(hook.line(), ACCEPTED);
            assert_eq!(hook.line(), GO);
            hook.send(&verdict("capped"));
            assert_eq!(hook.line(), TITLE_CALL_WANTED);
            judged.push(hook);
        }
        let mut third = queue.serve(scope, &permission(), LINE_WAIT);
        third.send(STARTED);
        assert_eq!(third.line(), ACCEPTED);
        assert_eq!(third.line(), GO);
        for listed in queue.waiting() {
            queue.folder.answer(&listed.id, &Answer::ALLOW).unwrap();
        }
        for mut hook in judged {
            assert_eq!(hook.line(), r#"{"behavior":"allow"}"#);
        }
    });
}

#[test]
fn should_free_the_slot_when_the_hook_leaves_during_the_review() {
    let queue = Queue::new();
    let held = queue.folder.take_judge_slot().unwrap();
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &permission(), LINE_WAIT);
        hook.send(STARTED);
        assert_eq!(hook.line(), ACCEPTED);
        assert_eq!(hook.line(), GO);
        assert!(queue.folder.take_judge_slot().is_none());
        hook.close();
        assert_eq!(hook.outcome(), Outcome::ClientLeft);
        assert!(queue.folder.take_judge_slot().is_some());
    });
    drop(held);
}

#[test]
fn should_keep_the_title_at_a_title_call_line_and_take_a_model_title_pending() {
    let queue = Queue::new();
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &permission(), LINE_WAIT);
        hook.send(STARTED);
        assert_eq!(hook.line(), ACCEPTED);
        hook.send(r#"{"title_call":"pending"}"#);
        hook.send(r#"{"title_call":"failed"}"#);
        hook.send(r#"{"title_call":"other"}"#);
        hook.send(r#"{"title":"Remove the worktree"}"#);
        queue.wait_until(|queue| {
            queue.waiting()[0].entry.title.as_deref() == Some("Remove the worktree")
        });
        hook.send(r#"{"title":"pending"}"#);
        queue.wait_until(|queue| queue.waiting()[0].entry.title.as_deref() == Some("pending"));
        hook.close();
        assert_eq!(hook.outcome(), Outcome::ClientLeft);
    });
}

#[test]
fn should_reply_only_the_answer_to_a_hook_that_sent_no_started_line() {
    let queue = Queue::new();
    thread::scope(|scope| {
        let mut hook = queue.serve(scope, &permission(), LINE_WAIT);
        queue.wait_for_entries(1);
        queue.advance_to(200_000);
        thread::sleep(SILENCE);
        let id = queue.waiting()[0].id.clone();
        queue
            .folder
            .answer(&id, &Answer::Deny { message: None })
            .unwrap();
        assert_eq!(hook.line(), r#"{"behavior":"deny"}"#);
        hook.no_line_for(SILENCE);
    });
}
