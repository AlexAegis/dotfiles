use std::{fs, time::Duration};

use crate::{
    CommandCenter,
    answer::{Answer, Answers},
    entry::Entry,
    judge_lines::{GivenVerdict, Verdict},
    judge_state::{JudgeState, Judgment},
    queue_folder::QueueFolder,
    request::AnswerFormat,
};
use command_center_api::{Command, Decision, Outcome, ReadStatus, Selection, SubmitError, Window};
use serde_json::json;

const WAIT: Duration = Duration::from_secs(3);

mod competing_windows;
mod projection_contract;

fn queue() -> (tempfile::TempDir, QueueFolder) {
    let runtime = tempfile::tempdir().unwrap();
    let queue = QueueFolder::in_runtime_folder(runtime.path());
    queue.create().unwrap();
    (runtime, queue)
}

fn entry(tool: &str) -> Entry {
    Entry {
        tool: tool.into(),
        host: "claude-code".into(),
        ..Entry::default()
    }
}

fn decision(window: &Window, decision: Decision) -> Command {
    let update = window.receive(WAIT).unwrap();
    let prompt = &update.snapshot.unwrap().prompts[0];
    Command::Decide {
        target: prompt.target.clone(),
        decision,
        message: Some("  test  ".into()),
    }
}

fn result(window: &Window, command: Command) -> Outcome {
    let sequence = window.submit(command).unwrap();
    loop {
        let update = window.receive(WAIT).unwrap();
        if let Some(result) = update.results.first() {
            assert_eq!(result.sequence, sequence);
            return result.outcome.clone();
        }
    }
}

