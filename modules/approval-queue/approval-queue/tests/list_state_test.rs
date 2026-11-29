mod list_state_setup;

use std::time::Instant;

use approval_queue::{answer::Answer, key::Key};
use list_state_setup::{assert_answers, entries, milliseconds, selected_id, state_with, typed};

#[test]
fn should_select_the_oldest_entry_at_first() {
    let state = state_with(&["1-1", "2-1"], Instant::now());
    assert_eq!(selected_id(&state), Some("1-1"));
    assert_eq!(state.selected_index(), Some(0));
}

#[test]
fn should_select_no_entry_of_an_empty_queue() {
    let start = Instant::now();
    let mut state = state_with(&[], start);
    assert_eq!(selected_id(&state), None);
    for key in ['a', 'd', 'm'] {
        assert_eq!(
            state.press(Key::Character(key), start + milliseconds(5000)),
            None
        );
        assert_eq!(state.notice(), Some("No prompt waits"));
    }
    assert_eq!(state.message(), None);
}

#[test]
fn should_keep_the_selection_while_other_entries_come_and_go() {
    let start = Instant::now();
    let mut state = state_with(&["1-1", "2-1", "3-1"], start);
    state.press(Key::Down, start);
    state.refresh(entries(&["2-1", "3-1", "4-1"]), start);
    assert_eq!(selected_id(&state), Some("2-1"));
    assert_eq!(state.selected_index(), Some(0));
    state.refresh(entries(&["0-1", "2-1"]), start);
    assert_eq!(selected_id(&state), Some("2-1"));
    assert_eq!(state.selected_index(), Some(1));
}

#[test]
fn should_answer_the_selected_entry_after_the_quiet_time() {
    let start = Instant::now();
    for (key, given) in [('a', Answer::ALLOW), ('d', Answer::Deny { message: None })] {
        let mut state = state_with(&["1-1", "2-1"], start);
        assert_eq!(
            state.press(Key::Character(key), start + milliseconds(999)),
            None
        );
        assert_eq!(
            state.notice(),
            Some("Too early. Press the key after 1 second without a key.")
        );
        assert_eq!(state.answer_of("1-1"), None);
        assert_answers(
            state.press(Key::Character(key), start + milliseconds(1999)),
            "1-1",
            given.clone(),
        );
        assert_eq!(state.notice(), None);
        assert_eq!(state.answer_of("1-1"), Some(&given));
        assert_eq!(state.answer_of("2-1"), None);
    }
}

#[test]
fn should_answer_at_the_first_key_after_the_quiet_time() {
    let start = Instant::now();
    let mut state = state_with(&["1-1"], start);
    assert_answers(
        state.press(Key::Character('a'), start + milliseconds(1000)),
        "1-1",
        Answer::ALLOW,
    );
}

#[test]
fn should_start_the_quiet_time_again_at_each_refused_key() {
    let start = Instant::now();
    let mut state = state_with(&["1-1"], start);
    for pressed_after in [999, 1500, 2499] {
        assert_eq!(
            state.press(Key::Character('a'), start + milliseconds(pressed_after)),
            None
        );
        assert_eq!(
            state.notice(),
            Some("Too early. Press the key after 1 second without a key.")
        );
    }
    assert_answers(
        state.press(Key::Character('a'), start + milliseconds(3499)),
        "1-1",
        Answer::ALLOW,
    );
}

#[test]
fn should_take_no_answer_for_the_next_entry_right_after_the_selected_one_left() {
    let start = Instant::now();
    let mut state = state_with(&["1-1", "2-1"], start);
    assert_answers(
        state.press(Key::Character('a'), start + milliseconds(2000)),
        "1-1",
        Answer::ALLOW,
    );
    state.refresh(entries(&["2-1"]), start + milliseconds(2100));
    assert_eq!(selected_id(&state), Some("2-1"));
    assert_eq!(
        state.press(Key::Character('a'), start + milliseconds(3099)),
        None
    );
    assert_eq!(state.answer_of("2-1"), None);
    assert_answers(
        state.press(Key::Character('a'), start + milliseconds(4099)),
        "2-1",
        Answer::ALLOW,
    );
}

#[test]
fn should_start_the_quiet_time_at_each_key_outside_a_message() {
    let start = Instant::now();
    let later = start + milliseconds(5000);
    for (key, selected) in [
        (Key::Down, "2-1"),
        (Key::Character('j'), "2-1"),
        (Key::Up, "1-1"),
        (Key::Character('k'), "1-1"),
        (Key::PageDown, "1-1"),
        (Key::PageUp, "1-1"),
        (Key::Character('x'), "1-1"),
        (Key::Enter, "1-1"),
        (Key::Escape, "1-1"),
        (Key::Backspace, "1-1"),
        (Key::Tab, "1-1"),
        (Key::BackTab, "1-1"),
        (Key::Left, "1-1"),
        (Key::Right, "1-1"),
        (Key::Other("Insert".to_owned()), "1-1"),
    ] {
        for refused in ['a', 'd', 'q', 's', 'S', 'u'] {
            let mut state = state_with(&["1-1", "2-1"], start);
            assert_eq!(state.press(key.clone(), later), None);
            assert_eq!(
                state.press(Key::Character(refused), later + milliseconds(999)),
                None,
                "{key:?} {refused}"
            );
            assert_eq!(state.message(), None, "{key:?} {refused}");
        }
        let mut state = state_with(&["1-1", "2-1"], start);
        state.press(key, later);
        assert_answers(
            state.press(Key::Character('a'), later + milliseconds(1000)),
            selected,
            Answer::ALLOW,
        );
    }
}

