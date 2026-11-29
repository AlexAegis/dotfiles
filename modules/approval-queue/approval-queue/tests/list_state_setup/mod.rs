#![allow(
    dead_code,
    reason = "each test file of the list state uses a part of the helpers"
)]

use std::time::{Duration, Instant};

use approval_queue::{
    action::Action, answer::Answer, entry::Entry, key::Key, list_state::ListState,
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
            risk: None,
            input: Map::new(),
            reason: None,
            list_only: false,
            judge: None,
        },
    }
}

pub fn entries(ids: &[&str]) -> Vec<ListedEntry> {
    ids.iter().map(|id| listed(id)).collect()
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
    state.selected().map(|listed| listed.id.as_str())
}

pub fn assert_answers(action: Option<Action>, id: &str, answer: Answer) {
    match action {
        Some(Action::Answer {
            id: answered,
            answer: given,
        }) => assert_eq!((answered.as_str(), given), (id, answer)),
        other => panic!("{other:?} is no answer"),
    }
}

pub fn typed(state: &mut ListState, text: &str, now: Instant) {
    for character in text.chars() {
        assert_eq!(state.press(Key::Character(character), now), None);
    }
}

pub const TYPING_PACE: Duration = Duration::from_millis(200);

pub fn type_at_5_keys_per_second(
    state: &mut ListState,
    waiting: &mut Vec<&str>,
    text: &str,
    start: Instant,
) -> (Vec<Action>, Instant) {
    let mut actions = Vec::new();
    let mut now = start;
    let mut last = start;
    for character in text.chars() {
        let key = if character == '\n' {
            Key::Enter
        } else {
            Key::Character(character)
        };
        if let Some(action) = state.press(key, now) {
            if let Action::Answer { id, .. } = &action {
                waiting.retain(|listed| listed != id);
                state.refresh(entries(waiting), now + milliseconds(50));
            }
            actions.push(action);
        }
        last = now;
        now += TYPING_PACE;
    }
    (actions, last)
}
