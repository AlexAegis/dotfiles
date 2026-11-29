mod list_screen;

use std::time::Duration;

use approval_queue::{answer::Answer, buttons::AnswerButton, key::Key};
use list_screen::{push, shown_at_size, shown_state_with, state_with};

#[test]
fn should_answer_nothing_with_enter_after_the_buttons_left_the_pane() {
    let (mut state, later) = shown_state_with(vec![push()]);
    state.press(Key::Right, later);
    assert_eq!(state.focused_button(), Some(AnswerButton::Decline));
    shown_at_size(&mut state, 80, 16);
    assert_eq!(state.focused_button(), None);
    assert_eq!(
        state.press(Key::Enter, later + Duration::from_secs(1)),
        None
    );
    assert_eq!(state.notice(), Some("Key Enter has no function"));
    assert_eq!(state.answer_of("1-1"), None);
    assert_eq!(state.focused_button(), None);
}

#[test]
fn should_name_the_focus_keys_while_the_pane_shows_no_buttons() {
    let (mut state, later) = shown_state_with(vec![push()]);
    state.press(Key::Right, later);
    shown_at_size(&mut state, 80, 16);
    for (key, name) in [
        (Key::Tab, "Tab"),
        (Key::BackTab, "BackTab"),
        (Key::Left, "Left"),
        (Key::Right, "Right"),
    ] {
        assert_eq!(state.press(key, later), None);
        assert_eq!(
            state.notice(),
            Some(format!("Key {name} has no function").as_str())
        );
        assert_eq!(state.focused_button(), None);
    }
}

#[test]
fn should_keep_the_focus_on_the_list_when_the_buttons_come_back() {
    let (mut state, later) = shown_state_with(vec![push()]);
    state.press(Key::Right, later);
    shown_at_size(&mut state, 80, 16);
    shown_at_size(&mut state, 80, 24);
    assert_eq!(state.focused_button(), None);
    state.press(Key::Tab, later);
    assert_eq!(state.focused_button(), Some(AnswerButton::Decline));
}

#[test]
fn should_take_no_focus_key_and_no_enter_before_the_first_draw() {
    let (mut state, later) = state_with(vec![push()]);
    assert_eq!(state.press(Key::Right, later), None);
    assert_eq!(state.notice(), Some("Key Right has no function"));
    assert_eq!(state.focused_button(), None);
    assert_eq!(
        state.press(Key::Enter, later + Duration::from_secs(1)),
        None
    );
    assert_eq!(state.notice(), Some("Key Enter has no function"));
    assert_eq!(state.answer_of("1-1"), None);
}

#[test]
fn should_answer_with_a_before_the_first_draw_without_a_pressed_look() {
    let (mut state, later) = state_with(vec![push()]);
    assert!(state.press(Key::Character('a'), later).is_some());
    assert_eq!(state.answer_of("1-1"), Some(&Answer::ALLOW));
    assert_eq!(state.pressed_button(), None);
}

#[test]
fn should_move_the_focus_back_to_the_list_when_a_kept_message_takes_the_room_of_the_buttons() {
    let (mut state, later) = state_with(vec![push()]);
    shown_at_size(&mut state, 80, 17);
    state.press(Key::Right, later);
    assert_eq!(state.focused_button(), Some(AnswerButton::Decline));
    state.press(Key::Character('m'), later);
    state.press(Key::Character('x'), later);
    state.press(Key::Enter, later);
    shown_at_size(&mut state, 80, 17);
    assert_eq!(state.focused_button(), None);
    assert_eq!(
        state.press(Key::Enter, later + Duration::from_secs(1)),
        None
    );
    assert_eq!(state.answer_of("1-1"), None);
}
