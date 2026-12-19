mod queue_folder_setup;

use std::{
    fs::{self, File},
    path::PathBuf,
    time::{Duration, SystemTime},
};

use approval_queue::{
    answer::Answer,
    entry::Entry,
    judge_lines::{GivenVerdict, Verdict},
    judge_state::{JudgeState, Judgment},
    queue_folder::AnswerExists,
};
use queue_folder_setup::{entries, entry, names, queue};
use tempfile::TempDir;

fn judged_entry() -> Entry {
    Entry {
        judge: Some(Judgment {
            state: JudgeState::Waiting,
            at: 1_795_000_000_000,
        }),
        ..entry("Bash")
    }
}

fn declined() -> Judgment {
    Judgment {
        state: JudgeState::DeclinedByJudge(GivenVerdict {
            verdict: Verdict::Dangerous,
            reason: "Not its folder".to_owned(),
            summary: String::new(),
        }),
        at: 1_795_000_012_500,
    }
}

fn judgments(runtime_folder: &TempDir) -> PathBuf {
    runtime_folder.path().join("approval-queue/judgments")
}

fn judge_states(queue: &approval_queue::queue_folder::QueueFolder) -> Vec<Option<JudgeState>> {
    queue
        .waiting()
        .unwrap()
        .into_iter()
        .map(|listed| listed.entry.judge.map(|judgment| judgment.state))
        .collect()
}

#[test]
fn should_create_the_folders_and_the_slot_files_of_the_judge() {
    let (runtime_folder, _queue) = queue();
    let root = runtime_folder.path().join("approval-queue");
    assert_eq!(names(&root.join("judge-slots")), ["0", "1"]);
    assert_eq!(names(&root.join("judgments")), Vec::<String>::new());
    assert_eq!(queue_folder_setup::mode(&root.join("judgments")), 0o700);
    assert_eq!(queue_folder_setup::mode(&root.join("judge-slots")), 0o700);
    assert_eq!(queue_folder_setup::mode(&root.join("judge-slots/0")), 0o600);
}

#[test]
fn should_keep_the_first_judge_state_in_the_entry_file() {
    let (runtime_folder, queue) = queue();
    let waiting = queue.add(&judged_entry()).unwrap();
    let stored: serde_json::Value = serde_json::from_slice(
        &fs::read(entries(&runtime_folder).join(format!("{}.json", waiting.id()))).unwrap(),
    )
    .unwrap();
    assert_eq!(
        stored["judge"],
        serde_json::json!({ "state": "waiting", "at": 1_795_000_000_000_u64 })
    );
    assert_eq!(judge_states(&queue), [Some(JudgeState::Waiting)]);
}

#[test]
fn should_read_the_judgment_file_before_the_field_of_the_entry() {
    let (_runtime_folder, queue) = queue();
    let judged = queue.add(&judged_entry()).unwrap();
    let old = queue.add(&entry("Bash")).unwrap();
    assert_eq!(judge_states(&queue), [Some(JudgeState::Waiting), None]);
    let later = Judgment {
        state: JudgeState::NotJudged,
        at: 1_795_000_003_000,
    };
    queue.set_judgment(judged.id(), &later).unwrap();
    assert_eq!(judge_states(&queue), [Some(JudgeState::NotJudged), None]);
    assert_eq!(queue.judgment_of(judged.id()), Some(later));
    assert_eq!(queue.judgment_of(old.id()), None);
    assert_eq!(queue.judgment_of("../x"), None);
    assert!(queue.set_judgment("../x", &declined()).is_err());
}

#[test]
fn should_read_a_judgment_file_of_another_form_as_not_judged() {
    let (runtime_folder, queue) = queue();
    let judged = queue.add(&judged_entry()).unwrap();
    for text in [
        r#"{"state":"later_state","at":1795000003000}"#,
        r#"{"state":"x"}"#,
        "",
    ] {
        fs::write(judgments(&runtime_folder).join(judged.id()), text).unwrap();
        assert_eq!(
            judge_states(&queue),
            [Some(JudgeState::NotJudged)],
            "{text}"
        );
        assert_eq!(
            queue
                .judgment_of(judged.id())
                .map(|judgment| judgment.state),
            Some(JudgeState::NotJudged)
        );
    }
}

