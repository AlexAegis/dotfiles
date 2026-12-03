mod list_screen;

use std::time::{Duration, Instant};

use approval_queue::{
    action::Action, answer::Answer, buttons::PRESSED_LOOK, keyboard_modes::PushedKeyReleaseFlags,
    list_state::ListState, listed_entry::ListedEntry, terminal_event::take_event,
};
use list_screen::{listed, push, shown_state_with};
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use serde_json::json;

const SAME_KEY_AGAIN: &str = "No answer: the same key came again within 0.7 seconds";

fn key_event(code: KeyCode, kind: KeyEventKind) -> Event {
    Event::Key(KeyEvent::new_with_kind(code, KeyModifiers::NONE, kind))
}

fn press(character: char) -> Event {
    key_event(KeyCode::Char(character), KeyEventKind::Press)
}

fn release(character: char) -> Event {
    key_event(KeyCode::Char(character), KeyEventKind::Release)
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

fn after(later: Instant, milliseconds: u64) -> Instant {
    later + Duration::from_millis(milliseconds)
}

fn with_flags(entries: Vec<ListedEntry>) -> (ListState, Instant) {
    let (mut state, later) = shown_state_with(entries);
    state.expect_key_releases();
    (state, later)
}

#[test]
fn should_answer_once_for_presses_of_the_same_key_each_within_0_7_seconds_of_the_last() {
    let (mut state, later) = shown_state_with(vec![push(), second()]);
    assert_eq!(
        take_event(&mut state, press('a'), later),
        Some(approved("1-1"))
    );
    state.refresh(vec![second()], later);
    for milliseconds in [300, 600, 900, 1_200] {
        let at = after(later, milliseconds);
        assert_eq!(
            take_event(&mut state, press('a'), at),
            None,
            "{milliseconds}"
        );
        assert_eq!(state.notice(), Some(SAME_KEY_AGAIN));
    }
    assert_eq!(state.answer_of("1-2"), None);
}

#[test]
fn should_keep_the_same_key_window_until_the_first_key_release_arrives() {
    let (mut state, later) = with_flags(vec![push(), second()]);
    assert_eq!(
        take_event(&mut state, press('a'), later),
        Some(approved("1-1"))
    );
    state.update_pressed_look(later + PRESSED_LOOK + Duration::from_secs(1));
    assert_eq!(state.pressed_button(), None);
    state.refresh(vec![second()], later);
    assert_eq!(take_event(&mut state, press('a'), after(later, 300)), None);
    assert_eq!(state.notice(), Some(SAME_KEY_AGAIN));
    take_event(&mut state, release('a'), after(later, 350));
    assert_eq!(
        take_event(&mut state, press('a'), after(later, 400)),
        Some(approved("1-2"))
    );
}

#[test]
fn should_want_the_flags_only_while_no_text_field_is_open() {
    let (mut state, later) = shown_state_with(vec![push()]);
    assert!(!state.wants_key_release_flags());
    state.expect_key_releases();
    assert!(state.wants_key_release_flags());
    take_event(&mut state, press('m'), later);
    assert!(!state.wants_key_release_flags());
    take_event(
        &mut state,
        key_event(KeyCode::Esc, KeyEventKind::Press),
        later,
    );
    assert!(state.wants_key_release_flags());
}

#[test]
fn should_take_the_same_key_window_again_after_a_text_field_until_a_release_arrives() {
    let (mut state, later) = with_flags(vec![push(), second()]);
    take_event(&mut state, release('x'), later);
    take_event(&mut state, press('m'), later);
    take_event(&mut state, press('@'), later);
    take_event(&mut state, release('@'), later);
    assert_eq!(state.message(), Some("@"));
    take_event(
        &mut state,
        key_event(KeyCode::Enter, KeyEventKind::Press),
        later,
    );
    assert_eq!(state.message(), None);
    let approve_at = after(later, 1);
    assert_eq!(
        take_event(&mut state, press('a'), approve_at),
        Some(Action::Answer {
            id: "1-1".to_owned(),
            answer: Answer::Allow {
                answers: None,
                message: Some("@".to_owned()),
            },
        })
    );
    state.refresh(vec![second()], later);
    assert_eq!(take_event(&mut state, press('a'), after(later, 300)), None);
    assert_eq!(state.notice(), Some(SAME_KEY_AGAIN));
    take_event(&mut state, release('a'), after(later, 350));
    assert_eq!(
        take_event(&mut state, press('a'), after(later, 400)),
        Some(approved("1-2"))
    );
}

#[test]
fn should_write_the_push_and_the_pop_only_at_a_change() {
    let flags = PushedKeyReleaseFlags::default();
    let shared = flags.clone();
    let mut out = Vec::new();
    flags.follow(true, &mut out).unwrap();
    flags.follow(true, &mut out).unwrap();
    assert!(shared.are_pushed());
    shared.follow(false, &mut out).unwrap();
    shared.follow(false, &mut out).unwrap();
    assert!(!flags.are_pushed());
    assert_eq!(String::from_utf8(out).unwrap(), "\x1b[>14u\x1b[<1u");
}
