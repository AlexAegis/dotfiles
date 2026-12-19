mod effects_screen;
mod list_screen;

use std::time::{Duration, Instant, UNIX_EPOCH};

use approval_queue::{
    action::Action,
    action::Response as Answer,
    button_effects::{BUTTON_FLASH_MILLIS, REFUSAL_SHAKE_MILLIS, REFUSAL_SHAKE_STEP_MILLIS},
    buttons::AnswerButton,
    judge_state::JudgeState,
    list_state::{KEY_RELEASE_GRACE, ListState, SAME_KEY_WINDOW},
    listed_entry::ListedEntry,
    terminal_event::take_event,
};
use effects_screen::{prompt_with, rows};
use list_screen::{buffer_of, listed, push, shown_state_with};
use ratatui::{
    crossterm::event::{Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers},
    layout::Rect,
    style::Color,
};
use serde_json::json;

const APPROVE_FACE: Rect = Rect::new(57, 19, 9, 1);
const ENTRY_LEFT: &str = "No answer: the prompt left the queue";

fn key_event(code: KeyCode, kind: KeyEventKind) -> Event {
    Event::Key(KeyEvent::new_with_kind(code, KeyModifiers::NONE, kind))
}

fn press(character: char) -> Event {
    key_event(KeyCode::Char(character), KeyEventKind::Press)
}

fn repeat(character: char) -> Event {
    key_event(KeyCode::Char(character), KeyEventKind::Repeat)
}

fn release(character: char) -> Event {
    key_event(KeyCode::Char(character), KeyEventKind::Release)
}

fn second() -> ListedEntry {
    listed("1-2", "agent", "Bash", &json!({ "command": "ls" }), None)
}

use list_screen::approved;

fn face_at(state: &mut ListState, now: Instant) -> (String, Vec<Color>) {
    state.update_pressed_look(now);
    let buffer = buffer_of(state, 80, 24, UNIX_EPOCH).0;
    let backgrounds = (APPROVE_FACE.x..APPROVE_FACE.right())
        .map(|x| buffer[(x, APPROVE_FACE.y)].bg)
        .collect();
    (rows(&buffer, APPROVE_FACE).concat(), backgrounds)
}

fn with_key_releases(entries: Vec<ListedEntry>) -> (ListState, Instant) {
    let (mut state, later) = shown_state_with(entries);
    state.expect_key_releases();
    take_event(&mut state, release('x'), later);
    (state, later)
}

#[test]
fn should_keep_the_pressed_look_from_the_press_until_the_answer_fires_after_the_release() {
    let (mut state, later) = with_key_releases(vec![push()]);
    assert_eq!(take_event(&mut state, press('a'), later), None);
    let held = later + Duration::from_secs(2);
    let sunk = face_at(&mut state, held);
    assert_eq!(sunk, ("  Approve".to_owned(), vec![Color::LightGreen; 9]));
    assert_eq!(state.pressed_button(), Some(AnswerButton::Approve));
    assert!(state.animates());
    assert_eq!(take_event(&mut state, release('d'), held), None);
    state.update_pressed_look(held);
    assert_eq!(state.pressed_button(), Some(AnswerButton::Approve));
    assert_eq!(take_event(&mut state, release('a'), held), None);
    let fired = held + KEY_RELEASE_GRACE;
    assert_eq!(face_at(&mut state, fired), sunk);
    assert_eq!(state.due_answer(fired), Some(approved("1-1")));
    let (label, flash) = face_at(&mut state, fired);
    assert_eq!(label, " Approve ");
    assert!(flash.iter().all(|color| matches!(color, Color::Rgb(..))));
    let flashed = fired + Duration::from_millis(BUTTON_FLASH_MILLIS);
    assert_eq!(
        face_at(&mut state, flashed),
        (" Approve ".to_owned(), vec![Color::Green; 9])
    );
    assert!(!state.animates());
}

#[test]
fn should_end_a_held_pressed_look_at_the_release_of_its_key_with_a_modifier() {
    let (mut state, later) = with_key_releases(vec![push()]);
    take_event(&mut state, press('a'), later);
    let with_ctrl = KeyEvent::new_with_kind(
        KeyCode::Char('a'),
        KeyModifiers::CONTROL,
        KeyEventKind::Release,
    );
    assert_eq!(take_event(&mut state, Event::Key(with_ctrl), later), None);
    assert_eq!(
        state.due_answer(later + KEY_RELEASE_GRACE),
        Some(approved("1-1"))
    );
    let much_later = later + Duration::from_secs(600);
    state.update_pressed_look(much_later);
    assert_eq!(state.pressed_button(), None);
    assert!(!state.animates());
}

#[test]
fn should_end_a_held_pressed_look_when_the_window_loses_the_focus() {
    let (mut state, later) = with_key_releases(vec![push()]);
    take_event(&mut state, press('a'), later);
    let lost = later + Duration::from_secs(1);
    take_event(&mut state, Event::FocusLost, lost);
    state.update_pressed_look(lost);
    assert_eq!(state.pressed_button(), None);
}

#[test]
fn should_answer_nothing_for_a_held_key_whose_prompt_left_and_nothing_at_its_repeats() {
    let (mut state, later) = with_key_releases(vec![push(), second()]);
    assert_eq!(take_event(&mut state, press('a'), later), None);
    state.refresh(list_screen::prompts(vec![second()]), later);
    for event in [
        repeat('a'),
        repeat('d'),
        key_event(KeyCode::Enter, KeyEventKind::Repeat),
        repeat('a'),
        release('a'),
    ] {
        assert_eq!(
            take_event(&mut state, event.clone(), later),
            None,
            "{event:?}"
        );
    }
    assert_eq!(state.due_answer(later + KEY_RELEASE_GRACE), None);
    assert_eq!(state.notice(), Some(ENTRY_LEFT));
    assert_eq!(state.answer_of("1-2"), None);
    let again = later + Duration::from_millis(100);
    assert_eq!(take_event(&mut state, press('a'), again), None);
    take_event(&mut state, release('a'), again);
    assert_eq!(
        state.due_answer(again + KEY_RELEASE_GRACE),
        Some(approved("1-2"))
    );
}

