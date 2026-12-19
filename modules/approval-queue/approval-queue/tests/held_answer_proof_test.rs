mod key_events;
mod list_screen;

use std::time::Instant;

use approval_queue::{
    action::Action,
    action::Response as Answer,
    buttons::AnswerButton,
    list_state::{KEY_RELEASE_GRACE, ListState, SAME_KEY_WINDOW},
    terminal_event::take_event,
};
use key_events::{
    ANSWER_CANCELLED, after, enter, press, release, two_prompts, with_flags, with_key_releases,
};
use list_screen::{approved, shown_state_with};
use ratatui::crossterm::event::{Event, KeyEventKind};

#[test]
fn should_take_a_repeat_as_proof_of_releases_and_answer_only_after_the_release() {
    let (mut state, later) = with_flags(two_prompts());
    take_event(&mut state, enter(KeyEventKind::Press), later);
    assert_eq!(state.due_answer(after(later, 500)), None);
    assert_eq!(state.pressed_button(), Some(AnswerButton::Approve));
    for millis in (500..=1_500).step_by(100) {
        let at = after(later, millis);
        assert_eq!(
            take_event(&mut state, enter(KeyEventKind::Repeat), at),
            None
        );
        assert_eq!(state.due_answer(at), None, "{millis}");
    }
    assert_eq!(state.due_answer(after(later, 1_600)), None);
    take_event(
        &mut state,
        enter(KeyEventKind::Release),
        after(later, 1_600),
    );
    assert_eq!(state.due_answer(after(later, 1_649)), None);
    assert_eq!(state.due_answer(after(later, 1_650)), Some(approved("1-1")));
}

#[test]
fn should_wait_for_the_release_of_the_held_key_after_the_release_of_another_key() {
    let (mut state, later) = with_flags(two_prompts());
    take_event(&mut state, press('j'), later);
    take_event(&mut state, enter(KeyEventKind::Press), after(later, 10));
    take_event(&mut state, release('j'), after(later, 20));
    assert_eq!(state.due_answer(after(later, 5_000)), None);
    take_event(
        &mut state,
        enter(KeyEventKind::Release),
        after(later, 5_000),
    );
    assert_eq!(
        state.due_answer(after(later, 5_000) + KEY_RELEASE_GRACE),
        Some(approved("1-2"))
    );
}

#[test]
fn should_fire_the_answer_first_and_then_act_at_another_key_while_no_release_is_proven() {
    let (mut state, later) = shown_state_with(two_prompts());
    take_event(&mut state, press('a'), later);
    assert_eq!(take_event(&mut state, press('j'), after(later, 300)), None);
    assert_eq!(state.take_fired_answer(), Some(approved("1-1")));
    assert_eq!(
        state.selected().map(|listed| listed.target.id()),
        Some("1-2")
    );
    assert_eq!(state.until_due_answer(after(later, 300)), None);

    let (mut state, later) = with_flags(two_prompts());
    take_event(&mut state, press('a'), later);
    assert_eq!(take_event(&mut state, press('j'), after(later, 300)), None);
    assert_eq!(state.take_fired_answer(), Some(approved("1-1")));
}

#[test]
fn should_keep_a_finished_tap_at_a_focus_loss_only_in_a_terminal_without_releases() {
    let (mut state, later) = shown_state_with(two_prompts());
    take_event(&mut state, press('a'), later);
    take_event(&mut state, Event::FocusLost, after(later, 100));
    assert_eq!(state.notice(), None);
    assert_eq!(
        state.due_answer(later + SAME_KEY_WINDOW),
        Some(approved("1-1"))
    );

    let (mut state, later) = with_flags(two_prompts());
    take_event(&mut state, press('a'), later);
    take_event(&mut state, Event::FocusLost, after(later, 100));
    assert_eq!(state.notice(), Some(ANSWER_CANCELLED));
    assert_eq!(state.pressed_button(), None);
    assert_eq!(state.due_answer(later + SAME_KEY_WINDOW), None);
}

