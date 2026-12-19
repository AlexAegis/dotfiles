mod list_screen;

use std::time::{Duration, Instant};

use approval_queue::{
    action::Action, action::Response as Answer, keyboard_modes::PushedKeyReleaseFlags,
    list_state::ListState, listed_entry::ListedEntry, terminal_event::take_event,
};
use list_screen::{listed, push, shown_state_with};
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use serde_json::json;

const SAME_KEY_DOWN: &str = "Same key within 0.7 s: release it first";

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

use list_screen::approved;

fn after(later: Instant, milliseconds: u64) -> Instant {
    later + Duration::from_millis(milliseconds)
}

fn with_flags(entries: Vec<ListedEntry>) -> (ListState, Instant) {
    let (mut state, later) = shown_state_with(entries);
    state.expect_key_releases();
    (state, later)
}

#[test]
fn should_answer_once_0_7_seconds_after_the_last_of_presses_of_the_same_key_without_releases() {
    let (mut state, later) = shown_state_with(vec![push(), second()]);
    for milliseconds in [0, 300, 600, 900, 1_200] {
        let at = after(later, milliseconds);
        assert_eq!(
            take_event(&mut state, press('a'), at),
            None,
            "{milliseconds}"
        );
        assert_eq!(state.due_answer(at), None, "{milliseconds}");
    }
    assert_eq!(state.due_answer(after(later, 1_899)), None);
    assert_eq!(state.due_answer(after(later, 1_900)), Some(approved("1-1")));
    state.refresh(list_screen::prompts(vec![second()]), after(later, 1_900));
    assert_eq!(state.due_answer(after(later, 5_000)), None);
    assert_eq!(state.answer_of("1-2"), None);
}

#[test]
fn should_answer_0_7_seconds_after_the_last_press_until_the_first_key_release_arrives() {
    let (mut state, later) = with_flags(vec![push(), second()]);
    assert_eq!(take_event(&mut state, press('a'), later), None);
    assert_eq!(take_event(&mut state, press('a'), after(later, 300)), None);
    assert_eq!(state.notice(), None);
    assert_eq!(state.due_answer(after(later, 999)), None);
    assert_eq!(state.due_answer(after(later, 1_000)), Some(approved("1-1")));
    state.refresh(list_screen::prompts(vec![second()]), after(later, 1_000));
    assert_eq!(
        take_event(&mut state, press('a'), after(later, 1_100)),
        None
    );
    take_event(&mut state, release('a'), after(later, 1_150));
    assert_eq!(state.due_answer(after(later, 1_199)), None);
    assert_eq!(state.due_answer(after(later, 1_200)), Some(approved("1-2")));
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
fn should_hold_the_enter_that_closed_a_text_field_until_a_release_arrives() {
    let (mut state, later) = with_flags(vec![push(), second()]);
    take_event(&mut state, release('x'), later);
    take_event(&mut state, press('m'), later);
    take_event(&mut state, press('@'), later);
    take_event(&mut state, release('@'), later);
    assert_eq!(state.message(), Some("@"));
    let enter = key_event(KeyCode::Enter, KeyEventKind::Press);
    take_event(&mut state, enter.clone(), later);
    assert_eq!(state.message(), None);
    assert_eq!(take_event(&mut state, enter, after(later, 300)), None);
    assert_eq!(state.notice(), Some(SAME_KEY_DOWN));
    assert_eq!(state.pressed_button(), None);
    assert_eq!(state.due_answer(after(later, 5_000)), None);
    let enter_up = key_event(KeyCode::Enter, KeyEventKind::Release);
    take_event(&mut state, enter_up, after(later, 350));
    assert_eq!(take_event(&mut state, press('a'), after(later, 400)), None);
    take_event(&mut state, release('a'), after(later, 450));
    assert_eq!(
        state.due_answer(after(later, 500)),
        Some(Action::Answer {
            target: list_screen::push()
                .prompt(command_center_api::ReadStatus::Initial)
                .unwrap()
                .target,
            answer: Answer::Allow {
                answers: None,
                message: Some("@".to_owned()),
            },
        })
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
