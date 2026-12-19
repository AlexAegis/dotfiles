mod queue_folder_setup;

use std::{
    fs::{self, File},
    sync::Barrier,
    thread,
};

use approval_queue::{
    answer::Answer,
    judge_state::{JudgeState, Judgment},
    queue_folder::AnswerExists,
};
use queue_folder_setup::{answers, entries, entry, mode, names, queue};

#[test]
fn should_refuse_a_write_without_an_admission_lock() {
    let (runtime, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    let lock = runtime
        .path()
        .join("approval-queue/decisions")
        .join(waiting.id());
    if lock.exists() {
        assert_eq!(mode(&lock), 0o600);
        fs::remove_file(&lock).unwrap();
    }
    assert!(queue.answer(waiting.id(), &Answer::ALLOW).is_err());
    assert!(!lock.exists());
    assert_eq!(names(&answers(&runtime)), Vec::<String>::new());
}

#[test]
fn should_not_collect_an_admitted_entry_while_its_lock_is_displaced() {
    let (runtime, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    let id = waiting.id().to_owned();
    let path = runtime.path().join("approval-queue/decisions").join(&id);
    let saved = runtime.path().join("paused");
    let lock = File::open(&path).unwrap();
    lock.lock().unwrap();
    fs::rename(&path, &saved).unwrap();
    drop(waiting);
    assert_eq!(queue.waiting().unwrap(), []);
    let entry = entries(&runtime).join(format!("{id}.json"));
    assert!(entry.exists());
    fs::rename(saved, path).unwrap();
    drop(lock);
    queue.remove_leftovers().unwrap();
    assert!(!entry.exists());
}

#[test]
fn should_leave_side_files_to_the_actor_retiring_the_entry() {
    let (runtime, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    let id = waiting.id();
    let lock = File::open(runtime.path().join("approval-queue/decisions").join(id)).unwrap();
    queue.answer(id, &Answer::ALLOW).unwrap();
    queue.set_title(id, "Changing").unwrap();
    lock.lock().unwrap();
    fs::remove_file(entries(&runtime).join(format!("{id}.json"))).unwrap();
    queue.remove_leftovers().unwrap();
    let title = runtime.path().join("approval-queue/titles").join(id);
    let answer = answers(&runtime).join(format!("{id}.json"));
    assert!(title.exists() && answer.exists());
    drop(lock);
    queue.remove_leftovers().unwrap();
    assert!(!title.exists() && !answer.exists());
}

#[test]
fn should_refuse_to_publish_a_judgment_after_retirement() {
    let (runtime, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    let id = waiting.id().to_owned();
    drop(waiting);
    let judgment = Judgment {
        state: JudgeState::NotJudged,
        at: 1,
    };
    assert!(queue.set_judgment(&id, &judgment).is_err());
    assert_eq!(queue.judgment_of(&id), None);
    assert_eq!(
        names(&runtime.path().join("approval-queue/decisions")),
        Vec::<String>::new()
    );
}

#[test]
fn should_leave_a_busy_retirement_for_the_next_scan() {
    let (runtime, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    let id = waiting.id().to_owned();
    let path = runtime.path().join("approval-queue/decisions").join(&id);
    queue.answer(&id, &Answer::ALLOW).unwrap();
    let lock = File::open(&path).unwrap();
    lock.lock().unwrap();
    drop(waiting);
    assert_eq!(queue.waiting_ids().unwrap(), Vec::<String>::new());
    assert_eq!(names(&entries(&runtime)), [format!("{id}.json")]);
    assert_eq!(names(&answers(&runtime)), [format!("{id}.json")]);
    drop(lock);
    assert!(queue.answer(&id, &Answer::ALLOW).is_err());
    assert_eq!(queue.waiting().unwrap(), []);
    assert!(!path.exists());
    assert_eq!(names(&entries(&runtime)), Vec::<String>::new());
    assert_eq!(names(&answers(&runtime)), Vec::<String>::new());
}

#[test]
fn should_link_only_the_winners_content_between_windows_in_one_process() {
    let (_runtime, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    let start = Barrier::new(8);
    let results = thread::scope(|scope| {
        let handles: Vec<_> = (0..8)
            .map(|i| {
                let queue = &queue;
                let start = &start;
                let id = waiting.id();
                scope.spawn(move || {
                    let answer = Answer::Deny {
                        message: Some(format!("writer {i}")),
                    };
                    start.wait();
                    match queue.answer(id, &answer) {
                        Ok(()) => Some(answer),
                        Err(error) => {
                            assert!(
                                error.is::<AnswerExists>() || error.to_string() == "Prompt busy",
                                "{error:#}"
                            );
                            None
                        }
                    }
                })
            })
            .collect();
        handles
            .into_iter()
            .filter_map(|handle| handle.join().unwrap())
            .collect::<Vec<_>>()
    });
    assert_eq!(results, [queue.answer_for(waiting.id()).unwrap().unwrap()]);
}

#[test]
fn should_continue_leftover_cleanup_after_one_unreadable_judgment() {
    use std::os::unix::fs::PermissionsExt;

    let (runtime, queue) = queue();
    let base = runtime.path().join("approval-queue");
    let first_id = "100-1-2";
    let blocked_answer_id = "101-1-2";
    let second_id = "102-1-2";
    for id in [first_id, blocked_answer_id, second_id] {
        fs::write(entries(&runtime).join(format!("{id}.json")), "{}").unwrap();
        fs::write(base.join("decisions").join(id), "").unwrap();
    }
    fs::write(answers(&runtime).join(format!("{first_id}.json")), "{}").unwrap();
    fs::create_dir(answers(&runtime).join(format!("{blocked_answer_id}.json"))).unwrap();
    fs::write(answers(&runtime).join(format!("{second_id}.json")), "{}").unwrap();
    let bad_judgment = base.join("judgments").join(first_id);
    fs::write(&bad_judgment, "{}").unwrap();
    fs::set_permissions(&bad_judgment, fs::Permissions::from_mode(0o000)).unwrap();
    let result = queue.remove_leftovers();
    fs::set_permissions(&bad_judgment, fs::Permissions::from_mode(0o600)).unwrap();
    assert!(result.is_err());
    for id in [first_id, second_id] {
        assert!(!entries(&runtime).join(format!("{id}.json")).exists());
        assert!(!answers(&runtime).join(format!("{id}.json")).exists());
        assert!(!base.join("decisions").join(id).exists());
    }
    assert!(
        !entries(&runtime)
            .join(format!("{blocked_answer_id}.json"))
            .exists()
    );
    assert!(base.join("decisions").join(blocked_answer_id).exists());
}
