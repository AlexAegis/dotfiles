mod key_taps;
mod list_state_setup;

use std::time::{Duration, Instant};

use approval_queue::{action::Action, action::Response as Answer, key::Key, list_state::ListState};
use key_taps::answer_without_release;
use list_state_setup::{assert_answers, entries, milliseconds, selected_id, state_with, typed};

#[test]
fn should_move_the_selection_between_the_first_and_the_last_entry() {
    let start = Instant::now();
    let mut state = state_with(&["1-1", "2-1", "3-1"], start);
    for (key, selected) in [
        (Key::Up, "1-1"),
        (Key::Down, "2-1"),
        (Key::Character('j'), "3-1"),
        (Key::Down, "3-1"),
        (Key::Character('k'), "2-1"),
        (Key::Up, "1-1"),
    ] {
        assert_eq!(state.press(key, start), None);
        assert_eq!(selected_id(&state), Some(selected));
    }
}

#[test]
fn should_deny_with_the_message_that_the_owner_typed_and_kept() {
    let start = Instant::now();
    let later = start + milliseconds(5000);
    let mut state = state_with(&["1-1"], start);
    assert_eq!(state.press(Key::Character('m'), later), None);
    assert_eq!(state.message(), Some(""));
    typed(&mut state, " Use a branch, qadm x", later);
    assert_eq!(state.press(Key::Backspace, later), None);
    assert_eq!(state.press(Key::Backspace, later), None);
    assert_eq!(state.message(), Some(" Use a branch, qadm"));
    assert_eq!(state.press(Key::Enter, later), None);
    assert_eq!(state.message(), None);
    assert_eq!(state.kept_message(), Some("Use a branch, qadm"));
    assert_eq!(state.answer_of("1-1"), None);
    assert_answers(
        answer_without_release(&mut state, Key::Character('d'), later + milliseconds(1000)),
        "1-1",
        Answer::Deny {
            message: Some("Use a branch, qadm".to_owned()),
        },
    );
}

#[test]
fn should_keep_no_message_when_the_typed_text_is_blank() {
    let start = Instant::now();
    let later = start + milliseconds(5000);
    let mut state = state_with(&["1-1"], start);
    state.press(Key::Character('m'), later);
    typed(&mut state, "  ", later);
    assert_eq!(state.press(Key::Enter, later), None);
    assert_eq!(state.kept_message(), None);
    assert_answers(
        answer_without_release(&mut state, Key::Character('d'), later + milliseconds(1000)),
        "1-1",
        Answer::Deny { message: None },
    );
}

#[test]
fn should_open_the_message_at_once() {
    let start = Instant::now();
    let mut state = state_with(&["1-1", "2-1"], start);
    assert_eq!(state.press(Key::Character('m'), start), None);
    assert_eq!(state.notice(), None);
    assert_eq!(state.message(), Some(""));
}

#[test]
fn should_close_the_message_with_escape_and_keep_its_text() {
    let start = Instant::now();
    let later = start + milliseconds(5000);
    let closed = later + milliseconds(2000);
    let mut state = state_with(&["1-1", "2-1"], start);
    state.press(Key::Character('m'), later);
    typed(&mut state, "x", later);
    assert_eq!(state.press(Key::Escape, closed), None);
    assert_eq!(state.message(), None);
    assert_eq!(state.kept_message(), Some("x"));
    assert_eq!(state.press(Key::Down, closed), None);
    assert_eq!(state.kept_message(), None);
    assert_answers(
        answer_without_release(&mut state, Key::Character('a'), closed + milliseconds(1000)),
        "2-1",
        Answer::ALLOW,
    );
}

#[test]
fn should_keep_the_message_open_as_text_when_its_prompt_left() {
    let start = Instant::now();
    let later = start + milliseconds(5000);
    let end = later + milliseconds(5000);
    let mut state = state_with(&["1-1", "2-1"], start);
    state.press(Key::Character('m'), later);
    typed(&mut state, "No", later);
    state.refresh(entries(&["2-1"]), later);
    typed(&mut state, " and a d", end);
    assert_eq!(state.message(), Some("No and a d"));
    assert_eq!(
        state.notice(),
        Some("The prompt left the queue. Esc closes the message.")
    );
    assert_eq!(state.press(Key::Enter, end), None);
    assert_eq!(state.message(), None);
    assert_answers(
        answer_without_release(&mut state, Key::Character('a'), end),
        "2-1",
        Answer::ALLOW,
    );
}

