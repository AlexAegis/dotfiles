mod list_screen;

use std::time::{Duration, Instant};

use approval_queue::{
    action::Action,
    answer::Answer,
    buttons::{AnswerButton, PRESSED_LOOK},
    key::Key,
    list_state::ListState,
};
use list_screen::{listed, push, question_prompt, shown_at_size, shown_state_with, state_with};
use serde_json::json;

const NOT_QUIET: &str = "Too early. Press the key after 1 second without a key.";

fn answer_of(action: Option<Action>) -> Option<Answer> {
    match action {
        Some(Action::Answer { id, answer }) => {
            assert_eq!(id, "1-1");
            Some(answer)
        }
        Some(other) => panic!("{other:?} is no answer"),
        None => None,
    }
}

fn after_quiet_time(now: Instant) -> Instant {
    now + Duration::from_secs(1)
}

fn selected_id(state: &ListState) -> Option<&str> {
    state.selected().map(|listed| listed.id.as_str())
}

#[test]
fn should_start_with_the_focus_on_the_list_where_enter_has_no_function() {
    let (mut state, later) = shown_state_with(vec![push()]);
    assert_eq!(state.focused_button(), None);
    assert_eq!(state.press(Key::Enter, later), None);
    assert_eq!(state.notice(), Some("Key Enter has no function"));
    assert_eq!(state.answer_of("1-1"), None);
}

#[test]
fn should_move_the_focus_between_the_list_and_the_last_focused_button_with_tab() {
    let (mut state, later) = shown_state_with(vec![push()]);
    for (key, focused) in [
        (Key::Tab, Some(AnswerButton::Approve)),
        (Key::Tab, None),
        (Key::BackTab, Some(AnswerButton::Approve)),
        (Key::BackTab, None),
        (Key::Right, Some(AnswerButton::Decline)),
        (Key::Tab, None),
        (Key::Tab, Some(AnswerButton::Decline)),
        (Key::BackTab, None),
        (Key::BackTab, Some(AnswerButton::Decline)),
    ] {
        assert_eq!(state.press(key.clone(), later), None, "{key:?}");
        assert_eq!(state.focused_button(), focused, "{key:?}");
        assert_eq!(state.notice(), None, "{key:?}");
    }
}

#[test]
fn should_focus_approve_with_left_and_decline_with_right() {
    let (mut state, later) = shown_state_with(vec![push()]);
    for (key, focused) in [
        (Key::Right, AnswerButton::Decline),
        (Key::Right, AnswerButton::Decline),
        (Key::Left, AnswerButton::Approve),
        (Key::Left, AnswerButton::Approve),
    ] {
        state.press(key.clone(), later);
        assert_eq!(state.focused_button(), Some(focused), "{key:?}");
    }
}

#[test]
fn should_move_the_focus_back_to_the_list_only_when_a_key_selects_another_prompt() {
    let second = listed("1-2", "agent", "Bash", &json!({ "command": "ls" }), None);
    let decline = Some(AnswerButton::Decline);
    for (first, key, selected, focused) in [
        ("1-1", Key::Down, "1-2", None),
        ("1-1", Key::Character('j'), "1-2", None),
        ("1-2", Key::Up, "1-1", None),
        ("1-2", Key::Character('k'), "1-1", None),
        ("1-1", Key::Up, "1-1", decline),
        ("1-1", Key::Character('k'), "1-1", decline),
        ("1-2", Key::Down, "1-2", decline),
        ("1-2", Key::Character('j'), "1-2", decline),
    ] {
        let (mut state, later) = shown_state_with(vec![push(), second.clone()]);
        if first == "1-2" {
            state.press(Key::Down, later);
        }
        state.press(Key::Right, later);
        state.press(key.clone(), later);
        assert_eq!(selected_id(&state), Some(selected), "{first} {key:?}");
        assert_eq!(state.focused_button(), focused, "{first} {key:?}");
    }
}

#[test]
fn should_move_the_focus_back_to_the_list_when_the_selected_prompt_leaves() {
    let second = listed("1-2", "agent", "Bash", &json!({ "command": "ls" }), None);
    let third = listed("1-3", "agent", "Bash", &json!({ "command": "ls" }), None);
    let (mut state, later) = shown_state_with(vec![push(), second.clone()]);
    state.press(Key::Right, later);
    state.refresh(vec![push(), second.clone(), third], later);
    assert_eq!(state.focused_button(), Some(AnswerButton::Decline));
    state.refresh(vec![second], later);
    assert_eq!(selected_id(&state), Some("1-2"));
    assert_eq!(state.focused_button(), None);
    let after_the_quiet_time = later + Duration::from_secs(3);
    assert_eq!(state.press(Key::Enter, after_the_quiet_time), None);
    assert_eq!(state.notice(), Some("Key Enter has no function"));
    assert_eq!(state.answer_of("1-2"), None);
}

