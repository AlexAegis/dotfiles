mod judge_review_setup;
mod queue_folder_setup;

use approval_queue::{
    answer::Answer,
    judge_deadlines::judge_decline,
    judge_lines::{JudgeLine, ServiceLine, Verdict},
    judge_review::{JudgeReview, LinkedAnswer, link_decline},
    judge_state::{JudgeState, Judgment},
};
use judge_review_setup::{ADDED, at, judged, judging, stored, verdict};
use queue_folder_setup::{entry, queue};

#[test]
fn should_end_the_wait_without_a_judge_after_2_seconds() {
    let judged = judged("default", false);
    let mut review = judged.review();
    assert_eq!(review.tick(at(1_999)), []);
    assert_eq!(judged.queue.judgment_of(judged.waiting.id()), None);
    assert!(review.holds_back_no_list_grace());
    assert_eq!(review.tick(at(2_000)), []);
    assert_eq!(stored(&judged), JudgeState::NoJudge);
    assert!(!review.holds_back_no_list_grace());
}

#[test]
fn should_ignore_a_started_line_after_the_window() {
    let judged = judged("default", false);
    let mut review = judged.review();
    assert_eq!(review.take_line(Some(JudgeLine::Started), at(2_100)), []);
    assert_eq!(stored(&judged), JudgeState::NoJudge);
}

#[test]
fn should_take_a_slot_after_the_started_line_and_free_it_at_the_verdict() {
    let judged = judged("default", false);
    let mut review = judging(&judged);
    assert!(review.holds_slot());
    assert_eq!(
        stored(&judged),
        JudgeState::InReview {
            judging: true,
            messages: 0
        }
    );
    assert_eq!(review.take_line(Some(JudgeLine::Message), at(300)), []);
    assert_eq!(
        judged.queue.judgment_of(judged.waiting.id()).unwrap(),
        Judgment {
            state: JudgeState::InReview {
                judging: true,
                messages: 1
            },
            at: ADDED + 300,
        }
    );
    assert_eq!(
        review.take_line(Some(verdict(Verdict::Capped)), at(400)),
        [ServiceLine::TitleCallWanted]
    );
    assert!(!review.holds_slot());
    assert!(judged.queue.take_judge_slot().is_some());
    assert!(!review.holds_back_no_list_grace());
}

#[test]
fn should_skip_the_judge_after_30_seconds_without_a_slot() {
    let judged = judged("default", false);
    let others = [
        judged.queue.take_judge_slot().unwrap(),
        judged.queue.take_judge_slot().unwrap(),
    ];
    let mut review = judged.review();
    review.take_line(Some(JudgeLine::Started), at(100));
    assert_eq!(review.tick(at(30_099)), []);
    assert_eq!(
        stored(&judged),
        JudgeState::InReview {
            judging: false,
            messages: 0
        }
    );
    assert_eq!(
        review.tick(at(30_100)),
        [ServiceLine::Skip, ServiceLine::TitleCallWanted]
    );
    assert_eq!(stored(&judged), JudgeState::NotJudged);
    drop(others);
}

#[test]
fn should_send_go_when_a_slot_frees_within_the_wait() {
    let judged = judged("default", false);
    let other = judged.queue.take_judge_slot().unwrap();
    let held = judged.queue.take_judge_slot().unwrap();
    let mut review = judged.review();
    review.take_line(Some(JudgeLine::Started), at(100));
    assert_eq!(review.tick(at(10_000)), []);
    drop(held);
    assert_eq!(review.tick(at(10_200)), [ServiceLine::Go]);
    drop(other);
}

#[test]
fn should_end_the_review_as_not_judged_125_seconds_after_go() {
    let judged = judged("default", false);
    let mut review = judging(&judged);
    assert_eq!(review.tick(at(125_199)), []);
    assert_eq!(review.tick(at(125_200)), [ServiceLine::TitleCallWanted]);
    assert_eq!(stored(&judged), JudgeState::NotJudged);
    assert!(!review.holds_slot());
}

#[test]
fn should_end_the_review_as_not_judged_at_a_refused_judge_line_and_free_the_slot() {
    let judged = judged("default", false);
    let mut review = judging(&judged);
    assert_eq!(
        review.take_line(None, at(300)),
        [ServiceLine::TitleCallWanted]
    );
    assert_eq!(stored(&judged), JudgeState::NotJudged);
    assert!(!review.holds_slot());
    assert_eq!(
        review.take_line(Some(verdict(Verdict::Dangerous)), at(400)),
        []
    );
    assert_eq!(stored(&judged), JudgeState::NotJudged);
}

#[test]
fn should_end_the_review_at_a_failed_line() {
    let judged = judged("default", false);
    let mut review = judging(&judged);
    assert_eq!(
        review.take_line(Some(JudgeLine::Failed), at(300)),
        [ServiceLine::TitleCallWanted]
    );
    assert_eq!(stored(&judged), JudgeState::NotJudged);
}

#[test]
fn should_want_no_title_call_after_a_dangerous_verdict() {
    let judged = judged("default", false);
    let mut review = judging(&judged);
    assert_eq!(
        review.take_line(Some(verdict(Verdict::Dangerous)), at(300)),
        []
    );
    assert!(review.holds_back_no_list_grace());
}

