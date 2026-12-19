#![allow(
    dead_code,
    reason = "each test file of the list state uses a part of the helpers"
)]

use std::time::{Duration, Instant};

use approval_queue::{
    action::Action, action::Response as Answer, entry::Entry, key::Key, list_state::ListState,
    listed_entry::ListedEntry,
};
use serde_json::Map;

pub fn listed(id: &str) -> ListedEntry {
    ListedEntry {
        id: id.to_owned(),
        entry: Entry {
            received: 0,
            user: "agent".to_owned(),
            user_is_verified: false,
            host: "claude-code".to_owned(),
            session: "0a1b".to_owned(),
            folder: "/home/agent".to_owned(),
            mode: "auto".to_owned(),
            tool: "Bash".to_owned(),
            title: None,
            title_pending: false,
            answer_format: approval_queue::request::AnswerFormat::Joined,
            input: Map::new(),
            reason: None,
            list_only: false,
            judge: None,
        },
    }
}

pub fn entries(ids: &[&str]) -> Vec<command_center_api::Prompt> {
    ids.iter()
        .map(|id| {
            listed(id)
                .prompt(command_center_api::ReadStatus::Initial)
                .unwrap()
        })
        .collect()
}

pub fn milliseconds(count: u64) -> Duration {
    Duration::from_millis(count)
}

pub fn state_with(ids: &[&str], start: Instant) -> ListState {
    let mut state = ListState::default();
    state.refresh(entries(ids), start);
    state
}

pub fn selected_id(state: &ListState) -> Option<&str> {
    state.selected().map(|listed| listed.target.id())
}

pub fn assert_answers(action: Option<Action>, id: &str, answer: Answer) {
    match action {
        Some(Action::Answer {
            target: answered,
            answer: given,
        }) => assert_eq!((answered.id(), given), (id, answer)),
        other => panic!("{other:?} is no answer"),
    }
}

pub fn typed(state: &mut ListState, text: &str, now: Instant) {
    for character in text.chars() {
        assert_eq!(state.press(Key::Character(character), now), None);
    }
}
