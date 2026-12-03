mod list_screen;

use std::time::{Duration, Instant};

use approval_queue::{
    list_state::ListState, listed_entry::ListedEntry, terminal_event::take_event,
};
use list_screen::{listed, push, shown_state_with};
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use serde_json::json;

const STALL: Duration = Duration::from_secs(2);
const BATCH: u64 = 5;

fn press_a() -> Event {
    Event::Key(KeyEvent::new_with_kind(
        KeyCode::Char('a'),
        KeyModifiers::NONE,
        KeyEventKind::Press,
    ))
}

fn second() -> ListedEntry {
    listed("1-2", "agent", "Bash", &json!({ "command": "ls" }), None)
}

fn answers_of_a_batch(state: &mut ListState, queued_since: Instant, read_at: Instant) -> usize {
    (0..BATCH)
        .filter(|index| {
            state.note_keys_queued_since(queued_since);
            take_event(state, press_a(), read_at + Duration::from_millis(*index)).is_some()
        })
        .count()
}

fn answered_first_prompt() -> (ListState, Instant) {
    let (mut state, later) = shown_state_with(vec![push(), second()]);
    state.note_keys_queued_since(later);
    assert!(take_event(&mut state, press_a(), later).is_some());
    state.refresh(vec![second()], later + Duration::from_millis(10));
    (state, later)
}

#[test]
fn should_answer_nothing_more_for_the_presses_of_a_held_key_that_queued_during_a_stall() {
    let (mut state, pressed_at) = answered_first_prompt();
    let read_at = pressed_at + STALL;
    assert_eq!(answers_of_a_batch(&mut state, pressed_at, read_at), 0);
    state.note_keys_queued_since(read_at + Duration::from_millis(BATCH));
    let next = read_at + Duration::from_millis(BATCH + 30);
    assert!(take_event(&mut state, press_a(), next).is_none());
}

#[test]
fn should_answer_once_for_a_batch_of_presses_of_one_key_after_a_stall() {
    let (mut state, later) = shown_state_with(vec![push(), second()]);
    assert_eq!(answers_of_a_batch(&mut state, later, later + STALL), 1);
}

#[test]
fn should_answer_a_press_that_arrives_after_the_window_while_the_list_waits_for_keys() {
    let (mut state, pressed_at) = answered_first_prompt();
    let arrived = pressed_at + STALL;
    state.note_keys_queued_since(arrived);
    assert!(take_event(&mut state, press_a(), arrived).is_some());
}
