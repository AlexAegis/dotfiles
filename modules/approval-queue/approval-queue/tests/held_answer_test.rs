mod effects_screen;
mod key_events;
mod list_screen;

use std::time::{Instant, UNIX_EPOCH};

use approval_queue::{
    button_effects::REFUSAL_SHAKE_STEP_MILLIS,
    buttons::AnswerButton,
    judge_state::JudgeState,
    key::Key,
    list_clock::ANIMATION_FRAME,
    list_state::{KEY_RELEASE_GRACE, ListState, SAME_KEY_WINDOW},
    terminal_event::take_event,
};
use effects_screen::{prompt_with, rows};
use key_events::{
    ANSWER_CANCELLED, ENTRY_LEFT, NOT_QUIET, after, enter, press, release, repeat, second,
    two_prompts, with_flags, with_key_releases,
};
use list_screen::{approved, buffer_of, push, state_with};
use ratatui::{
    crossterm::event::{Event, KeyEventKind},
    layout::Rect,
    style::Color,
};

const APPROVE_FACE: Rect = Rect::new(57, 19, 9, 1);

fn face_at(state: &mut ListState, now: Instant) -> (String, Vec<Color>) {
    state.update_pressed_look(now);
    let buffer = buffer_of(state, 80, 24, UNIX_EPOCH).0;
    let backgrounds = (APPROVE_FACE.x..APPROVE_FACE.right())
        .map(|x| buffer[(x, APPROVE_FACE.y)].bg)
        .collect();
    (rows(&buffer, APPROVE_FACE).concat(), backgrounds)
}

fn sunk() -> (String, Vec<Color>) {
    ("  Approve".to_owned(), vec![Color::LightGreen; 9])
}

fn released_enter(entries: Vec<approval_queue::listed_entry::ListedEntry>) -> (ListState, Instant) {
    let (mut state, later) = with_key_releases(entries);
    take_event(&mut state, enter(KeyEventKind::Press), later);
    let released = after(later, 2_000);
    take_event(&mut state, enter(KeyEventKind::Release), released);
    (state, released)
}

#[test]
fn should_answer_50_ms_after_the_release_and_not_at_the_press() {
    let (mut state, later) = with_key_releases(two_prompts());
    assert_eq!(
        take_event(&mut state, enter(KeyEventKind::Press), later),
        None
    );
    assert_eq!(state.pressed_button(), Some(AnswerButton::Approve));
    assert_eq!(state.until_due_answer(later), None);
    assert_eq!(state.due_answer(after(later, 10_000)), None);
    let released = after(later, 10_000);
    assert_eq!(
        take_event(&mut state, enter(KeyEventKind::Release), released),
        None
    );
    assert_eq!(face_at(&mut state, released + KEY_RELEASE_GRACE), sunk());
    assert_eq!(state.until_due_answer(released), Some(KEY_RELEASE_GRACE));
    assert_eq!(state.due_answer(after(released, 49)), None);
    assert_eq!(
        state.due_answer(released + KEY_RELEASE_GRACE),
        Some(approved("1-1"))
    );
    assert_eq!(state.due_answer(after(released, 1_000)), None);
    assert_eq!(state.answer_of("1-2"), None);
}

#[test]
fn should_fire_the_released_answer_first_and_then_move_at_a_press_of_j() {
    let (mut state, released) = released_enter(two_prompts());
    assert_eq!(
        take_event(&mut state, press('j'), after(released, 30)),
        None
    );
    assert_eq!(state.take_fired_answer(), Some(approved("1-1")));
    assert_eq!(
        state.selected().map(|listed| listed.target.id()),
        Some("1-2")
    );
    assert_eq!(state.due_answer(after(released, 1_000)), None);
}

#[test]
fn should_answer_once_at_an_enter_within_the_grace_and_hold_the_next_prompt_after_a_refresh() {
    let (mut state, released) = released_enter(two_prompts());
    let again = after(released, 20);
    assert_eq!(
        take_event(&mut state, enter(KeyEventKind::Press), again),
        None
    );
    assert_eq!(state.take_fired_answer(), Some(approved("1-1")));
    assert_eq!(state.notice(), Some("The prompt has its answer"));
    take_event(
        &mut state,
        enter(KeyEventKind::Release),
        after(released, 40),
    );
    assert_eq!(state.due_answer(after(released, 1_000)), None);
    state.refresh(list_screen::prompts(vec![second()]), after(released, 1_000));
    let next = after(released, 1_100);
    take_event(&mut state, enter(KeyEventKind::Press), next);
    take_event(&mut state, enter(KeyEventKind::Release), next);
    assert_eq!(
        state.due_answer(next + KEY_RELEASE_GRACE),
        Some(approved("1-2"))
    );

    let (mut state, released) = released_enter(two_prompts());
    state.refresh(list_screen::prompts(vec![second()]), after(released, 10));
    take_event(&mut state, enter(KeyEventKind::Press), after(released, 20));
    assert_eq!(state.take_fired_answer(), None);
    assert_eq!(state.notice(), Some(ENTRY_LEFT));
    take_event(
        &mut state,
        enter(KeyEventKind::Release),
        after(released, 30),
    );
    assert_eq!(state.due_answer(after(released, 80)), Some(approved("1-2")));
}

