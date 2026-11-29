mod queue_folder_setup;

use std::{
    fs,
    os::unix::fs::MetadataExt,
    sync::{Barrier, Mutex},
    thread,
};

use approval_queue::judge_store::JUDGE_SLOTS;
use queue_folder_setup::{entry, queue};

fn slot_inodes(runtime_folder: &tempfile::TempDir) -> Vec<u64> {
    (0..JUDGE_SLOTS)
        .map(|slot| {
            fs::metadata(
                runtime_folder
                    .path()
                    .join(format!("approval-queue/judge-slots/{slot}")),
            )
            .unwrap()
            .ino()
        })
        .collect()
}

#[test]
fn should_give_at_most_two_slots_at_a_time() {
    let (_runtime_folder, queue) = queue();
    let first = queue.take_judge_slot().unwrap();
    let second = queue.take_judge_slot().unwrap();
    assert!(queue.take_judge_slot().is_none());
    drop(first);
    let third = queue.take_judge_slot();
    assert!(third.is_some());
    assert!(queue.take_judge_slot().is_none());
    drop(second);
    drop(third);
}

#[test]
fn should_give_two_of_three_racing_takers_a_slot() {
    let (_runtime_folder, queue) = queue();
    for _ in 0..20 {
        let barrier = Barrier::new(3);
        let taken = Mutex::new(Vec::new());
        thread::scope(|scope| {
            for _ in 0..3 {
                scope.spawn(|| {
                    barrier.wait();
                    let slot = queue.take_judge_slot();
                    taken.lock().unwrap().push(slot);
                });
            }
        });
        let taken = taken.into_inner().unwrap();
        assert_eq!(taken.iter().filter(|slot| slot.is_some()).count(), 2);
    }
}

#[test]
fn should_keep_each_slot_file_with_its_inode_after_the_leftover_removal() {
    let (runtime_folder, queue) = queue();
    let before = slot_inodes(&runtime_folder);
    let slot = queue.take_judge_slot().unwrap();
    queue.remove_leftovers().unwrap();
    queue.create().unwrap();
    let waiting = queue.add(&entry("Bash")).unwrap();
    drop(waiting);
    queue.remove_leftovers().unwrap();
    assert_eq!(slot_inodes(&runtime_folder), before);
    drop(slot);
    queue.remove_leftovers().unwrap();
    assert_eq!(slot_inodes(&runtime_folder), before);
}

#[test]
fn should_make_a_removed_slot_file_again_at_the_next_start() {
    let (runtime_folder, queue) = queue();
    let removed = runtime_folder.path().join("approval-queue/judge-slots/0");
    fs::remove_file(&removed).unwrap();
    let only = queue.take_judge_slot().unwrap();
    assert!(queue.take_judge_slot().is_none());
    queue.create().unwrap();
    assert!(removed.exists());
    assert!(queue.take_judge_slot().is_some());
    drop(only);
}