#[test]
fn should_press_the_focused_button_with_enter_only_after_the_quiet_time() {
    for (focus_key, answer) in [
        (Key::Left, Answer::ALLOW),
        (Key::Right, Answer::Deny { message: None }),
    ] {
        let (mut state, later) = shown_state_with(vec![push()]);
        state.press(focus_key, later);
        let early = later + Duration::from_millis(999);
        assert_eq!(state.press(Key::Enter, early), None);
        assert_eq!(state.notice(), Some(NOT_QUIET));
        assert_eq!(state.pressed_button(), None);
        let quiet = after_quiet_time(early);
        assert_eq!(answer_of(state.press(Key::Enter, quiet)), Some(answer));
        assert_eq!(state.pressed_button(), state.focused_button());
    }
}

#[test]
fn should_press_approve_with_a_and_decline_with_d_with_the_kept_message() {
    for (key, button) in [('a', AnswerButton::Approve), ('d', AnswerButton::Decline)] {
        let (mut state, later) = shown_state_with(vec![push()]);
        state.press(Key::Character('m'), later);
        state.press(Key::Character('x'), later);
        state.press(Key::Enter, later);
        assert_eq!(state.press(Key::Character(key), later), None);
        assert_eq!(state.pressed_button(), None);
        let answer = answer_of(state.press(Key::Character(key), after_quiet_time(later)));
        let message = Some("x".to_owned());
        let expected = match button {
            AnswerButton::Approve => Answer::Allow {
                answers: None,
                message,
            },
            AnswerButton::Decline => Answer::Deny { message },
        };
        assert_eq!(answer, Some(expected));
        assert_eq!(state.pressed_button(), Some(button));
        assert_eq!(state.focused_button(), None);
    }
}

#[test]
fn should_end_the_pressed_look_after_its_time_and_at_another_selection() {
    let second = listed("1-2", "agent", "Bash", &json!({ "command": "ls" }), None);
    let (mut state, later) = shown_state_with(vec![push(), second.clone()]);
    state.press(Key::Character('a'), later);
    assert_eq!(state.pressed_button(), Some(AnswerButton::Approve));
    state.update_pressed_look(later + PRESSED_LOOK);
    assert_eq!(state.pressed_button(), None);
    let (mut state, later) = shown_state_with(vec![push(), second.clone()]);
    state.press(Key::Character('a'), later);
    state.refresh(vec![second], later);
    state.update_pressed_look(later);
    assert_eq!(state.pressed_button(), None);
}

#[test]
fn should_keep_enter_for_an_open_message() {
    let (mut state, later) = shown_state_with(vec![push()]);
    state.press(Key::Left, later);
    state.press(Key::Character('m'), later);
    state.press(Key::Character('x'), later);
    assert_eq!(state.press(Key::Enter, after_quiet_time(later)), None);
    assert_eq!(state.message(), None);
    assert_eq!(state.kept_message(), Some("x"));
    assert_eq!(state.answer_of("1-1"), None);
    assert_eq!(state.pressed_button(), None);
}

#[test]
fn should_keep_enter_and_the_focus_keys_for_a_question_dialog() {
    let permission = listed("2-1", "agent", "Bash", &json!({ "command": "ls" }), None);
    let (mut state, later) = state_with(vec![question_prompt(), permission]);
    state.press(Key::Down, later);
    shown_at_size(&mut state, 80, 24);
    state.press(Key::Left, later);
    state.press(Key::Up, later);
    assert_eq!(state.focused_button(), None);
    shown_at_size(&mut state, 80, 24);
    state.press(Key::Character('2'), later);
    assert_eq!(state.press(Key::Enter, after_quiet_time(later)), None);
    assert_eq!(
        state.question_draft().map(|draft| draft.position()),
        Some((2, 2))
    );
    for (key, name) in [
        (Key::Left, "Left"),
        (Key::Right, "Right"),
        (Key::Tab, "Tab"),
        (Key::BackTab, "BackTab"),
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
fn should_keep_enter_for_the_own_answer_to_a_question() {
    let (mut state, later) = shown_state_with(vec![question_prompt()]);
    state.press(Key::Character('t'), later);
    state.press(Key::Character('x'), later);
    assert_eq!(state.press(Key::Enter, after_quiet_time(later)), None);
    assert_eq!(state.question_text(), None);
    let own = state.question_draft();
    assert_eq!(own.as_ref().and_then(|draft| draft.own_answer()), Some("x"));
}

#[test]
fn should_name_the_focus_keys_while_no_prompt_waits() {
    let (mut state, later) = shown_state_with(Vec::new());
    for (key, name) in [(Key::Tab, "Tab"), (Key::Right, "Right")] {
        assert_eq!(state.press(key, later), None);
        assert_eq!(
            state.notice(),
            Some(format!("Key {name} has no function").as_str())
        );
    }
    assert_eq!(state.focused_button(), None);
    let mut empty = ListState::default();
    assert_eq!(empty.press(Key::Enter, later), None);
    assert_eq!(empty.notice(), Some("Key Enter has no function"));
}

#[test]
fn should_start_the_quiet_time_at_each_focus_key() {
    for key in [Key::Tab, Key::BackTab, Key::Left, Key::Right] {
        let (mut state, later) = shown_state_with(vec![push()]);
        state.press(key.clone(), later);
        assert!(state.focused_button().is_some(), "{key:?}");
        let early = later + Duration::from_millis(999);
        assert_eq!(state.press(Key::Character('a'), early), None, "{key:?}");
        assert_eq!(state.notice(), Some(NOT_QUIET), "{key:?}");
    }
}