#[test]
fn should_cancel_at_another_key_after_a_repeat_proved_the_releases() {
    let (mut state, later) = with_flags(two_prompts());
    take_event(&mut state, enter(KeyEventKind::Press), later);
    take_event(&mut state, enter(KeyEventKind::Repeat), after(later, 500));
    assert_eq!(state.due_answer(after(later, 1_300)), None);
    assert_eq!(
        take_event(&mut state, press('j'), after(later, 1_400)),
        None
    );
    assert_eq!(state.notice(), Some(ANSWER_CANCELLED));
    assert_eq!(state.take_fired_answer(), None);
    assert_eq!(state.answer_of("1-1"), None);
}

fn with_message_closed_by_enter_at_100_ms(text: &str) -> (ListState, Instant) {
    let (mut state, later) = with_flags(two_prompts());
    take_event(&mut state, press('m'), later);
    for character in text.chars() {
        take_event(&mut state, press(character), later);
    }
    take_event(&mut state, enter(KeyEventKind::Press), after(later, 100));
    assert_eq!(state.message(), None);
    (state, later)
}

fn holds_at_enter(state: &mut ListState, at: Instant) -> bool {
    assert_eq!(take_event(state, enter(KeyEventKind::Press), at), None);
    state.update_pressed_look(at);
    state.pressed_button() == Some(AnswerButton::Approve) && state.until_due_answer(at).is_none()
}

#[test]
fn should_hold_an_enter_after_the_first_proof_when_the_closing_enter_lost_its_release() {
    let (mut state, later) = with_message_closed_by_enter_at_100_ms("h");
    take_event(&mut state, press('j'), after(later, 5_000));
    take_event(&mut state, release('j'), after(later, 5_050));
    take_event(&mut state, press('k'), after(later, 6_000));
    take_event(&mut state, release('k'), after(later, 6_050));
    assert!(holds_at_enter(&mut state, after(later, 7_000)));
    assert_eq!(state.notice(), None);
    let released = after(later, 7_100);
    take_event(&mut state, enter(KeyEventKind::Release), released);
    assert_eq!(state.due_answer(released + KEY_RELEASE_GRACE / 2), None);
    assert_eq!(
        state.due_answer(released + KEY_RELEASE_GRACE),
        Some(Action::Answer {
            target: list_screen::push()
                .prompt(command_center_api::ReadStatus::Initial)
                .unwrap()
                .target,
            answer: Answer::Allow {
                answers: None,
                message: Some("h".to_owned()),
            },
        })
    );
}

#[test]
fn should_keep_at_the_first_proof_only_the_key_down_records_of_the_last_0_7_seconds() {
    let (mut state, later) = with_message_closed_by_enter_at_100_ms("");
    take_event(&mut state, release('x'), after(later, 799));
    assert!(!holds_at_enter(&mut state, after(later, 900)));
    assert_eq!(state.pressed_button(), None);

    let (mut state, later) = with_message_closed_by_enter_at_100_ms("");
    take_event(&mut state, release('x'), after(later, 800));
    assert!(holds_at_enter(&mut state, after(later, 900)));

    let (mut state, later) = with_message_closed_by_enter_at_100_ms("");
    state.note_keys_queued_since(after(later, 150));
    take_event(&mut state, release('x'), after(later, 5_000));
    assert!(!holds_at_enter(&mut state, after(later, 5_100)));
    assert_eq!(state.pressed_button(), None);
}

#[test]
fn should_keep_a_held_key_down_at_a_release_of_another_key_after_the_first_proof() {
    let (mut state, later) = with_key_releases(two_prompts());
    take_event(&mut state, press('x'), later);
    take_event(&mut state, enter(KeyEventKind::Press), after(later, 10));
    take_event(&mut state, release('x'), after(later, 1_000));
    take_event(&mut state, enter(KeyEventKind::Press), after(later, 1_100));
    assert_eq!(state.notice(), None);
    let released = after(later, 1_200);
    take_event(&mut state, enter(KeyEventKind::Release), released);
    assert_eq!(
        state.due_answer(released + KEY_RELEASE_GRACE),
        Some(approved("1-1"))
    );
}