#[test]
fn should_take_the_repeats_of_the_other_keys_as_presses() {
    let (mut state, later) = with_key_releases(vec![push(), second()]);
    let down = key_event(KeyCode::Down, KeyEventKind::Repeat);
    take_event(&mut state, down, later);
    assert_eq!(
        state.selected().map(|listed| listed.target.id()),
        Some("1-2")
    );
    take_event(&mut state, press('m'), later);
    for character in ['a', 'a', 'd'] {
        take_event(&mut state, repeat(character), later);
    }
    assert_eq!(state.message(), Some("aad"));
}

#[test]
fn should_take_presses_of_the_same_key_within_0_7_seconds_as_one_hold_without_key_releases() {
    let (mut state, later) = shown_state_with(vec![push(), second()]);
    assert_eq!(take_event(&mut state, press('a'), later), None);
    state.refresh(list_screen::prompts(vec![second()]), later);
    let repeated = later + Duration::from_millis(600);
    for at in [later + Duration::from_millis(300), repeated] {
        assert_eq!(take_event(&mut state, press('a'), at), None);
        assert_eq!(state.notice(), None);
    }
    let due = repeated + SAME_KEY_WINDOW;
    assert_eq!(
        state.due_answer(due.checked_sub(Duration::from_millis(1)).unwrap()),
        None
    );
    assert_eq!(state.due_answer(due), None);
    assert_eq!(state.notice(), Some(ENTRY_LEFT));
    assert_eq!(state.answer_of("1-2"), None);
    assert_eq!(take_event(&mut state, press('a'), due), None);
    assert_eq!(
        state.due_answer(due + SAME_KEY_WINDOW),
        Some(approved("1-2"))
    );
    let (mut state, later) = shown_state_with(vec![push(), second()]);
    take_event(&mut state, press('a'), later);
    state.refresh(list_screen::prompts(vec![second()]), later);
    let declined_at = later + Duration::from_millis(1);
    assert_eq!(take_event(&mut state, press('d'), declined_at), None);
    assert_eq!(state.take_fired_answer(), None);
    assert!(matches!(
        state.due_answer(declined_at + SAME_KEY_WINDOW),
        Some(Action::Answer {
            answer: Answer::Deny { .. },
            ..
        })
    ));
}

#[test]
fn should_answer_the_same_key_again_right_after_its_release_with_key_releases() {
    let (mut state, later) = with_key_releases(vec![push(), second()]);
    take_event(&mut state, press('a'), later);
    take_event(&mut state, release('a'), later);
    assert_eq!(
        state.due_answer(later + KEY_RELEASE_GRACE),
        Some(approved("1-1"))
    );
    state.refresh(
        list_screen::prompts(vec![second()]),
        later + KEY_RELEASE_GRACE,
    );
    let again = later + Duration::from_millis(100);
    assert_eq!(take_event(&mut state, press('a'), again), None);
    take_event(&mut state, release('a'), again);
    assert_eq!(
        state.due_answer(again + KEY_RELEASE_GRACE),
        Some(approved("1-2"))
    );
}

#[test]
fn should_shake_the_label_of_a_grey_button_at_a_press_and_answer_nothing() {
    let (mut state, later) = shown_state_with(vec![prompt_with("1-1", JudgeState::Waiting)]);
    assert!(!state.animates());
    assert_eq!(take_event(&mut state, press('a'), later), None);
    assert_eq!(state.notice(), Some("Approve is grey and takes no press"));
    assert_eq!(state.answer_of("1-1"), None);
    assert_eq!(state.pressed_button(), None);
    let step = Duration::from_millis(REFUSAL_SHAKE_STEP_MILLIS);
    let grey = vec![Color::Gray; 9];
    for (after, label) in [
        (0, "  Approve"),
        (1, "Approve  "),
        (2, "  Approve"),
        (5, "Approve  "),
    ] {
        assert_eq!(
            face_at(&mut state, later + step * after),
            (label.to_owned(), grey.clone()),
            "{after}"
        );
        assert!(state.animates());
    }
    let shaken = later + Duration::from_millis(REFUSAL_SHAKE_MILLIS);
    assert_eq!(face_at(&mut state, shaken), (" Approve ".to_owned(), grey));
    assert!(!state.animates());
}

#[test]
fn should_draw_the_moving_border_on_approve_for_each_newly_selected_prompt() {
    let approve = Rect::new(56, 18, 11, 3);
    let (mut state, later) = shown_state_with(vec![push(), second()]);
    let border = |state: &ListState| rows(&buffer_of(state, 80, 24, UNIX_EPOCH).0, approve);
    let focused = ["┏━━━──────┐", "│ Approve │", "└─────────┘"];
    assert_eq!(border(&state), focused);
    take_event(
        &mut state,
        key_event(KeyCode::Right, KeyEventKind::Press),
        later,
    );
    assert_eq!(border(&state)[0], "┌─────────┐");
    take_event(
        &mut state,
        key_event(KeyCode::Down, KeyEventKind::Press),
        later,
    );
    assert_eq!(state.focused_button(), Some(AnswerButton::Approve));
    assert_eq!(border(&state), focused);
}