#[test]
fn should_take_no_answer_for_another_entry_right_after_an_answer() {
    let start = Instant::now();
    let later = start + milliseconds(5000);
    let mut state = state_with(&["1-1", "2-1"], start);
    assert_answers(
        state.press(Key::Character('a'), later),
        "1-1",
        Answer::ALLOW,
    );
    state.press(Key::Down, later);
    assert_eq!(
        state.press(Key::Character('a'), later + milliseconds(999)),
        None
    );
    assert_eq!(
        state.notice(),
        Some("Too early. Press the key after 1 second without a key.")
    );
    assert_answers(
        state.press(Key::Character('d'), later + milliseconds(1999)),
        "2-1",
        Answer::Deny { message: None },
    );
}

#[test]
fn should_answer_an_entry_one_time() {
    let start = Instant::now();
    let later = start + milliseconds(5000);
    let mut state = state_with(&["1-1"], start);
    assert_answers(
        state.press(Key::Character('a'), later),
        "1-1",
        Answer::ALLOW,
    );
    for key in ['a', 'd', 'm'] {
        assert_eq!(state.press(Key::Character(key), later), None);
        assert_eq!(state.notice(), Some("The prompt has its answer"));
    }
    assert_eq!(state.message(), None);
    assert_eq!(state.answer_of("1-1"), Some(&Answer::ALLOW));
}

#[test]
fn should_take_a_new_answer_after_the_queue_refused_one() {
    let start = Instant::now();
    let later = start + milliseconds(5000);
    let mut state = state_with(&["1-1"], start);
    state.press(Key::Character('a'), later);
    state.report_refused_answer("1-1", "Answer not stored");
    assert_eq!(state.answer_of("1-1"), None);
    assert_eq!(state.notice(), Some("Answer not stored"));
    assert_answers(
        state.press(Key::Character('d'), later + milliseconds(1000)),
        "1-1",
        Answer::Deny { message: None },
    );
}

#[test]
fn should_forget_the_answer_of_an_entry_that_left() {
    let start = Instant::now();
    let mut state = state_with(&["1-1", "2-1"], start);
    state.press(Key::Character('a'), start + milliseconds(5000));
    state.refresh(entries(&["2-1"]), start + milliseconds(5100));
    assert_eq!(state.answer_of("1-1"), None);
}

#[test]
fn should_take_no_answer_right_after_a_closed_message() {
    let start = Instant::now();
    let later = start + milliseconds(5000);
    let closed = later + milliseconds(2000);
    let mut state = state_with(&["1-1", "2-1"], start);
    state.press(Key::Character('m'), later);
    typed(&mut state, "no, read ", later);
    assert_eq!(state.press(Key::Enter, closed), None);
    assert_eq!(
        state.press(Key::Character('a'), closed + milliseconds(999)),
        None
    );
    assert_eq!(state.answer_of("1-1"), None);
    assert_answers(
        state.press(Key::Character('a'), closed + milliseconds(1999)),
        "1-1",
        Answer::Allow {
            answers: None,
            message: Some("no, read".to_owned()),
        },
    );
}

#[test]
fn should_add_pasted_text_to_the_message_on_one_line() {
    let start = Instant::now();
    let later = start + milliseconds(5000);
    let mut state = state_with(&["1-1", "2-1"], start);
    state.press(Key::Character('m'), later);
    state.paste("no, read\r\nja\td", later);
    assert_eq!(state.message(), Some("no, read  ja d"));
    assert_eq!(state.answer_of("1-1"), None);
    state.paste(&"x".repeat(600), later);
    assert_eq!(
        state.message().map(|message| message.chars().count()),
        Some(500)
    );
}

#[test]
fn should_take_pasted_text_outside_a_message_as_no_key() {
    let start = Instant::now();
    let later = start + milliseconds(5000);
    let mut state = state_with(&["1-1", "2-1"], start);
    state.paste("jadq", later);
    assert_eq!(selected_id(&state), Some("1-1"));
    assert_eq!(state.answer_of("1-1"), None);
    assert_eq!(state.message(), None);
    assert_eq!(
        state.notice(),
        Some("Pasted text is no answer. The m key opens a message.")
    );
    assert_eq!(
        state.press(Key::Character('a'), later + milliseconds(999)),
        None
    );
    assert_eq!(state.answer_of("1-1"), None);
}

#[test]
fn should_start_the_quiet_time_when_the_window_gets_the_focus() {
    let start = Instant::now();
    let later = start + milliseconds(5000);
    let mut state = state_with(&["1-1"], start);
    state.gain_focus(later);
    assert_eq!(
        state.press(Key::Character('a'), later + milliseconds(999)),
        None
    );
    let mut state = state_with(&["1-1"], start);
    state.gain_focus(later);
    assert_answers(
        state.press(Key::Character('a'), later + milliseconds(1000)),
        "1-1",
        Answer::ALLOW,
    );
}