#[test]
fn should_keep_the_message_at_500_characters_and_without_control_characters() {
    let start = Instant::now();
    let later = start + milliseconds(5000);
    let mut state = state_with(&["1-1"], start);
    state.press(Key::Character('m'), later);
    typed(&mut state, &"é".repeat(499), later);
    typed(&mut state, "\u{1b}\n", later);
    typed(&mut state, "xyz", later);
    assert_eq!(
        state.message(),
        Some(format!("{}x", "é".repeat(499)).as_str())
    );
}

#[test]
fn should_quit_on_q_outside_a_message() {
    let start = Instant::now();
    let mut state = state_with(&["1-1"], start);
    assert_eq!(
        state.press(Key::Character('q'), start + milliseconds(1000)),
        Some(Action::Quit)
    );
    assert_eq!(
        ListState::default().press(Key::Character('q'), start),
        Some(Action::Quit)
    );
}

#[test]
fn should_quit_on_the_interrupt_key_also_inside_a_message() {
    let start = Instant::now();
    let later = start + milliseconds(5000);
    let mut state = state_with(&["1-1"], start);
    assert_eq!(state.press(Key::Interrupt, start), Some(Action::Quit));
    state.press(Key::Character('m'), later);
    assert_eq!(state.press(Key::Character('q'), later), None);
    assert_eq!(state.message(), Some("q"));
    assert_eq!(state.press(Key::Interrupt, later), Some(Action::Quit));
}

#[test]
fn should_scroll_the_selected_entry_and_start_at_its_top_after_a_move() {
    let start = Instant::now();
    let mut state = state_with(&["1-1", "2-1"], start);
    state.limit_scroll(25);
    assert_eq!(state.scroll(), 0);
    state.press(Key::PageUp, start);
    assert_eq!(state.scroll(), 0);
    state.press(Key::PageDown, start);
    state.press(Key::PageDown, start);
    assert_eq!(state.scroll(), 20);
    state.press(Key::PageUp, start);
    assert_eq!(state.scroll(), 10);
    state.press(Key::Down, start);
    assert_eq!(state.scroll(), 0);
}

#[test]
fn should_scroll_no_further_than_the_last_line_of_the_selected_entry() {
    let start = Instant::now();
    let mut state = state_with(&["1-1"], start);
    state.press(Key::PageDown, start);
    assert_eq!(state.scroll(), 0);
    state.limit_scroll(25);
    for _ in 0..4 {
        state.press(Key::PageDown, start);
    }
    assert_eq!(state.scroll(), 25);
    state.limit_scroll(7);
    assert_eq!(state.scroll(), 7);
}

#[test]
fn should_mute_and_unmute_the_pings_after_the_quiet_time() {
    let start = Instant::now();
    let later = start + milliseconds(5000);
    for (key, action) in [
        ('s', Action::MutePings(Duration::from_secs(600))),
        ('S', Action::MutePings(Duration::from_secs(3600))),
        ('u', Action::UnmutePings),
    ] {
        let mut state = state_with(&["1-1"], start);
        assert_eq!(state.press(Key::Character(key), later), Some(action));
        assert_eq!(state.notice(), None);
        assert_eq!(
            state.press(Key::Character(key), later + milliseconds(999)),
            None
        );
        assert_eq!(
            state.notice(),
            Some("Too early. Press the key after 1 second without a key.")
        );
    }
}

#[test]
fn should_mute_the_pings_while_no_prompt_waits() {
    let start = Instant::now();
    let mut state = state_with(&[], start);
    assert_eq!(
        state.press(Key::Character('s'), start),
        Some(Action::MutePings(Duration::from_secs(600)))
    );
}

#[test]
fn should_name_a_key_without_a_function() {
    let start = Instant::now();
    let mut state = state_with(&["1-1"], start);
    for (key, notice) in [
        (Key::Character('x'), "Key x has no function"),
        (Key::Character('A'), "Key A has no function"),
        (Key::Character(' '), "Key space has no function"),
        (Key::Enter, "Key Enter has no function"),
        (Key::Escape, "Key Esc has no function"),
        (Key::Backspace, "Key Backspace has no function"),
        (Key::Other("Alt+a".to_owned()), "Key Alt+a has no function"),
    ] {
        state.press(key, start);
        assert_eq!(state.notice(), Some(notice));
    }
    state.press(Key::Down, start);
    assert_eq!(state.notice(), None);
}
