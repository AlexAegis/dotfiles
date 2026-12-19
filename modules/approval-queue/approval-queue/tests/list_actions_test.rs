mod window_setup;

use std::{
    fs,
    time::{Duration, Instant, SystemTime},
};

use approval_queue::{
    action::{Action, Response},
    answer::Answer,
    entry::Entry,
    list_state::ListState,
    queue_folder::QueueFolder,
};
use serde_json::Map;
use tempfile::TempDir;
use window_setup::deliver;

fn entry() -> Entry {
    Entry {
        received: 1_795_000_000,
        user: "agent".to_owned(),
        user_is_verified: false,
        host: "claude-code".to_owned(),
        session: "0a1b".to_owned(),
        folder: "/home/agent/git/pont".to_owned(),
        mode: "auto".to_owned(),
        tool: "Bash".to_owned(),
        title: None,
        title_pending: false,
        answer_format: approval_queue::request::AnswerFormat::Joined,
        input: Map::new(),
        reason: None,
        list_only: false,
        judge: None,
    }
}

fn queue() -> (TempDir, QueueFolder) {
    let runtime_folder = TempDir::new().unwrap();
    let queue = QueueFolder::in_runtime_folder(runtime_folder.path());
    queue.create().unwrap();
    (runtime_folder, queue)
}

#[test]
fn should_mute_the_pings_from_now_and_show_the_mute() {
    let (_runtime_folder, queue) = queue();
    let mut state = ListState::default();
    let before = SystemTime::now();
    let quits = deliver(
        Action::MutePings(Duration::from_mins(10)),
        &queue,
        &mut state,
    );
    assert!(!quits);
    let until = queue.pings_muted_until().unwrap();
    assert!(until >= before + Duration::from_secs(599));
    assert!(until <= SystemTime::now() + Duration::from_mins(10));
    assert_eq!(state.pings_muted_until(), Some(until));
    assert_eq!(state.notice(), None);
}

#[test]
fn should_end_the_mute() {
    let (_runtime_folder, queue) = queue();
    let mut state = ListState::default();
    deliver(
        Action::MutePings(Duration::from_hours(1)),
        &queue,
        &mut state,
    );
    assert!(!deliver(Action::UnmutePings, &queue, &mut state));
    assert_eq!(queue.pings_muted_until(), None);
    assert_eq!(state.pings_muted_until(), None);
}

#[test]
fn should_show_a_mute_that_the_queue_cannot_store_as_a_notice() {
    let (runtime_folder, queue) = queue();
    let mute = runtime_folder
        .path()
        .join("approval-queue/pings-muted-until");
    fs::create_dir(&mute).unwrap();
    let mut state = ListState::default();
    let quits = deliver(
        Action::MutePings(Duration::from_mins(10)),
        &queue,
        &mut state,
    );
    assert!(!quits);
    assert!(state.notice().unwrap().starts_with("Mute "));
    assert_eq!(state.pings_muted_until(), None);
    let mut names: Vec<_> = fs::read_dir(runtime_folder.path().join("approval-queue"))
        .unwrap()
        .map(|item| item.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "answers",
            "decisions",
            "entries",
            "judge-slots",
            "judgments",
            "lists",
            "notifications",
            "notifications.lock",
            "pings-muted-until",
            "sessions",
            "title-calls",
            "titles"
        ]
    );
}

#[test]
fn should_store_the_answer_of_the_owner() {
    let (_runtime_folder, queue) = queue();
    let waiting = queue.add(&entry()).unwrap();
    let mut state = ListState::default();
    let target = queue
        .waiting()
        .unwrap()
        .remove(0)
        .prompt(command_center_api::ReadStatus::Initial)
        .unwrap()
        .target;
    let quits = deliver(
        Action::Answer {
            target,
            answer: Response::ALLOW,
        },
        &queue,
        &mut state,
    );
    assert!(!quits);
    assert_eq!(queue.answer_for(waiting.id()).unwrap(), Some(Answer::ALLOW));
}

#[test]
fn should_show_a_refused_answer_as_a_notice() {
    let (_runtime_folder, queue) = queue();
    let mut state = ListState::default();
    state.refresh(Vec::new(), Instant::now());
    deliver(
        Action::Answer {
            target: command_center_api::Target::new("1-1".into(), vec![]),
            answer: Response::ALLOW,
        },
        &queue,
        &mut state,
    );
    assert_eq!(state.notice(), Some("Prompt changed"));
}

#[test]
fn should_quit_the_list() {
    let (_runtime_folder, queue) = queue();
    assert!(deliver(Action::Quit, &queue, &mut ListState::default(),));
}

#[test]
fn should_show_an_unmute_that_fails_as_a_notice() {
    let (runtime_folder, queue) = queue();
    let mute = runtime_folder
        .path()
        .join("approval-queue/pings-muted-until");
    fs::create_dir(&mute).unwrap();
    let mut state = ListState::default();
    assert!(!deliver(Action::UnmutePings, &queue, &mut state));
    assert!(state.notice().unwrap().starts_with("Mute "));
}

#[test]
fn should_track_pending_commands_until_completed() {
    use approval_queue::list_actions::Delivery;
    use command_center_backend::CommandCenter;

    let (_runtime_folder, queue) = queue();
    let window = CommandCenter::new(queue).open_window().unwrap();
    let _ = window.receive(Duration::from_secs(2));
    let mut state = ListState::default();
    let mut delivery = Delivery::default();
    assert!(!delivery.has_pending());
    assert!(!delivery.submit(
        Action::MutePings(Duration::from_mins(5)),
        window.as_ref(),
        &mut state
    ));
    assert!(delivery.has_pending());
    let mut completed = false;
    for _ in 0..10 {
        if let Some(update) = window.receive(Duration::from_secs(2))
            && !update.results.is_empty()
        {
            delivery.complete(&mut state, update.results);
            completed = true;
            break;
        }
    }
    assert!(completed);
    assert!(!delivery.has_pending());
    assert_eq!(window.close(Duration::from_secs(2)), []);
}