#[test]
fn should_keep_leases_separate_and_reject_a_second_answer() {
    let (_runtime, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    let center = CommandCenter::new(queue.clone());
    let one = center.open_window().unwrap();
    let two = center.open_window().unwrap();
    let approve = decision(&one, Decision::ApproveOnce);
    let decline = decision(&two, Decision::Decline);
    queue.set_title(waiting.id(), "Changed title").unwrap();
    assert_eq!(result(&one, approve), Outcome::Recorded);
    one.close(WAIT);
    assert!(queue.has_open_list().unwrap());
    assert!(matches!(result(&two, decline), Outcome::Refused(_)));
    assert_eq!(
        queue.answer_for(waiting.id()).unwrap(),
        Some(Answer::Allow {
            answers: None,
            message: Some("test".into())
        })
    );
    two.close(WAIT);
    assert!(!queue.has_open_list().unwrap());
}

#[test]
fn should_revalidate_the_review_and_read_status_under_the_decision_lock() {
    let (runtime, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    let center = CommandCenter::new(queue.clone());
    let window = center.open_window().unwrap();
    let approve = decision(&window, Decision::ApproveOnce);
    let path = runtime
        .path()
        .join("approval-queue/judgments")
        .join(waiting.id());
    fs::write(&path, r#"{"state":"newer"}"#).unwrap();
    assert!(matches!(result(&window, approve), Outcome::Refused(_)));
    let degraded = center.open_window().unwrap();
    let approve = decision(&degraded, Decision::ApproveOnce);
    queue
        .set_judgment(
            waiting.id(),
            &Judgment {
                state: JudgeState::NotJudged,
                at: 0,
            },
        )
        .unwrap();
    assert!(matches!(result(&degraded, approve), Outcome::Refused(_)));
    queue
        .set_judgment(
            waiting.id(),
            &Judgment {
                state: JudgeState::Judged(GivenVerdict {
                    verdict: Verdict::Dangerous,
                    reason: "Risk".into(),
                    summary: String::new(),
                }),
                at: crate::judge_deadlines::system_millis(),
            },
        )
        .unwrap();
    let delayed = center.open_window().unwrap();
    let approve = decision(&delayed, Decision::ApproveOnce);
    assert!(matches!(result(&delayed, approve), Outcome::Refused(_)));
    assert_eq!(queue.answer_for(waiting.id()).unwrap(), None);
}

#[test]
fn should_encode_ordered_choices_and_typed_commas_without_splitting() {
    let (_runtime, queue) = queue();
    let mut prompt = entry("AskUserQuestion");
    prompt.answer_format = AnswerFormat::Arrays;
    prompt.input = json!({"questions":[{
        "question":"Name?", "multiSelect":true,
        "options":[{"label":"A, B"},{"label":"C"}]
    }]})
    .as_object()
    .unwrap()
    .clone();
    let waiting = queue.add(&prompt).unwrap();
    let center = CommandCenter::new(queue.clone());
    let window = center.open_window().unwrap();
    let command = decision(
        &window,
        Decision::Respond(vec![Selection {
            choices: vec![1, 0],
            typed: Some("me, too".into()),
        }]),
    );
    window.submit(command).unwrap();
    assert_eq!(window.close(WAIT)[0].outcome, Outcome::Recorded);
    let Some(Answer::Allow {
        answers: Some(Answers::Arrays(parts)),
        ..
    }) = queue.answer_for(waiting.id()).unwrap()
    else {
        panic!("no array answer")
    };
    assert_eq!(parts["Name?"], ["A, B", "C", "me, too"]);
}

#[test]
fn should_keep_every_notice_across_coalesced_scans_and_deliver_it_once_per_window() {
    let (_runtime, queue) = queue();
    for _ in 0..8 {
        let mut waiting = queue.add(&entry("Bash")).unwrap();
        queue
            .set_judgment(
                waiting.id(),
                &Judgment {
                    state: JudgeState::ApprovedByJudge(GivenVerdict {
                        verdict: Verdict::Safe,
                        reason: String::new(),
                        summary: String::new(),
                    }),
                    at: 1,
                },
            )
            .unwrap();
        waiting.keep_judgment();
    }
    let center = CommandCenter::new(queue);
    let first = center.open_window().unwrap();
    let second = center.open_window().unwrap();
    for window in [&first, &second] {
        assert_eq!(window.receive(WAIT).unwrap().notices.len(), 8);
        window.submit(Command::Unmute).unwrap();
        assert_eq!(window.receive(WAIT).unwrap().notices, Vec::<String>::new());
    }
}

#[test]
fn should_reserve_result_space_until_received_and_drain_in_order_on_close() {
    let (_runtime, queue) = queue();
    let window = CommandCenter::new(queue.clone()).open_window().unwrap();
    window.receive(WAIT).unwrap();
    let mut accepted = Vec::new();
    for n in 0..100 {
        let command = if n % 2 == 0 {
            Command::Mute(Duration::from_secs(60))
        } else {
            Command::Unmute
        };
        match window.submit(command) {
            Ok(sequence) => accepted.push(sequence),
            Err(SubmitError::Full) => break,
            Err(SubmitError::Unavailable) => panic!("worker unavailable"),
        }
    }
    assert!((2..100).contains(&accepted.len()));
    assert_eq!(window.submit(Command::Unmute), Err(SubmitError::Full));
    let results = window.close(WAIT);
    assert_eq!(results.len(), accepted.len());
    for (result, sequence) in results.iter().zip(&accepted) {
        assert_eq!(result.sequence, *sequence);
        assert_eq!(result.outcome, Outcome::Recorded);
    }
    assert_eq!(queue.pings_muted_until().is_some(), accepted.len() % 2 == 1);
    assert!(!queue.has_open_list().unwrap());
}

#[test]
fn should_keep_the_previous_view_and_refuse_input_until_the_scan_recovers() {
    let (runtime, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    let window = CommandCenter::new(queue.clone()).open_window().unwrap();
    let initial = window.receive(WAIT).unwrap().snapshot.unwrap();
    let entries = runtime.path().join("approval-queue/entries");
    let paused = entries.with_file_name("paused");
    fs::rename(&entries, &paused).unwrap();
    let stale = window.receive(WAIT).unwrap().snapshot.unwrap();
    assert!(stale.stale);
    assert_eq!(stale.prompts, initial.prompts);
    assert!(
        stale
            .errors
            .iter()
            .any(|e| e.starts_with("Queue scan failed:"))
    );
    assert_eq!(
        window.submit(Command::Unmute),
        Err(SubmitError::Unavailable)
    );
    fs::rename(paused, entries).unwrap();
    let command = decision(&window, Decision::Decline);
    assert_eq!(result(&window, command), Outcome::Recorded);
    assert_eq!(
        queue.answer_for(waiting.id()).unwrap(),
        Some(Answer::Deny {
            message: Some("test".into())
        })
    );
}

#[test]
fn should_keep_a_damaged_live_entry_stale_and_refuse_a_different_execution_folder() {
    let (runtime, queue) = queue();
    let mut prompt = entry("Bash");
    prompt.folder = "/first".into();
    prompt.input.insert("command".into(), json!("pwd"));
    let waiting = queue.add(&prompt).unwrap();
    let window = CommandCenter::new(queue.clone()).open_window().unwrap();
    let initial = window.receive(WAIT).unwrap().snapshot.unwrap();
    let path = runtime
        .path()
        .join("approval-queue/entries")
        .join(format!("{}.json", waiting.id()));
    fs::write(&path, "{").unwrap();
    let update = window.receive(WAIT).unwrap();
    assert!(update.departures.is_empty());
    let stale = update.snapshot.unwrap();
    assert!(stale.stale);
    assert_eq!(stale.prompts, initial.prompts);
    prompt.folder = "/second".into();
    fs::write(&path, serde_json::to_vec(&prompt).unwrap()).unwrap();
    let fresh = window.receive(WAIT).unwrap().snapshot.unwrap();
    assert!(!fresh.stale);
    let approve = Command::Decide {
        target: initial.prompts[0].target.clone(),
        decision: Decision::ApproveOnce,
        message: None,
    };
    assert!(matches!(result(&window, approve), Outcome::Refused(_)));
    assert_eq!(queue.answer_for(waiting.id()).unwrap(), None);
}

#[test]
fn should_validate_messages_on_every_decision_and_omit_blank_text() {
    for decision in [
        Decision::ApproveOnce,
        Decision::Decline,
        Decision::Respond(vec![Selection {
            choices: vec![0],
            typed: None,
        }]),
    ] {
        let (_runtime, queue) = queue();
        let mut prompt = entry("Bash");
        if matches!(decision, Decision::Respond(_)) {
            prompt.tool = "AskUserQuestion".into();
            prompt.input.insert(
                "questions".into(),
                json!([{
                    "question":"Continue?", "multiSelect":false, "options":[{"label":"Yes"}]
                }]),
            );
        }
        let waiting = queue.add(&prompt).unwrap();
        let window = CommandCenter::new(queue.clone()).open_window().unwrap();
        let target = window
            .receive(WAIT)
            .unwrap()
            .snapshot
            .unwrap()
            .prompts
            .remove(0)
            .target;
        let send = |text| {
            result(
                &window,
                Command::Decide {
                    target: target.clone(),
                    decision: decision.clone(),
                    message: Some(text),
                },
            )
        };
        for invalid in [
            "note\nmore".into(),
            "x".repeat(crate::answer::MAX_MESSAGE_CHARS + 1),
        ] {
            assert!(matches!(send(invalid), Outcome::Refused(_)));
            assert_eq!(queue.answer_for(waiting.id()).unwrap(), None);
        }
        assert_eq!(send("  ".into()), Outcome::Recorded);
        assert!(matches!(
            queue.answer_for(waiting.id()).unwrap(),
            Some(Answer::Allow { message: None, .. } | Answer::Deny { message: None })
        ));
    }
}

#[test]
fn should_distinguish_a_missing_judgment_from_a_damaged_one_and_allow_a_fresh_manual_answer() {
    let (runtime, queue) = queue();
    let mut prompt = entry("Bash");
    prompt.judge = Some(Judgment {
        state: JudgeState::Waiting,
        at: 1,
    });
    let waiting = queue.add(&prompt).unwrap();
    let window = CommandCenter::new(queue.clone()).open_window().unwrap();
    let initial = window.receive(WAIT).unwrap().snapshot.unwrap();
    let first = &initial.prompts[0];
    assert_eq!(first.details.read_status, ReadStatus::Initial);
    assert!(!first.details.actions.decline);
    let side = runtime
        .path()
        .join("approval-queue/judgments")
        .join(waiting.id());
    fs::create_dir(side).unwrap();
    let manual = window.receive(WAIT).unwrap().snapshot.unwrap();
    assert!(!manual.stale);
    assert_eq!(
        manual.errors,
        [format!("Unreadable judgment: {}", waiting.id())]
    );
    let changed = &manual.prompts[0];
    assert_eq!(changed.details.read_status, ReadStatus::Degraded);
    assert_ne!(changed.target, first.target);
    assert!(changed.details.actions.can_approve(0));
    let fresh = Command::Decide {
        target: changed.target.clone(),
        decision: Decision::ApproveOnce,
        message: None,
    };
    assert_eq!(result(&window, fresh), Outcome::Recorded);
    assert_eq!(queue.answer_for(waiting.id()).unwrap(), Some(Answer::ALLOW));
}
