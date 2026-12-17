mod question_setup;
mod queue_folder_setup;

use std::{
    fs::{self, File},
    time::{Duration, SystemTime},
};

use approval_queue::{
    answer::{Answer, Answers},
    queue_folder,
};
use queue_folder_setup::{answers, entries, entry, lists, mode, names, queue};

#[test]
fn should_list_a_waiting_entry_with_its_id() {
    let (_runtime_folder, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    let listed = queue.waiting().unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, waiting.id());
    assert_eq!(listed[0].entry, entry("Bash"));
}

#[test]
fn should_list_the_oldest_entry_first() {
    let (_runtime_folder, queue) = queue();
    let _first = queue.add(&entry("Bash")).unwrap();
    let _second = queue.add(&entry("Write")).unwrap();
    let _third = queue.add(&entry("Edit")).unwrap();
    let tools: Vec<String> = queue
        .waiting()
        .unwrap()
        .into_iter()
        .map(|listed| listed.entry.tool)
        .collect();
    assert_eq!(tools, ["Bash", "Write", "Edit"]);
}

#[test]
fn should_remove_the_entry_when_its_process_drops_it() {
    let (runtime_folder, queue) = queue();
    drop(queue.add(&entry("Bash")).unwrap());
    assert_eq!(queue.waiting().unwrap(), []);
    assert_eq!(names(&entries(&runtime_folder)), [] as [&str; 0]);
}

