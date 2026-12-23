use std::thread::{self, ScopedJoinHandle};

use super::*;
use crate::judge_state::{JudgeState, Judgment};

fn queue_with_a_prompt() -> (tempfile::TempDir, QueueFolder, WaitingEntry) {
    let runtime = tempfile::tempdir().unwrap();
    let queue = QueueFolder::in_runtime_folder(runtime.path());
    queue.create().unwrap();
    let waiting = queue.add(&Entry::default()).unwrap();
    (runtime, queue, waiting)
}

fn take_lock(path: &Path) -> File {
    let held = File::open(path).unwrap();
    held.lock().unwrap();
    held
}

fn blocked_actors(lock: &Path) -> usize {
    let inode = format!(":{} ", fs::metadata(lock).unwrap().ino());
    let locks = fs::read_to_string("/proc/locks").unwrap();
    let mut possibly_repeated_listings = locks
        .lines()
        .filter(|line| line.contains("-> FLOCK") && line.contains(&inode))
        .filter_map(|line| line.split_once(':'))
        .map(|(listing, _)| listing);
    possibly_repeated_listings.next().map_or(0, |first| {
        1 + possibly_repeated_listings
            .take_while(|listing| *listing == first)
            .count()
    })
}

fn wait_for_blocked_actors(lock: &Path, count: usize, stopped: impl Fn() -> bool) {
    while blocked_actors(lock) < count {
        assert!(!stopped(), "the actor did not wait for the lock");
        thread::yield_now();
    }
}

fn finish_without_the_lock<T>(
    lock: &Path,
    other_blocked_actors: usize,
    scan: ScopedJoinHandle<T>,
) -> T {
    while !scan.is_finished() {
        assert!(
            blocked_actors(lock) <= other_blocked_actors,
            "the scan waited for the lock"
        );
        thread::yield_now();
    }
    scan.join().unwrap()
}

#[test]
fn should_refuse_a_delayed_writer_if_either_file_changed_during_validation() {
    for replace_lock in [false, true] {
        let (runtime, queue, waiting) = queue_with_a_prompt();
        let id = waiting.id();
        let path = if replace_lock {
            queue.decisions.join(id)
        } else {
            queue.entry_path(id)
        };
        let result = queue.decide(
            id,
            |_| Ok(Answer::ALLOW),
            |_| {
                fs::rename(&path, runtime.path().join("previous"))?;
                fs::write(&path, [])?;
                Ok(())
            },
        );
        assert!(result.is_err());
        assert!(!queue.answer_path(id).exists());
    }
}

#[test]
fn should_refuse_a_delayed_writer_if_the_service_stopped_during_validation() {
    let (_runtime, queue, waiting) = queue_with_a_prompt();
    let id = waiting.id();
    let result = queue.decide(
        id,
        |_| Ok(Answer::ALLOW),
        |_| Ok(waiting.lifetime.unlock()?),
    );
    assert!(result.is_err());
    assert!(queue.entry_path(id).exists());
    assert!(!queue.answer_path(id).exists());
}

#[test]
fn should_list_a_live_prompt_while_its_lock_is_taken() {
    let (_runtime, queue, waiting) = queue_with_a_prompt();
    let lock = queue.decisions.join(waiting.id());
    thread::scope(|scope| {
        let _held = take_lock(&lock);
        let listed = finish_without_the_lock(&lock, 0, scope.spawn(|| queue.waiting_ids()));
        assert_eq!(listed.unwrap(), [waiting.id()]);
    });
}

