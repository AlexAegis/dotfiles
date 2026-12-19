mod judge_review_setup;
mod queue_folder_setup;

use approval_queue::{
    clock_reading::ClockReading,
    judge_lines::{JudgeLine, ServiceLine, Verdict},
    judge_state::JudgeState,
};
use judge_review_setup::{ADDED, at, judged, judging, stored, verdict};

const STEP_BACK: u64 = 3_600_000;

fn after_a_step_back(after_added: u64) -> ClockReading {
    ClockReading {
        wall_millis: ADDED - STEP_BACK + after_added,
        steady_millis: after_added,
    }
}

#[test]
fn should_end_the_window_after_2_seconds_also_after_a_step_back_of_the_wall_clock() {
    let judged = judged("default", false);
    let mut review = judged.review();
    assert_eq!(review.tick(after_a_step_back(1_999)), []);
    assert_eq!(judged.queue.judgment_of(judged.waiting.id()), None);
    assert_eq!(review.tick(after_a_step_back(2_000)), []);
    assert_eq!(stored(&judged), JudgeState::NoJudge);
}

#[test]
fn should_end_the_slot_wait_after_30_seconds_also_after_a_step_back_of_the_wall_clock() {
    let judged = judged("default", false);
    let others = [
        judged.queue.take_judge_slot().unwrap(),
        judged.queue.take_judge_slot().unwrap(),
    ];
    let mut review = judged.review();
    review.take_line(Some(JudgeLine::Started), at(100));
    assert_eq!(review.tick(after_a_step_back(30_099)), []);
    assert_eq!(
        review.tick(after_a_step_back(30_100)),
        [ServiceLine::Skip, ServiceLine::TitleCallWanted]
    );
    assert_eq!(stored(&judged), JudgeState::NotJudged);
    drop(others);
}

#[test]
fn should_not_offer_a_new_grant_when_the_slot_wait_has_expired() {
    let judged = judged("auto", false);
    let mut review = judged.review();
    review.take_line(Some(JudgeLine::Started), at(100));
    assert_eq!(
        review.tick(at(30_100)),
        [ServiceLine::Skip, ServiceLine::TitleCallWanted]
    );
    assert!(!review.holds_slot());
    assert_eq!(stored(&judged), JudgeState::NotJudged);
}

#[test]
fn should_end_the_review_125_seconds_after_go_also_after_a_step_back_of_the_wall_clock() {
    let judged = judged("default", false);
    let mut review = judging(&judged);
    assert_eq!(review.tick(after_a_step_back(125_199)), []);
    assert_eq!(
        review.tick(after_a_step_back(125_200)),
        [ServiceLine::TitleCallWanted]
    );
    assert_eq!(stored(&judged), JudgeState::NotJudged);
}

#[test]
fn should_count_the_decline_deadline_on_the_wall_clock() {
    let judged = judged("default", false);
    let mut review = judging(&judged);
    review.take_line(Some(verdict(Verdict::Dangerous)), at(300));
    assert_eq!(
        review
            .decline_at_deadline(after_a_step_back(12_800))
            .unwrap(),
        None
    );
    assert!(
        review
            .decline_at_deadline(ClockReading {
                wall_millis: ADDED + 12_800,
                steady_millis: 300,
            })
            .unwrap()
            .is_some()
    );
}