#[test]
fn should_want_one_title_call_after_a_suspicious_verdict_also_in_auto_mode() {
    let judged = judged("auto", false);
    let mut review = judging(&judged);
    assert_eq!(
        review.take_line(Some(verdict(Verdict::Suspicious)), at(300)),
        [ServiceLine::TitleCallWanted]
    );
    assert_eq!(
        review.take_line(Some(verdict(Verdict::Capped)), at(400)),
        []
    );
    assert!(review.holds_back_no_list_grace());
}

#[test]
fn should_decline_a_dangerous_verdict_at_its_deadline_and_not_before() {
    let judged = judged("default", false);
    let mut review = judging(&judged);
    review.take_line(Some(verdict(Verdict::Dangerous)), at(300));
    assert_eq!(review.decline_at_deadline(at(12_799)).unwrap(), None);
    assert_eq!(judged.queue.answer_for(judged.waiting.id()).unwrap(), None);
    let decline = judge_decline("Not its folder");
    assert_eq!(
        review.decline_at_deadline(at(12_800)).unwrap(),
        Some(LinkedAnswer::OfJudge(decline.clone()))
    );
    assert_eq!(
        judged.queue.answer_for(judged.waiting.id()).unwrap(),
        Some(decline)
    );
    assert!(matches!(stored(&judged), JudgeState::DeclinedByJudge(_)));
}

#[test]
fn should_decline_a_suspicious_verdict_after_65_seconds_only_in_the_autonomous_modes() {
    for (mode, declines) in [
        ("auto", true),
        ("bypassPermissions", true),
        ("default", false),
        ("acceptEdits", false),
        ("plan", false),
    ] {
        let judged = judged(mode, false);
        let mut review = judging(&judged);
        review.take_line(Some(verdict(Verdict::Suspicious)), at(300));
        assert_eq!(review.decline_at_deadline(at(65_299)).unwrap(), None);
        let at_deadline = review.decline_at_deadline(at(65_300)).unwrap();
        assert_eq!(at_deadline.is_some(), declines, "{mode}");
        assert_eq!(review.decline_at_deadline(at(1_000_000)).unwrap(), None);
    }
}

#[test]
fn should_never_answer_a_capped_verdict() {
    let judged = judged("bypassPermissions", false);
    let mut review = judging(&judged);
    review.take_line(Some(verdict(Verdict::Capped)), at(300));
    for later in [12_800, 65_300, 125_200, 100_000_000] {
        assert_eq!(review.tick(at(later)), []);
        assert_eq!(review.decline_at_deadline(at(later)).unwrap(), None);
    }
    assert_eq!(judged.queue.answer_for(judged.waiting.id()).unwrap(), None);
}

#[test]
fn should_send_the_answer_of_the_owner_when_its_link_won_before_the_deadline() {
    let judged = judged("default", false);
    let owner = Answer::Deny {
        message: Some("Use a branch".to_owned()),
    };
    judged.queue.answer(judged.waiting.id(), &owner).unwrap();
    assert_eq!(
        link_decline(&judged.queue, judged.waiting.id(), "Not its folder").unwrap(),
        LinkedAnswer::OfOwner(owner.clone())
    );
    let mut review = judging(&judged);
    review.take_line(Some(verdict(Verdict::Dangerous)), at(300));
    assert_eq!(
        review.decline_at_deadline(at(12_800)).unwrap(),
        Some(LinkedAnswer::OfOwner(owner))
    );
    assert!(matches!(stored(&judged), JudgeState::Judged(_)));
}

#[test]
fn should_take_no_judge_lines_for_a_question_dialog() {
    let (_runtime_folder, queue) = queue();
    let question = entry("AskUserQuestion");
    let waiting = queue.add(&question).unwrap();
    let mut review = JudgeReview::of(&queue, waiting.id(), &question, 0);
    assert_eq!(review.take_line(Some(JudgeLine::Started), at(0)), []);
    assert_eq!(review.tick(at(200_000)), []);
    assert!(!review.holds_back_no_list_grace());
    assert_eq!(queue.judgment_of(waiting.id()), None);
}

#[test]
fn should_hold_back_the_no_list_grace_until_the_review_ends_without_a_deadline() {
    let judged = judged("default", true);
    let mut review = judged.review();
    assert!(review.holds_back_no_list_grace());
    review.take_line(Some(JudgeLine::Started), at(100));
    assert!(review.holds_back_no_list_grace());
    review.tick(at(200));
    assert!(review.holds_back_no_list_grace());
    review.take_line(Some(verdict(Verdict::Suspicious)), at(300));
    assert!(!review.holds_back_no_list_grace());
}

#[test]
fn should_withhold_judge_slot_for_closed_list_manual_antigravity_and_acquire_when_list_opens() {
    let (_runtime_folder, queue) = queue();
    let mut prompt = entry("run_command");
    prompt.host = "antigravity".into();
    prompt.mode = "review".into();
    prompt.list_only = true;
    prompt.judge = Some(Judgment {
        state: JudgeState::Waiting,
        at: ADDED,
    });
    let waiting = queue.add(&prompt).unwrap();
    let mut review = JudgeReview::of(&queue, waiting.id(), &prompt, 0);
    assert!(!review.holds_back_no_list_grace());
    assert_eq!(
        review.take_line(Some(JudgeLine::Started), at(100)),
        [ServiceLine::Accepted]
    );
    assert!(!review.holds_back_no_list_grace());
    assert_eq!(review.tick(at(200)), []);
    assert!(!review.holds_slot());
    let _open = queue.open_list().unwrap();
    assert_eq!(review.tick(at(300)), [ServiceLine::Go]);
    assert!(review.holds_slot());
}