#[test]
fn should_let_the_readers_of_the_notify_service_ignore_the_judge_field() {
    let (_runtime_folder, queue) = queue();
    let waiting = queue.add(&judged_entry()).unwrap();
    assert_eq!(queue.waiting_ids().unwrap(), [waiting.id().to_owned()]);
    assert_eq!(queue.tool_of(waiting.id()).as_deref(), Some("Bash"));
}

#[test]
fn should_read_an_entry_of_a_service_before_the_judge_as_none() {
    let stored = serde_json::to_string(&entry("Bash")).unwrap();
    assert!(!stored.contains("judge"));
    let read: Entry = serde_json::from_str(&stored).unwrap();
    assert_eq!(read.judge, None);
}

#[test]
fn should_remove_the_judgment_with_its_entry() {
    let (runtime_folder, queue) = queue();
    let waiting = queue.add(&judged_entry()).unwrap();
    queue.set_judgment(waiting.id(), &declined()).unwrap();
    drop(waiting);
    assert_eq!(names(&judgments(&runtime_folder)), Vec::<String>::new());
}

#[test]
fn should_keep_a_kept_judgment_for_10_seconds_after_its_entry_left() {
    let (runtime_folder, queue) = queue();
    let mut waiting = queue.add(&judged_entry()).unwrap();
    let id = waiting.id().to_owned();
    queue.set_judgment(&id, &declined()).unwrap();
    File::open(judgments(&runtime_folder).join(&id))
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(11))
        .unwrap();
    waiting.keep_judgment();
    drop(waiting);
    queue.remove_leftovers().unwrap();
    assert_eq!(names(&judgments(&runtime_folder)), [id.as_str()]);
    assert_eq!(queue.judgment_of(&id), Some(declined()));
    let file = File::options()
        .write(true)
        .open(judgments(&runtime_folder).join(&id))
        .unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(9))
        .unwrap();
    queue.remove_leftovers().unwrap();
    assert_eq!(names(&judgments(&runtime_folder)), [id]);
    file.set_modified(SystemTime::now() - Duration::from_secs(11))
        .unwrap();
    queue.remove_leftovers().unwrap();
    assert_eq!(names(&judgments(&runtime_folder)), Vec::<String>::new());
}

#[test]
fn should_keep_the_judgment_of_a_waiting_entry_at_the_leftover_removal() {
    let (runtime_folder, queue) = queue();
    let waiting = queue.add(&judged_entry()).unwrap();
    queue.set_judgment(waiting.id(), &declined()).unwrap();
    File::options()
        .write(true)
        .open(judgments(&runtime_folder).join(waiting.id()))
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(30))
        .unwrap();
    queue.remove_leftovers().unwrap();
    assert_eq!(
        names(&judgments(&runtime_folder)),
        [waiting.id().to_owned()]
    );
}

#[test]
fn should_report_an_existing_answer_with_a_typed_error() {
    let (_runtime_folder, queue) = queue();
    let waiting = queue.add(&judged_entry()).unwrap();
    queue.answer(waiting.id(), &Answer::ALLOW).unwrap();
    let error = queue
        .answer(waiting.id(), &Answer::Deny { message: None })
        .unwrap_err();
    assert_eq!(error.downcast_ref::<AnswerExists>(), Some(&AnswerExists));
    assert_eq!(error.to_string(), "Prompt has its answer");
    assert_eq!(queue.answer_for(waiting.id()).unwrap(), Some(Answer::ALLOW));
    let left = queue.answer("1-1", &Answer::ALLOW).unwrap_err();
    assert!(left.downcast_ref::<AnswerExists>().is_none());
}

#[test]
fn should_let_a_reader_ignore_a_field_of_the_entry_file_that_it_does_not_know() {
    let mut stored = serde_json::to_value(judged_entry()).unwrap();
    stored["field_of_a_later_service"] = serde_json::json!(1);
    let read: Entry = serde_json::from_value(stored).unwrap();
    assert_eq!(read, judged_entry());
}