#[test]
fn should_hand_an_answer_to_the_service_and_remove_it_with_its_entry() {
    let (runtime_folder, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    assert_eq!(queue.answer_for(waiting.id()).unwrap(), None);
    let denial = Answer::Deny {
        message: Some("Use a branch".to_owned()),
    };
    queue.answer(waiting.id(), &denial).unwrap();
    assert_eq!(
        mode(&answers(&runtime_folder).join(format!("{}.json", waiting.id()))),
        0o600
    );
    assert_eq!(queue.answer_for(waiting.id()).unwrap(), Some(denial));
    drop(waiting);
    assert_eq!(names(&answers(&runtime_folder)), [] as [&str; 0]);
    assert_eq!(names(&entries(&runtime_folder)), [] as [&str; 0]);
}

#[test]
fn should_refuse_an_answer_after_the_service_read_one() {
    let (_runtime_folder, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    let denial = Answer::Deny { message: None };
    queue.answer(waiting.id(), &denial).unwrap();
    assert_eq!(queue.answer_for(waiting.id()).unwrap(), Some(denial));
    assert_eq!(
        queue
            .answer(waiting.id(), &Answer::ALLOW)
            .unwrap_err()
            .to_string(),
        "Prompt has its answer"
    );
}

#[test]
fn should_refuse_a_second_answer_and_keep_the_first() {
    let (runtime_folder, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    queue.answer(waiting.id(), &Answer::ALLOW).unwrap();
    assert_eq!(
        queue
            .answer(waiting.id(), &Answer::Deny { message: None })
            .unwrap_err()
            .to_string(),
        "Prompt has its answer"
    );
    assert_eq!(
        names(&answers(&runtime_folder)),
        [format!("{}.json", waiting.id())]
    );
    assert_eq!(queue.answer_for(waiting.id()).unwrap(), Some(Answer::ALLOW));
}

#[test]
fn should_refuse_an_answer_for_an_entry_that_left() {
    let (runtime_folder, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    let id = waiting.id().to_owned();
    drop(waiting);
    assert_eq!(
        queue.answer(&id, &Answer::ALLOW).unwrap_err().to_string(),
        "Prompt left the queue"
    );
    assert_eq!(names(&answers(&runtime_folder)), [] as [&str; 0]);
}

#[test]
fn should_report_an_unreadable_entries_folder_when_answering() {
    let (runtime_folder, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    let folder = entries(&runtime_folder);
    fs::rename(&folder, folder.with_file_name("saved")).unwrap();
    File::create(&folder).unwrap();
    let error = queue.answer(waiting.id(), &Answer::ALLOW).unwrap_err();
    assert_eq!(error.to_string(), "Cannot open prompt");
    assert_eq!(
        error.downcast_ref::<std::io::Error>().unwrap().kind(),
        std::io::ErrorKind::NotADirectory
    );
    assert_eq!(names(&answers(&runtime_folder)), [] as [&str; 0]);
}

#[test]
fn should_refuse_an_answer_for_an_id_of_another_form() {
    let (runtime_folder, queue) = queue();
    fs::write(
        runtime_folder.path().join("approval-queue/outside.json"),
        "{}",
    )
    .unwrap();
    for id in ["", "../outside", "a", "1/2"] {
        assert_eq!(
            queue.answer(id, &Answer::ALLOW).unwrap_err().to_string(),
            format!("Entry ID {id:?} has another form")
        );
    }
    assert_eq!(names(&answers(&runtime_folder)), [] as [&str; 0]);
}

#[test]
fn should_refuse_a_message_that_does_not_fit_one_line() {
    let (_runtime_folder, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    for (message, reason) in [
        (
            "two\nlines".to_owned(),
            "Message contains a control character",
        ),
        ("a".repeat(501), "Message longer than 500 characters"),
    ] {
        let denial = Answer::Deny {
            message: Some(message),
        };
        assert_eq!(
            queue.answer(waiting.id(), &denial).unwrap_err().to_string(),
            reason
        );
    }
    let longest = Answer::Deny {
        message: Some("a".repeat(500)),
    };
    queue.answer(waiting.id(), &longest).unwrap();
}

#[test]
fn should_refuse_an_answer_file_of_another_form() {
    let (runtime_folder, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    let path = answers(&runtime_folder).join(format!("{}.json", waiting.id()));
    for (content, reason) in [
        ("yes", "Answer has another form"),
        (r#"{"behavior":"ask"}"#, "Answer has another form"),
        (r#"{"behavior":"deny","more":1}"#, "Answer has another form"),
        (
            r#"{"behavior":"deny","message":"two\nlines"}"#,
            "Message contains a control character",
        ),
    ] {
        fs::write(&path, content).unwrap();
        assert_eq!(
            queue.answer_for(waiting.id()).unwrap_err().to_string(),
            reason,
            "{content}"
        );
    }
    drop(waiting);
    assert!(!path.exists());
}

#[test]
fn should_see_an_open_list_until_it_closes() {
    let (runtime_folder, queue) = queue();
    assert!(!queue.has_open_list().unwrap());
    let first = queue.open_list().unwrap();
    let second = queue.open_list().unwrap();
    assert_eq!(mode(&lists(&runtime_folder)), 0o700);
    assert_eq!(names(&lists(&runtime_folder)).len(), 2);
    assert!(queue.has_open_list().unwrap());
    drop(first);
    assert!(queue.has_open_list().unwrap());
    drop(second);
    assert!(!queue.has_open_list().unwrap());
    assert_eq!(names(&lists(&runtime_folder)), [] as [&str; 0]);
}

#[test]
fn should_keep_the_entries_apart_from_the_marks_of_the_lists() {
    let (_runtime_folder, queue) = queue();
    let _open_list = queue.open_list().unwrap();
    assert_eq!(queue.waiting().unwrap(), []);
    let _waiting = queue.add(&entry("Bash")).unwrap();
    assert_eq!(queue.waiting().unwrap().len(), 1);
    assert!(queue.has_open_list().unwrap());
}

#[test]
fn should_list_the_ids_of_the_waiting_entries_without_their_content() {
    let (runtime_folder, queue) = queue();
    let first = queue.add(&entry("Bash")).unwrap();
    let second = queue.add(&entry("Write")).unwrap();
    for path in fs::read_dir(entries(&runtime_folder)).unwrap() {
        fs::write(path.unwrap().path(), "[").unwrap();
    }
    File::create(entries(&runtime_folder).join("00000000000000000001-1.json")).unwrap();
    assert_eq!(
        queue.waiting_ids().unwrap(),
        vec![first.id().to_owned(), second.id().to_owned()]
    );
    assert_eq!(fs::read_dir(entries(&runtime_folder)).unwrap().count(), 2);
}

#[test]
fn should_store_the_time_until_which_the_pings_are_muted() {
    let (_runtime_folder, queue) = queue();
    assert_eq!(queue.pings_muted_until(), None);
    let until = SystemTime::UNIX_EPOCH + Duration::from_secs(1_795_000_600);
    queue.mute_pings_until(until).unwrap();
    assert_eq!(queue.pings_muted_until(), Some(until));
    let later = until + Duration::from_mins(50);
    queue.mute_pings_until(later).unwrap();
    assert_eq!(queue.pings_muted_until(), Some(later));
    queue.unmute_pings().unwrap();
    assert_eq!(queue.pings_muted_until(), None);
    queue.unmute_pings().unwrap();
}

#[test]
fn should_read_a_mute_file_without_a_count_of_seconds_as_no_mute() {
    let (runtime_folder, queue) = queue();
    let path = runtime_folder
        .path()
        .join("approval-queue/pings-muted-until");
    for content in ["", "soon", "-5", "1e9", "99999999999999999999999999"] {
        fs::write(&path, content).unwrap();
        assert_eq!(queue.pings_muted_until(), None, "{content}");
    }
    fs::write(&path, format!("{}", u64::MAX)).unwrap();
    assert_eq!(queue.pings_muted_until(), None);
}

#[test]
fn should_read_the_tool_of_a_waiting_entry() {
    let (_runtime_folder, queue) = queue();
    let waiting = queue.add(&entry("AskUserQuestion")).unwrap();
    assert_eq!(
        queue.tool_of(waiting.id()),
        Some("AskUserQuestion".to_owned())
    );
}

#[test]
fn should_read_no_tool_for_an_entry_that_left_or_has_another_form_and_for_no_id() {
    let (runtime_folder, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    let id = waiting.id().to_owned();
    fs::write(entries(&runtime_folder).join(format!("{id}.json")), "[").unwrap();
    assert_eq!(queue.tool_of(&id), None);
    drop(waiting);
    assert_eq!(queue.tool_of(&id), None);
    fs::write(
        runtime_folder.path().join("approval-queue/x.json"),
        r#"{"tool":"Bash"}"#,
    )
    .unwrap();
    assert_eq!(queue.tool_of("../x"), None);
}

#[test]
fn should_count_a_part_of_a_minute_of_a_mute_as_a_whole_minute() {
    let now = SystemTime::now();
    let minutes = |millis| queue_folder::muted_minutes(now + Duration::from_millis(millis), now);
    assert_eq!(minutes(0), None);
    assert_eq!(minutes(1), Some(1));
    assert_eq!(minutes(60_000), Some(1));
    assert_eq!(minutes(60_001), Some(2));
    assert_eq!(minutes(600_000), Some(10));
    assert_eq!(
        queue_folder::muted_minutes(now - Duration::from_secs(1), now),
        None
    );
}

#[test]
fn should_store_the_answers_to_the_questions_of_a_prompt() {
    let (_runtime_folder, queue) = queue();
    let prompt = question_setup::asked(&[question_setup::question("Why?", &["a", "b"], true)]);
    let waiting = queue.add(&prompt).unwrap();
    let answers = [("Why?".to_owned(), "a, b".to_owned())]
        .into_iter()
        .collect();
    let answer = Answer::Allow {
        answers: Some(Answers::Joined(answers)),
        message: Some("b".to_owned()),
    };
    queue.answer(waiting.id(), &answer).unwrap();
    assert_eq!(queue.answer_for(waiting.id()).unwrap(), Some(answer));
    let (_runtime_folder, queue) = self::queue();
    let waiting = queue.add(&prompt).unwrap();
    let empty = Answer::Allow {
        answers: Some(Answers::Joined(
            [("Why?".to_owned(), String::new())].into_iter().collect(),
        )),
        message: None,
    };
    assert!(queue.answer(waiting.id(), &empty).is_err());
    assert_eq!(queue.answer_for(waiting.id()).unwrap(), None);
}