#[test]
fn should_make_each_actor_wait_until_a_paused_writer_releases_the_lock() {
    let (_runtime, queue, waiting) = queue_with_a_prompt();
    let id = waiting.id().to_owned();
    let lock = queue.decisions.join(&id);
    let verdict = Judgment {
        state: JudgeState::NotJudged,
        at: 1,
    };
    thread::scope(|scope| {
        let mut late_answer = None;
        let first_answer = queue.decide(
            &id,
            |_| {
                let publisher = scope.spawn(|| queue.set_judgment(&id, &verdict));
                let retirement = scope.spawn(|| drop(waiting));
                let writer = scope.spawn(|| queue.answer(&id, &Answer::Deny { message: None }));
                wait_for_blocked_actors(&lock, 3, || {
                    publisher.is_finished() || retirement.is_finished() || writer.is_finished()
                });
                late_answer = Some(writer);
                finish_without_the_lock(&lock, 3, scope.spawn(|| queue.remove_leftovers()))?;
                assert!(queue.entry_path(&id).exists());
                assert!(lock.exists());
                Ok(Answer::ALLOW)
            },
            |_| Ok(()),
        );
        assert!(first_answer.is_ok());
        assert!(late_answer.unwrap().join().unwrap().is_err());
    });
    assert!(!queue.answer_path(&id).exists());
    assert!(!queue.entry_path(&id).exists());
    assert!(!lock.exists());
}

#[test]
fn should_record_the_answer_of_a_waiting_writer_when_the_lock_is_released() {
    let (_runtime, queue, waiting) = queue_with_a_prompt();
    let lock = queue.decisions.join(waiting.id());
    thread::scope(|scope| {
        let held = take_lock(&lock);
        let writer = scope.spawn(|| queue.answer(waiting.id(), &Answer::ALLOW));
        wait_for_blocked_actors(&lock, 1, || writer.is_finished());
        assert!(!queue.answer_path(waiting.id()).exists());
        held.unlock().unwrap();
        writer.join().unwrap().unwrap();
    });
    assert!(queue.answer_path(waiting.id()).exists());
}

#[test]
fn should_retire_a_prompt_when_the_lock_is_released() {
    let (_runtime, queue, waiting) = queue_with_a_prompt();
    let entry = queue.entry_path(waiting.id());
    let lock = queue.decisions.join(waiting.id());
    thread::scope(|scope| {
        let held = take_lock(&lock);
        let retirement = scope.spawn(|| drop(waiting));
        wait_for_blocked_actors(&lock, 1, || retirement.is_finished());
        assert!(entry.exists());
        held.unlock().unwrap();
        retirement.join().unwrap();
    });
    assert!(!entry.exists());
    assert!(!lock.exists());
}

#[test]
fn should_skip_the_prompt_of_a_stopped_service_until_its_lock_is_free() {
    let (_runtime, queue, waiting) = queue_with_a_prompt();
    let id = waiting.id().to_owned();
    let lock = queue.decisions.join(&id);
    queue.answer(&id, &Answer::ALLOW).unwrap();
    waiting.lifetime.unlock().unwrap();
    thread::scope(|scope| {
        let held = take_lock(&lock);
        let listed = finish_without_the_lock(&lock, 0, scope.spawn(|| queue.waiting_ids()));
        assert_eq!(listed.unwrap(), Vec::<String>::new());
        assert!(queue.entry_path(&id).exists());
        assert!(queue.answer_path(&id).exists());
        held.unlock().unwrap();
    });
    assert_eq!(queue.waiting_ids().unwrap(), Vec::<String>::new());
    assert!(!queue.entry_path(&id).exists());
    assert!(!queue.answer_path(&id).exists());
    assert!(!lock.exists());
}

#[test]
fn should_leave_side_files_to_the_actor_retiring_the_entry() {
    let (_runtime, queue, waiting) = queue_with_a_prompt();
    let id = waiting.id();
    let lock = queue.decisions.join(id);
    let title = queue.titles.path_of(id);
    let answer = queue.answer_path(id);
    queue.answer(id, &Answer::ALLOW).unwrap();
    queue.set_title(id, "Changing").unwrap();
    thread::scope(|scope| {
        let held = take_lock(&lock);
        fs::remove_file(queue.entry_path(id)).unwrap();
        finish_without_the_lock(&lock, 0, scope.spawn(|| queue.remove_leftovers())).unwrap();
        assert!(title.exists() && answer.exists());
        held.unlock().unwrap();
    });
    queue.remove_leftovers().unwrap();
    assert!(!title.exists() && !answer.exists());
}
