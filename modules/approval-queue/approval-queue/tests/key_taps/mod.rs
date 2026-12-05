#![allow(
    dead_code,
    reason = "each test file of the answer keys uses a part of the helpers"
)]

use std::time::Instant;

use approval_queue::{
    action::Action,
    key::Key,
    list_state::{ListState, SAME_KEY_WINDOW},
};

pub fn answer_without_release(state: &mut ListState, key: Key, now: Instant) -> Option<Action> {
    assert_eq!(state.press(key, now), None);
    state.due_answer(now + SAME_KEY_WINDOW)
}
