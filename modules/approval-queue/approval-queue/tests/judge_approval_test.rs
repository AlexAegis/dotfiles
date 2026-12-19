mod judge_review_setup;
mod queue_folder_setup;

use std::{
    env, fs,
    io::{BufRead, BufReader, Write},
    os::unix::fs::PermissionsExt,
    path::Path,
    process::{Command, Stdio},
};

use approval_queue::{
    answer::Answer,
    judge_lines::{JudgeLine, ServiceLine, Verdict},
    judge_review::JudgeReview,
    judge_state::JudgeState,
    queue_folder::{AnswerExists, QueueFolder},
};
use judge_review_setup::{at, judged, stored};
use queue_folder_setup::{answers, entries};
use serde_json::json;

fn safe_line(review: &mut JudgeReview<'_>) -> JudgeLine {
    review.take_line(Some(JudgeLine::Started), at(1));
    let [ServiceLine::GoWithApproval(token)] = review.tick(at(2))[..] else {
        panic!("no approval token");
    };
    let line = json!({"judge":"verdict","verdict":"safe","reason":"","summary":"","safe_approval":format!("{token:032x}")});
    JudgeLine::parse(&line.to_string()).unwrap()
}

#[test]
fn should_refuse_automatic_decisions_when_the_published_review_no_longer_matches() {
    for approve in [true, false] {
        for replacement in [
            Some(
                serde_json::to_string(&approval_queue::judge_state::Judgment {
                    state: JudgeState::NotJudged,
                    at: 0,
                })
                .unwrap(),
            ),
            Some("broken".into()),
            None,
        ] {
            let fixture = judged("auto", false);
            let mut review = fixture.review();
            let safe = safe_line(&mut review);
            if !approve {
                review.take_line(Some(judge_review_setup::verdict(Verdict::Dangerous)), at(3));
            }
            let id = fixture.waiting.id();
            let path = fixture
                .runtime_folder
                .path()
                .join("approval-queue/judgments")
                .join(id);
            match replacement {
                Some(text) => fs::write(path, text).unwrap(),
                None => fs::remove_file(path).unwrap(),
            }
            if approve {
                review.take_line(Some(safe), at(4));
                assert!(!review.approved());
            } else {
                assert!(review.decline_at_deadline(at(12_503)).is_err());
                assert_eq!(review.decline_at_deadline(at(20_000)).unwrap(), None);
            }
            assert_eq!(fixture.queue.answer_for(id).unwrap(), None);
        }
    }
}

#[test]
fn should_not_accept_a_buffered_verdict_before_go() {
    for busy in [true, false] {
        let fixture = judged("auto", false);
        let _slots = busy.then(|| {
            [
                fixture.queue.take_judge_slot().unwrap(),
                fixture.queue.take_judge_slot().unwrap(),
            ]
        });
        let mut review = fixture.review();
        review.take_line(Some(JudgeLine::Started), at(1));
        review.take_line(Some(judge_review_setup::verdict(Verdict::Dangerous)), at(2));
        assert_eq!(review.deadline(), None);
        assert_eq!(review.decline_at_deadline(at(20_000)).unwrap(), None);
        assert_eq!(
            fixture.queue.answer_for(fixture.waiting.id()).unwrap(),
            None
        );
    }
}

#[test]
fn should_refuse_automatic_decisions_when_the_stored_request_changes() {
    for approve in [true, false] {
        let fixture = judged("auto", false);
        let mut review = fixture.review();
        let safe = safe_line(&mut review);
        let id = fixture.waiting.id();
        let path = entries(&fixture.runtime_folder).join(format!("{id}.json"));
        let mut changed = fixture.entry.clone();
        changed.folder.push_str("/other");
        fs::write(path, serde_json::to_vec(&changed).unwrap()).unwrap();
        if approve {
            review.take_line(Some(safe), at(3));
            assert!(!review.approved());
            assert!(
                matches!(stored(&fixture), JudgeState::Judged(v) if v.verdict == Verdict::Capped)
            );
        } else {
            review.take_line(Some(judge_review_setup::verdict(Verdict::Dangerous)), at(3));
            assert!(review.decline_at_deadline(at(12_503)).is_err());
        }
        assert_eq!(fixture.queue.answer_for(id).unwrap(), None);
    }
}

#[test]
fn should_keep_the_first_link_when_the_judge_and_the_owner_disagree() {
    for owner_first in [true, false] {
        let fixture = judged("auto", false);
        let mut review = fixture.review();
        let id = fixture.waiting.id();
        let deny = Answer::Deny { message: None };
        let line = safe_line(&mut review);
        if owner_first {
            fixture.queue.answer(id, &deny).unwrap();
        }
        assert_eq!(review.take_line(Some(line), at(3)), []);
        assert_eq!(review.approved(), !owner_first);
        if !owner_first {
            assert!(
                fixture
                    .queue
                    .answer(id, &deny)
                    .unwrap_err()
                    .is::<AnswerExists>()
            );
        }
        assert_eq!(
            fixture.queue.answer_for(id).unwrap(),
            Some(if owner_first { deny } else { Answer::ALLOW })
        );
    }
}

