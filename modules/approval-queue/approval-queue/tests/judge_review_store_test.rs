mod judge_review_setup;
mod queue_folder_setup;

use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf};

use approval_queue::{
    button_looks::{ButtonLook, ButtonLooks},
    judge_lines::{JudgeLine, ServiceLine, Verdict},
    judge_review::LinkedAnswer,
    judge_state::JudgeState,
};
use judge_review_setup::{Judged, at, judged, judging, stored, verdict};

fn judgments(judged: &Judged) -> PathBuf {
    judged
        .runtime_folder
        .path()
        .join("approval-queue/judgments")
}

fn set_writable(judged: &Judged, is_writable: bool) {
    let mode = if is_writable { 0o700 } else { 0o500 };
    fs::set_permissions(judgments(judged), fs::Permissions::from_mode(mode)).unwrap();
}

fn listed_looks(judged: &Judged, now: u64) -> (Option<JudgeState>, ButtonLooks) {
    let listed = judged.queue.waiting().unwrap().remove(0);
    let looks = ButtonLooks::of(&listed.entry, now);
    (listed.entry.judge.map(|judgment| judgment.state), looks)
}

#[test]
fn should_store_the_verdict_at_the_next_tick_after_a_failed_write() {
    let judged = judged("default", true);
    let mut review = judging(&judged);
    set_writable(&judged, false);
    assert_eq!(
        review.take_line(Some(verdict(Verdict::Capped)), at(300)),
        [ServiceLine::TitleCallWanted]
    );
    assert!(matches!(stored(&judged), JudgeState::InReview { .. }));
    assert_eq!(review.tick(at(400)), []);
    assert!(matches!(stored(&judged), JudgeState::InReview { .. }));
    set_writable(&judged, true);
    assert_eq!(review.tick(at(500)), []);
    let (state, looks) = listed_looks(&judged, judge_review_setup::ADDED + 500);
    assert!(matches!(state, Some(JudgeState::Judged(_))), "{state:?}");
    assert_eq!(looks.approve, ButtonLook::Active);
    assert_eq!(looks.decline, ButtonLook::Active);
}

#[test]
fn should_store_none_at_the_next_tick_after_a_failed_write_for_a_hook_without_a_judge() {
    let judged = judged("default", true);
    let mut review = judged.review();
    set_writable(&judged, false);
    assert_eq!(review.tick(at(2_000)), []);
    assert_eq!(listed_looks(&judged, 0).0, Some(JudgeState::Waiting));
    assert_eq!(review.tick(at(2_200)), []);
    assert_eq!(listed_looks(&judged, 0).0, Some(JudgeState::Waiting));
    set_writable(&judged, true);
    assert_eq!(review.tick(at(2_400)), []);
    let (state, looks) = listed_looks(&judged, 0);
    assert_eq!(state, Some(JudgeState::NoJudge));
    assert_eq!(looks, ButtonLooks::default());
}

#[test]
fn should_store_declined_by_the_judge_at_the_retry_after_a_failed_write() {
    let judged = judged("default", false);
    let mut review = judging(&judged);
    review.take_line(Some(verdict(Verdict::Dangerous)), at(300));
    set_writable(&judged, false);
    assert!(matches!(
        review.decline_at_deadline(at(12_800)).unwrap(),
        Some(LinkedAnswer::OfJudge(_))
    ));
    assert!(matches!(stored(&judged), JudgeState::Judged(_)));
    assert!(!review.is_judgment_stored_after_retry());
    set_writable(&judged, true);
    assert!(review.is_judgment_stored_after_retry());
    assert!(matches!(stored(&judged), JudgeState::DeclinedByJudge(_)));
}

#[test]
fn should_take_the_next_line_while_a_write_fails() {
    let judged = judged("default", false);
    let mut review = judging(&judged);
    set_writable(&judged, false);
    assert_eq!(review.take_line(Some(JudgeLine::Message), at(300)), []);
    assert_eq!(
        review.take_line(Some(verdict(Verdict::Capped)), at(400)),
        [ServiceLine::TitleCallWanted]
    );
    set_writable(&judged, true);
    assert!(review.is_judgment_stored_after_retry());
    assert!(matches!(stored(&judged), JudgeState::Judged(_)));
}
