#![allow(
    dead_code,
    reason = "each test file of the held answers uses a part of the helpers"
)]

use std::time::{Duration, Instant};

use approval_queue::{
    action::Action, answer::Answer, list_state::ListState, listed_entry::ListedEntry,
    terminal_event::take_event,
};
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use serde_json::json;

use crate::list_screen::{listed, push, shown_state_with};

pub const ENTRY_LEFT: &str = "No answer: the prompt left the queue";
pub const ANSWER_CANCELLED: &str = "Answer cancelled";
pub const SAME_KEY_DOWN: &str = "Same key within 0.7 s: release it first";
pub const SAME_KEY_AGAIN: &str = "No answer: the same key came again within 0.7 seconds";
pub const NOT_QUIET: &str = "Too early. Press the key after 1 second without a key.";

pub fn key_event(code: KeyCode, kind: KeyEventKind) -> Event {
    Event::Key(KeyEvent::new_with_kind(code, KeyModifiers::NONE, kind))
}

pub fn press(character: char) -> Event {
    key_event(KeyCode::Char(character), KeyEventKind::Press)
}

pub fn repeat(character: char) -> Event {
    key_event(KeyCode::Char(character), KeyEventKind::Repeat)
}

pub fn release(character: char) -> Event {
    key_event(KeyCode::Char(character), KeyEventKind::Release)
}

pub fn enter(kind: KeyEventKind) -> Event {
    key_event(KeyCode::Enter, kind)
}

pub fn escape() -> Event {
    key_event(KeyCode::Esc, KeyEventKind::Press)
}

pub fn ctrl_c() -> Event {
    Event::Key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL))
}

pub fn second() -> ListedEntry {
    listed("1-2", "agent", "Bash", &json!({ "command": "ls" }), None)
}

pub fn third() -> ListedEntry {
    listed("1-3", "agent", "Bash", &json!({ "command": "pwd" }), None)
}

pub fn approved(id: &str) -> Action {
    Action::Answer {
        id: id.to_owned(),
        answer: Answer::ALLOW,
    }
}

pub fn after(start: Instant, millis: u64) -> Instant {
    start + Duration::from_millis(millis)
}

pub fn with_key_releases(entries: Vec<ListedEntry>) -> (ListState, Instant) {
    let (mut state, later) = with_flags(entries);
    take_event(&mut state, release('x'), later);
    (state, later)
}

pub fn with_flags(entries: Vec<ListedEntry>) -> (ListState, Instant) {
    let (mut state, later) = shown_state_with(entries);
    state.expect_key_releases();
    (state, later)
}

pub fn two_prompts() -> Vec<ListedEntry> {
    vec![push(), second()]
}
