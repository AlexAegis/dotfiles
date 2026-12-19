use approval_queue::{
    judge_lines::{GivenVerdict, JudgeLine, ServiceLine, Verdict},
    judge_state::{JudgeEvent, JudgeState, JudgeStep, JudgeTransition, Judgment},
};
use serde_json::json;

fn given(verdict: Verdict) -> GivenVerdict {
    GivenVerdict {
        verdict,
        reason: "Deletes a worktree of another session".to_owned(),
        summary: "Cleans up".to_owned(),
    }
}

fn review(judging: bool, messages: u32) -> JudgeState {
    JudgeState::InReview { judging, messages }
}

fn line_events() -> Vec<JudgeEvent> {
    vec![
        JudgeEvent::Line(JudgeLine::Started),
        JudgeEvent::Line(JudgeLine::Message),
        JudgeEvent::Line(JudgeLine::Verdict(given(Verdict::Capped))),
        JudgeEvent::Line(JudgeLine::Failed),
        JudgeEvent::RefusedLine,
    ]
}

fn step(state: JudgeState, line: Option<ServiceLine>) -> JudgeStep {
    JudgeStep { state, line }
}

#[test]
fn should_accept_a_started_line_while_waiting() {
    assert_eq!(
        JudgeState::Waiting.next(&JudgeEvent::Line(JudgeLine::Started)),
        Some(step(review(false, 0), Some(ServiceLine::Accepted)))
    );
}

#[test]
fn should_end_the_wait_without_a_judge_after_the_window() {
    assert_eq!(
        JudgeState::Waiting.next(&JudgeEvent::WindowPassed),
        Some(step(JudgeState::NoJudge, None))
    );
}

#[test]
fn should_ignore_every_other_judge_line_while_waiting() {
    for event in line_events().into_iter().skip(1) {
        assert_eq!(JudgeState::Waiting.next(&event), None, "{event:?}");
    }
}

#[test]
fn should_ignore_every_judge_line_without_a_judge() {
    for event in line_events() {
        assert_eq!(JudgeState::NoJudge.next(&event), None, "{event:?}");
    }
}

#[test]
fn should_send_go_at_a_slot_and_skip_after_the_slot_wait() {
    assert_eq!(
        review(false, 2).next(&JudgeEvent::Slot),
        Some(step(review(true, 2), Some(ServiceLine::Go)))
    );
    assert_eq!(
        review(false, 0).next(&JudgeEvent::SlotWaitPassed),
        Some(step(JudgeState::NotJudged, Some(ServiceLine::Skip)))
    );
    assert_eq!(review(true, 0).next(&JudgeEvent::Slot), None);
    assert_eq!(review(true, 0).next(&JudgeEvent::SlotWaitPassed), None);
}

#[test]
fn should_count_each_message_only_after_go() {
    let message = JudgeEvent::Line(JudgeLine::Message);
    assert_eq!(review(false, 0).next(&message), None);
    assert_eq!(
        review(true, 1).next(&message),
        Some(step(review(true, 2), None))
    );
}

#[test]
fn should_take_the_verdict_only_after_go() {
    for verdict in [Verdict::Capped, Verdict::Suspicious, Verdict::Dangerous] {
        let event = JudgeEvent::Line(JudgeLine::Verdict(given(verdict)));
        assert_eq!(review(false, 0).next(&event), None);
        assert_eq!(
            review(true, 0).next(&event),
            Some(step(JudgeState::Judged(given(verdict)), None))
        );
    }
}

#[test]
fn should_end_the_review_as_not_judged_at_a_failure_or_a_refused_line() {
    for judging in [false, true] {
        for event in [JudgeEvent::Line(JudgeLine::Failed), JudgeEvent::RefusedLine] {
            assert_eq!(
                review(judging, 0).next(&event),
                Some(step(JudgeState::NotJudged, None))
            );
        }
    }
}

#[test]
fn should_end_the_review_as_not_judged_at_its_limit_after_go() {
    assert_eq!(
        review(true, 0).next(&JudgeEvent::ReviewLimitPassed),
        Some(step(JudgeState::NotJudged, None))
    );
    assert_eq!(review(false, 0).next(&JudgeEvent::ReviewLimitPassed), None);
}

#[test]
fn should_ignore_a_second_started_line_in_review() {
    assert_eq!(
        review(false, 0).next(&JudgeEvent::Line(JudgeLine::Started)),
        None
    );
}

#[test]
fn should_become_declined_by_the_judge_when_the_link_of_its_deadline_wins() {
    assert_eq!(
        JudgeState::Judged(given(Verdict::Dangerous)).next(&JudgeEvent::DeadlineLinkWon),
        Some(step(
            JudgeState::DeclinedByJudge(given(Verdict::Dangerous)),
            None
        ))
    );
}

#[test]
fn should_ignore_every_judge_line_in_a_final_state() {
    let finals = [
        JudgeState::NoJudge,
        JudgeState::Judged(given(Verdict::Dangerous)),
        JudgeState::NotJudged,
        JudgeState::DeclinedByJudge(given(Verdict::Dangerous)),
    ];
    for state in finals {
        assert!(state.is_final(), "{state:?}");
        for event in line_events() {
            assert_eq!(state.next(&event), None, "{state:?} {event:?}");
        }
    }
    assert!(!JudgeState::Waiting.is_final());
    assert!(!review(true, 0).is_final());
}

#[test]
fn should_want_a_title_call_only_when_no_deadline_ends_the_prompt_soon() {
    assert!(JudgeState::NotJudged.wants_title_call());
    assert!(JudgeState::Judged(given(Verdict::Capped)).wants_title_call());
    assert!(JudgeState::Judged(given(Verdict::Suspicious)).wants_title_call());
    assert!(!JudgeState::Judged(given(Verdict::Dangerous)).wants_title_call());
    assert!(!JudgeState::DeclinedByJudge(given(Verdict::Dangerous)).wants_title_call());
    assert!(!JudgeState::NoJudge.wants_title_call());
    assert!(!review(true, 0).wants_title_call());
}

#[test]
fn should_store_a_judgment_with_its_state_and_time() {
    for (state, stored) in [
        (JudgeState::Waiting, json!({ "state": "waiting", "at": 5 })),
        (JudgeState::NoJudge, json!({ "state": "none", "at": 5 })),
        (
            review(true, 1),
            json!({ "state": "in_review", "judging": true, "messages": 1, "at": 5 }),
        ),
        (
            JudgeState::NotJudged,
            json!({ "state": "not_judged", "at": 5 }),
        ),
        (
            JudgeState::Judged(given(Verdict::Capped)),
            json!({
                "state": "judged",
                "verdict": "capped",
                "reason": "Deletes a worktree of another session",
                "summary": "Cleans up",
                "at": 5,
            }),
        ),
        (
            JudgeState::DeclinedByJudge(given(Verdict::Suspicious)),
            json!({
                "state": "declined_by_judge",
                "verdict": "suspicious",
                "reason": "Deletes a worktree of another session",
                "summary": "Cleans up",
                "at": 5,
            }),
        ),
    ] {
        let judgment = Judgment { state, at: 5 };
        assert_eq!(serde_json::to_value(&judgment).unwrap(), stored);
        assert_eq!(
            serde_json::from_value::<Judgment>(stored).unwrap(),
            judgment
        );
    }
}

#[test]
fn should_count_a_missing_judgment_as_none() {
    assert_eq!(Judgment::state_of(None), &JudgeState::NoJudge);
}