#[test]
fn should_preserve_a_denial_when_cleanup_cannot_check_the_entry() {
    let fixture = judged("auto", true);
    let mut review = fixture.review();
    let line = safe_line(&mut review);
    let id = fixture.waiting.id();
    let deny = Answer::Deny { message: None };
    fixture.queue.answer(id, &deny).unwrap();
    let entries = entries(&fixture.runtime_folder);
    fs::set_permissions(&entries, fs::Permissions::from_mode(0o400)).unwrap();
    assert!(entries.join(format!("{id}.json")).try_exists().is_err());
    let _ = fixture.queue.remove_leftovers();
    fs::set_permissions(&entries, fs::Permissions::from_mode(0o700)).unwrap();
    review.take_line(Some(line), at(3));
    assert!(!review.approved());
    assert_eq!(fixture.queue.answer_for(id).unwrap(), Some(deny));
}

#[test]
fn should_keep_a_failed_approval_manual_after_storage_recovers() {
    let fixture = judged("auto", true);
    let mut review = fixture.review();
    let line = safe_line(&mut review);
    let answers = answers(&fixture.runtime_folder);
    let saved = answers.with_extension("saved");
    fs::rename(&answers, &saved).unwrap();
    assert_eq!(
        review.take_line(Some(line.clone()), at(3)),
        [ServiceLine::TitleCallWanted]
    );
    fs::rename(saved, answers).unwrap();
    assert!(matches!(stored(&fixture), JudgeState::Judged(v) if v.verdict == Verdict::Capped));
    assert_eq!(review.deadline(), None);
    assert_eq!(review.take_line(Some(line), at(4)), []);
    assert_eq!(review.tick(at(70_000)), []);
    assert!(!review.approved());
    assert_eq!(
        fixture.queue.answer_for(fixture.waiting.id()).unwrap(),
        None
    );
}

#[test]
fn should_retry_the_approval_display_without_linking_a_second_answer() {
    let fixture = judged("auto", false);
    let mut review = fixture.review();
    let line = safe_line(&mut review);
    let judgments = fixture
        .runtime_folder
        .path()
        .join("approval-queue/judgments");
    fs::set_permissions(&judgments, fs::Permissions::from_mode(0o500)).unwrap();
    assert_eq!(review.take_line(Some(line), at(3)), []);
    assert!(review.approved());
    assert!(!review.is_judgment_stored_after_retry());
    fs::set_permissions(&judgments, fs::Permissions::from_mode(0o700)).unwrap();
    assert!(matches!(stored(&fixture), JudgeState::InReview { .. }));
    assert!(review.is_judgment_stored_after_retry());
    assert!(matches!(stored(&fixture), JudgeState::ApprovedByJudge(_)));
    assert_eq!(
        fixture.queue.answer_for(fixture.waiting.id()).unwrap(),
        Some(Answer::ALLOW)
    );
}

#[test]
fn should_choose_one_answer_across_processes() {
    let deny = Answer::Deny { message: None };
    if let Ok(id) = env::var("TEST_DENIAL_ID") {
        let queue = QueueFolder::in_runtime_folder(Path::new("."));
        println!("ready");
        let mut start = String::new();
        std::io::stdin().read_line(&mut start).unwrap();
        assert_eq!(start, "start\n");
        match queue.answer(&id, &deny) {
            Ok(()) => println!("denied"),
            Err(error) => assert!(
                error.is::<AnswerExists>() || error.to_string() == "Prompt busy",
                "{error}"
            ),
        }
        return;
    }
    let fixture = judged("auto", true);
    let id = fixture.waiting.id();
    let mut review = fixture.review();
    let line = safe_line(&mut review);
    let mut child = Command::new(env::current_exe().unwrap())
        .args([
            "--exact",
            "should_choose_one_answer_across_processes",
            "--nocapture",
        ])
        .current_dir(fixture.runtime_folder.path())
        .env("TEST_DENIAL_ID", id)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap())
        .lines()
        .map(Result::unwrap);
    assert!(output.any(|line| line.ends_with("ready")));
    child.stdin.take().unwrap().write_all(b"start\n").unwrap();
    review.take_line(Some(line), at(3));
    let denied = output.any(|line| line.ends_with("denied"));
    assert!(child.wait().unwrap().success());
    assert_ne!(review.approved(), denied);
    assert_eq!(
        fixture.queue.answer_for(id).unwrap(),
        Some(if denied { deny } else { Answer::ALLOW })
    );
}

#[test]
fn should_not_cap_or_emit_title_when_review_or_request_expires_under_contention() {
    let expired_review = judged("auto", true);
    let mut review = expired_review.review();
    let line = safe_line(&mut review);
    let emitted = review.take_line_until(Some(line), at(124_900), &|| Some(at(125_002)));
    assert_eq!(emitted, [ServiceLine::TitleCallWanted]);
    assert!(!review.approved());
    assert_eq!(stored(&expired_review), JudgeState::NotJudged);
    assert_eq!(
        expired_review
            .queue
            .answer_for(expired_review.waiting.id())
            .unwrap(),
        None
    );

    let expired_request = judged("auto", true);
    let mut review = expired_request.review();
    let line = safe_line(&mut review);
    let emitted = review.take_line_until(Some(line), at(100), &|| None);
    assert_eq!(emitted, []);
    assert!(!review.approved());
    assert!(matches!(
        stored(&expired_request),
        JudgeState::InReview { judging: true, .. }
    ));
    assert_eq!(
        expired_request
            .queue
            .answer_for(expired_request.waiting.id())
            .unwrap(),
        None
    );
}