#[test]
fn should_cancel_the_released_answer_at_a_focus_loss_within_the_grace() {
    let (mut state, released) = released_enter(two_prompts());
    take_event(&mut state, Event::FocusLost, after(released, 20));
    assert_eq!(state.notice(), Some(ANSWER_CANCELLED));
    assert_eq!(state.due_answer(released + KEY_RELEASE_GRACE), None);
    assert_eq!(
        face_at(&mut state, after(released, 20)),
        (" Approve ".to_owned(), vec![Color::Green; 9])
    );
    assert_eq!(state.answer_of("1-1"), None);
}

#[test]
fn should_keep_the_sunken_look_until_the_answer_fires_while_no_release_is_proven() {
    let (mut state, later) = with_flags(vec![push()]);
    take_event(&mut state, press('a'), later);
    let held = after(later, 500);
    assert_eq!(state.due_answer(held), None);
    assert_eq!(face_at(&mut state, held), sunk());
    assert_eq!(
        state.due_answer(later + SAME_KEY_WINDOW),
        Some(approved("1-1"))
    );
    let (label, flash) = face_at(&mut state, later + SAME_KEY_WINDOW);
    assert_eq!(label, " Approve ");
    assert!(flash.iter().all(|color| matches!(color, Color::Rgb(..))));
}

#[test]
fn should_answer_nothing_at_the_release_when_the_prompt_left_or_lost_the_selection() {
    let (mut state, later) = with_key_releases(two_prompts());
    take_event(&mut state, press('a'), later);
    state.refresh(list_screen::prompts(vec![second()]), later);
    take_event(&mut state, release('a'), later);
    assert_eq!(state.due_answer(later + KEY_RELEASE_GRACE), None);
    assert_eq!(state.notice(), Some(ENTRY_LEFT));

    let (mut state, later) = with_key_releases(two_prompts());
    take_event(&mut state, press('a'), later);
    state.refresh(list_screen::prompts(vec![second()]), later);
    state.refresh(list_screen::prompts(two_prompts()), later);
    assert_eq!(
        state.selected().map(|listed| listed.target.id()),
        Some("1-2")
    );
    take_event(&mut state, release('a'), later);
    assert_eq!(state.due_answer(later + KEY_RELEASE_GRACE), None);
    assert_eq!(
        state.notice(),
        Some("No answer: another prompt has the selection")
    );
    assert_eq!(state.answer_of("1-1"), None);
    assert_eq!(state.answer_of("1-2"), None);
}

#[test]
fn should_shake_and_answer_nothing_at_the_release_when_the_button_went_grey() {
    let (mut state, later) = with_key_releases(vec![prompt_with("1-1", JudgeState::NoJudge)]);
    take_event(&mut state, press('a'), later);
    state.refresh(
        list_screen::prompts(vec![prompt_with("1-1", JudgeState::Waiting)]),
        later,
    );
    take_event(&mut state, release('a'), later);
    let fired = later + KEY_RELEASE_GRACE;
    assert_eq!(state.due_answer(fired), None);
    assert_eq!(state.notice(), Some("Approve is grey and takes no press"));
    let step = std::time::Duration::from_millis(REFUSAL_SHAKE_STEP_MILLIS);
    assert_eq!(
        face_at(&mut state, fired + step),
        ("Approve  ".to_owned(), vec![Color::Gray; 9])
    );
    assert_eq!(state.answer_of("1-1"), None);
}

#[test]
fn should_start_the_quiet_time_again_at_a_repeat_a_release_and_the_fire_of_a_held_key() {
    let (mut state, later) = with_key_releases(vec![push()]);
    take_event(&mut state, enter(KeyEventKind::Press), later);
    take_event(&mut state, enter(KeyEventKind::Repeat), after(later, 900));
    assert_eq!(
        take_event(&mut state, press('q'), after(later, 1_500)),
        None
    );
    assert_eq!(state.notice(), Some(ANSWER_CANCELLED));

    let (mut state, later) = with_key_releases(vec![push()]);
    take_event(&mut state, press('a'), later);
    take_event(&mut state, release('a'), after(later, 900));
    assert_eq!(
        take_event(&mut state, press('q'), after(later, 1_500)),
        None
    );
    assert_eq!(state.notice(), Some(NOT_QUIET));
    assert_eq!(state.take_fired_answer(), Some(approved("1-1")));

    let (mut state, later) = with_key_releases(vec![push()]);
    take_event(&mut state, press('a'), later);
    take_event(&mut state, release('a'), after(later, 100));
    assert_eq!(state.due_answer(after(later, 900)), Some(approved("1-1")));
    assert_eq!(
        take_event(&mut state, press('q'), after(later, 1_500)),
        None
    );
    assert_eq!(state.notice(), Some(NOT_QUIET));

    let (mut state, later) = with_key_releases(vec![push()]);
    take_event(&mut state, repeat('a'), after(later, 900));
    assert_eq!(
        take_event(&mut state, press('q'), after(later, 1_500)),
        None
    );
    assert_eq!(state.notice(), Some(NOT_QUIET));
}

#[test]
fn should_draw_every_frame_while_an_answer_waits_also_without_drawn_buttons() {
    let (mut state, later) = state_with(vec![push()]);
    assert_eq!(state.frame_interval(), None);
    assert_eq!(state.press(Key::Character('a'), later), None);
    assert_eq!(state.pressed_button(), None);
    assert_eq!(state.frame_interval(), Some(ANIMATION_FRAME));
    assert!(state.due_answer(later + SAME_KEY_WINDOW).is_some());
    assert_eq!(state.frame_interval(), None);
}
