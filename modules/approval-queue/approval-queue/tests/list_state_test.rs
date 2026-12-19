mod key_taps;
mod list_state_setup;

use std::time::Instant;

use approval_queue::{
    action::Action, action::Response as Answer, key::Key, list_state::SAME_KEY_WINDOW,
};
use key_taps::answer_without_release;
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
fn should_answer_the_selected_entry() {
    let start = Instant::now();
    for (key, given) in [('a', Answer::ALLOW), ('d', Answer::Deny { message: None })] {
        let mut state = state_with(&["1-1", "2-1"], start);
        assert_answers(
            answer_without_release(&mut state, Key::Character(key), start),
            "1-1",
            given.clone(),
        );
        assert_eq!(state.notice(), None);
        assert_eq!(state.answer_of("1-1"), Some(&given));
        assert_eq!(state.answer_of("2-1"), None);
    }
}

#[test]
fn should_start_the_quiet_time_of_q_again_at_each_refused_q() {
    let start = Instant::now();
    let mut state = state_with(&["1-1"], start);
    for pressed_after in [999, 1500, 2499] {
        assert_eq!(
            state.press(Key::Character('q'), start + milliseconds(pressed_after)),
            None
        );
        assert_eq!(
            state.notice(),
            Some("Too early. Press the key after 1 second without a key.")
        );
    }
    assert_eq!(
        state.press(Key::Character('q'), start + milliseconds(3499)),
        Some(Action::Quit)
    );
}

#[test]
fn should_take_no_answer_for_the_next_entry_from_the_same_key_within_0_7_seconds() {
    let start = Instant::now();
    let mut state = state_with(&["1-1", "2-1"], start);
    assert_eq!(
        state.press(Key::Character('a'), start + milliseconds(2000)),
        None
    );
    state.refresh(entries(&["2-1"]), start + milliseconds(2100));
    assert_eq!(selected_id(&state), Some("2-1"));
    assert_eq!(
        state.press(Key::Character('a'), start + milliseconds(2699)),
        None
    );
    assert_eq!(state.due_answer(start + milliseconds(3398)), None);
    assert_eq!(state.due_answer(start + milliseconds(3399)), None);
    assert_eq!(state.notice(), Some("No answer: the prompt left the queue"));
    assert_eq!(state.answer_of("2-1"), None);
    assert_answers(
        answer_without_release(&mut state, Key::Character('a'), start + milliseconds(4100)),
        "2-1",
        Answer::ALLOW,
    );
}

#[test]
fn should_start_the_quiet_time_of_q_s_and_u_at_each_key_outside_a_message() {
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
        for refused in ['q', 's', 'S', 'u'] {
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
            answer_without_release(&mut state, Key::Character('a'), later),
            selected,
            Answer::ALLOW,
        );
    }
}

#[test]
fn should_answer_another_entry_with_another_key_right_after_an_answer() {
    let start = Instant::now();
    let later = start + milliseconds(5000);
    let mut state = state_with(&["1-1", "2-1"], start);
    assert_eq!(state.press(Key::Character('a'), later), None);
    assert_eq!(state.press(Key::Down, later), None);
    assert_answers(state.take_fired_answer(), "1-1", Answer::ALLOW);
    assert_answers(
        answer_without_release(&mut state, Key::Character('d'), later + milliseconds(1)),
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
        answer_without_release(&mut state, Key::Character('a'), later),
        "1-1",
        Answer::ALLOW,
    );
    for key in ['a', 'd', 'm'] {
        let again = later + SAME_KEY_WINDOW;
        assert_eq!(state.press(Key::Character(key), again), None);
        assert_eq!(state.due_answer(again + SAME_KEY_WINDOW), None);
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
    assert!(answer_without_release(&mut state, Key::Character('a'), later).is_some());
    state.report_refused_answer("1-1", "Answer not stored");
    assert_eq!(state.answer_of("1-1"), None);
    assert_eq!(state.notice(), Some("Answer not stored"));
    assert_answers(
        answer_without_release(&mut state, Key::Character('d'), later + milliseconds(1000)),
        "1-1",
        Answer::Deny { message: None },
    );
}

#[test]
fn should_forget_the_answer_of_an_entry_that_left() {
    let start = Instant::now();
    let mut state = state_with(&["1-1", "2-1"], start);
    let answered =
        answer_without_release(&mut state, Key::Character('a'), start + milliseconds(5000));
    assert!(answered.is_some());
    assert_eq!(state.answer_of("1-1"), Some(&Answer::ALLOW));
    state.refresh(entries(&["2-1"]), start + milliseconds(5800));
    assert_eq!(state.answer_of("1-1"), None);
}

#[test]
fn should_answer_with_the_message_right_after_it_closed() {
    let start = Instant::now();
    let later = start + milliseconds(5000);
    let closed = later + milliseconds(2000);
    let mut state = state_with(&["1-1", "2-1"], start);
    state.press(Key::Character('m'), later);
    typed(&mut state, "no, read ", later);
    assert_eq!(state.press(Key::Enter, closed), None);
    assert_answers(
        answer_without_release(&mut state, Key::Character('a'), closed + milliseconds(1)),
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
        state.press(Key::Character('q'), later + milliseconds(999)),
        None
    );
    assert_eq!(state.answer_of("1-1"), None);
}

#[test]
fn should_start_the_quiet_time_of_q_but_not_of_a_when_the_window_gets_the_focus() {
    let start = Instant::now();
    let later = start + milliseconds(5000);
    let mut state = state_with(&["1-1"], start);
    state.gain_focus(later);
    assert_eq!(
        state.press(Key::Character('q'), later + milliseconds(999)),
        None
    );
    assert_answers(
        answer_without_release(&mut state, Key::Character('a'), later + milliseconds(999)),
        "1-1",
        Answer::ALLOW,
    );
}
