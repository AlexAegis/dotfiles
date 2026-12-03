mod queue_folder_setup;

use std::{
    fs::{self, File},
    time::{Duration, SystemTime},
};

use approval_queue::answer::Answer;
use queue_folder_setup::{answers, entry, names, queue};

#[test]
fn should_remove_only_the_answers_whose_entry_left() {
    let (runtime_folder, queue) = queue();
    let stays = queue.add(&entry("Bash")).unwrap();
    let leaves = queue.add(&entry("Write")).unwrap();
    queue.answer(stays.id(), &Answer::ALLOW).unwrap();
    queue.answer(leaves.id(), &Answer::ALLOW).unwrap();
    drop(leaves);
    queue.remove_leftovers().unwrap();
    assert_eq!(
        names(&answers(&runtime_folder)),
        [format!("{}.json", stays.id())]
    );
}

#[test]
fn should_keep_a_new_temporary_answer_and_remove_an_old_one() {
    let (runtime_folder, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    let new = format!(".{}.41.tmp", waiting.id());
    let old = format!(".{}.42.tmp", waiting.id());
    fs::write(answers(&runtime_folder).join(&new), "").unwrap();
    fs::write(answers(&runtime_folder).join(&old), "").unwrap();
    File::options()
        .write(true)
        .open(answers(&runtime_folder).join(&old))
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(61))
        .unwrap();
    queue.remove_leftovers().unwrap();
    assert_eq!(names(&answers(&runtime_folder)), [new]);
}

#[test]
fn should_list_an_entry_with_its_pending_title_call_and_remove_the_mark_with_the_entry() {
    let (runtime_folder, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    let other = queue.add(&entry("Bash")).unwrap();
    let pending = |queue: &approval_queue::queue_folder::QueueFolder| -> Vec<bool> {
        queue
            .waiting()
            .unwrap()
            .into_iter()
            .map(|listed| listed.entry.title_pending)
            .collect()
    };
    assert_eq!(pending(&queue), [false, false]);
    queue.set_title_pending(waiting.id(), true).unwrap();
    assert!(queue.set_title_pending("../x", true).is_err());
    let folder = runtime_folder.path().join("approval-queue/title-calls");
    fs::write(folder.join(other.id()), "failed").unwrap();
    assert_eq!(pending(&queue), [true, false]);
    queue.set_title_pending(waiting.id(), false).unwrap();
    queue.set_title_pending(waiting.id(), false).unwrap();
    assert_eq!(pending(&queue), [false, false]);
    queue.set_title_pending(waiting.id(), true).unwrap();
    let id = waiting.id().to_owned();
    drop(waiting);
    assert!(!folder.join(&id).exists());
    fs::write(folder.join(&id), "pending").unwrap();
    queue.remove_leftovers().unwrap();
    assert!(!folder.join(&id).exists());
    assert!(folder.join(other.id()).exists());
}

#[test]
fn should_create_no_risk_folder_and_remove_the_risks_that_an_older_service_left() {
    let (runtime_folder, queue) = queue();
    let folder = runtime_folder.path().join("approval-queue/risks");
    assert!(!folder.exists());
    queue.remove_leftovers().unwrap();
    let waiting = queue.add(&entry("Bash")).unwrap();
    fs::create_dir(&folder).unwrap();
    fs::write(folder.join(waiting.id()), "ok").unwrap();
    fs::write(folder.join("1-1"), "dangerous").unwrap();
    queue.remove_leftovers().unwrap();
    assert_eq!(names(&folder), [waiting.id().to_owned()]);
    drop(waiting);
    queue.remove_leftovers().unwrap();
    assert_eq!(names(&folder), Vec::<String>::new());
}

#[test]
fn should_list_an_entry_with_its_later_title_and_remove_the_title_with_the_entry() {
    let (runtime_folder, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    let other = queue.add(&entry("Bash")).unwrap();
    queue.set_title(waiting.id(), "First").unwrap();
    queue.set_title(waiting.id(), "Push one commit").unwrap();
    assert!(queue.set_title(waiting.id(), "").is_err());
    assert!(queue.set_title(waiting.id(), "a\nb").is_err());
    assert!(queue.set_title("../x", "x").is_err());
    let titles: Vec<Option<String>> = queue
        .waiting()
        .unwrap()
        .into_iter()
        .map(|listed| listed.entry.title)
        .collect();
    assert_eq!(titles, [Some("Push one commit".to_owned()), None]);
    let folder = runtime_folder.path().join("approval-queue/titles");
    let id = waiting.id().to_owned();
    fs::write(folder.join(other.id()), "a\nb").unwrap();
    assert_eq!(queue.waiting().unwrap()[1].entry.title, None);
    drop(waiting);
    assert!(!folder.join(&id).exists());
    fs::write(folder.join(&id), "left").unwrap();
    queue.remove_leftovers().unwrap();
    assert!(!folder.join(&id).exists());
    assert!(folder.join(other.id()).exists());
}
