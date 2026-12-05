mod list_screen;

use std::time::{Duration, Instant};

use approval_queue::{
    action::Action,
    answer::Answer,
    list_state::{ListState, SAME_KEY_WINDOW},
    listed_entry::ListedEntry,
    terminal_event::take_event,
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

fn approved(id: &str) -> Action {
    Action::Answer {
        id: id.to_owned(),
        answer: Answer::ALLOW,
    }
}

fn after(start: Instant, millis: u64) -> Instant {
    start + Duration::from_millis(millis)
}

fn take_batch(state: &mut ListState, queued_since: Instant, read_at: Instant) -> Instant {
    for index in 0..BATCH {
        state.note_keys_queued_since(queued_since);
        assert_eq!(take_event(state, press_a(), after(read_at, index)), None);
        assert_eq!(state.take_fired_answer(), None);
    }
    after(read_at, BATCH - 1)
}

#[test]
fn should_answer_a_held_key_0_7_seconds_after_the_last_press_that_queued_during_a_stall() {
    let (mut state, pressed_at) = shown_state_with(vec![push(), second()]);
    state.note_keys_queued_since(pressed_at);
    assert_eq!(take_event(&mut state, press_a(), pressed_at), None);
    let last = take_batch(&mut state, pressed_at, pressed_at + STALL);
    let due = last + SAME_KEY_WINDOW;
    assert_eq!(
        state.due_answer(due.checked_sub(Duration::from_millis(1)).unwrap()),
        None
    );
    assert_eq!(state.due_answer(due), Some(approved("1-1")));
    state.refresh(vec![second()], due);
    assert_eq!(state.due_answer(due + STALL), None);
    assert_eq!(state.answer_of("1-2"), None);
}

#[test]
fn should_answer_once_for_a_batch_of_presses_of_one_key_after_a_stall() {
    let (mut state, later) = shown_state_with(vec![push(), second()]);
    let last = take_batch(&mut state, later, later + STALL);
    assert_eq!(
        state.due_answer(last + SAME_KEY_WINDOW),
        Some(approved("1-1"))
    );
    state.refresh(vec![second()], last + SAME_KEY_WINDOW);
    assert_eq!(state.due_answer(last + STALL), None);
}

#[test]
fn should_hold_a_press_that_arrives_after_the_window_while_the_list_waits_for_keys() {
    let (mut state, pressed_at) = shown_state_with(vec![push(), second()]);
    state.note_keys_queued_since(pressed_at);
    take_event(&mut state, press_a(), pressed_at);
    assert_eq!(
        state.due_answer(pressed_at + SAME_KEY_WINDOW),
        Some(approved("1-1"))
    );
    state.refresh(vec![second()], pressed_at + SAME_KEY_WINDOW);
    let arrived = pressed_at + STALL;
    state.note_keys_queued_since(arrived);
    assert_eq!(take_event(&mut state, press_a(), arrived), None);
    assert_eq!(
        state.due_answer(arrived + SAME_KEY_WINDOW),
        Some(approved("1-2"))
    );
}
