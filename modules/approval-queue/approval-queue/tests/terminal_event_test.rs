use std::time::{Duration, Instant};

use approval_queue::{
    action::Action,
    action::Response as Answer,
    entry::Entry,
    list_state::{ListState, SAME_KEY_WINDOW},
    listed_entry::ListedEntry,
    terminal_event::take_event,
};
use ratatui::crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};
use serde_json::Map;

fn listed(id: &str) -> command_center_api::Prompt {
    ListedEntry {
        id: id.to_owned(),
        entry: Entry {
            received: 0,
            user: "agent".to_owned(),
            user_is_verified: true,
            host: "claude-code".to_owned(),
            session: "0a1b".to_owned(),
            folder: "/home/agent".to_owned(),
            mode: "auto".to_owned(),
            tool: "Bash".to_owned(),
            title: None,
            title_pending: false,
            answer_format: approval_queue::request::AnswerFormat::Joined,
            input: Map::new(),
            reason: None,
            list_only: false,
            judge: None,
        },
    }
    .prompt(command_center_api::ReadStatus::Initial)
    .unwrap()
}

fn list_with_2_entries_and_a_time_after_its_quiet_time() -> (ListState, Instant) {
    let start = Instant::now();
    let mut state = ListState::default();
    state.refresh(vec![listed("1-1"), listed("2-1")], start);
    (state, start + Duration::from_secs(5))
}

fn key(code: KeyCode, modifiers: KeyModifiers) -> Event {
    Event::Key(KeyEvent::new(code, modifiers))
}

fn plain(character: char) -> Event {
    key(KeyCode::Char(character), KeyModifiers::NONE)
}

fn answer_after_press(state: &mut ListState, event: Event, at: Instant) -> Option<Action> {
    assert_eq!(take_event(state, event, at), None);
    state.due_answer(at + SAME_KEY_WINDOW)
}

#[test]
fn should_answer_on_a_plain_key() {
    let (mut state, now) = list_with_2_entries_and_a_time_after_its_quiet_time();
    assert_eq!(
        answer_after_press(&mut state, plain('a'), now),
        Some(Action::Answer {
            target: listed("1-1").target,
            answer: Answer::ALLOW
        })
    );
}

#[test]
fn should_take_pasted_text_as_no_key() {
    let (mut state, now) = list_with_2_entries_and_a_time_after_its_quiet_time();
    for text in ["a", "a\nd", "q", "m\n"] {
        assert_eq!(
            take_event(&mut state, Event::Paste(text.to_owned()), now),
            None
        );
    }
    assert_eq!(state.answer_of("1-1"), None);
    assert_eq!(state.message(), None);
    assert_eq!(
        state.notice(),
        Some("Pasted text is no answer. The m key opens a message.")
    );
}

#[test]
fn should_add_pasted_text_to_an_open_message() {
    let (mut state, now) = list_with_2_entries_and_a_time_after_its_quiet_time();
    assert_eq!(take_event(&mut state, plain('m'), now), None);
    assert_eq!(
        take_event(&mut state, Event::Paste("use a\nbranch".to_owned()), now),
        None
    );
    assert_eq!(state.message(), Some("use a branch"));
    assert_eq!(state.answer_of("1-1"), None);
}

#[test]
fn should_take_a_key_with_ctrl_as_no_answer() {
    let (mut state, now) = list_with_2_entries_and_a_time_after_its_quiet_time();
    for character in ['a', 'd', 'm', 'q'] {
        assert_eq!(
            take_event(
                &mut state,
                key(KeyCode::Char(character), KeyModifiers::CONTROL),
                now
            ),
            None
        );
    }
    assert_eq!(state.answer_of("1-1"), None);
    assert_eq!(state.message(), None);
}

#[test]
fn should_start_the_quiet_time_of_q_at_a_key_that_the_list_does_not_use() {
    for unused in [
        key(KeyCode::Char('d'), KeyModifiers::CONTROL),
        key(KeyCode::Insert, KeyModifiers::NONE),
    ] {
        let (mut state, now) = list_with_2_entries_and_a_time_after_its_quiet_time();
        assert_eq!(take_event(&mut state, unused, now), None);
        assert_eq!(
            take_event(&mut state, plain('q'), now + Duration::from_millis(999)),
            None
        );
        assert_eq!(
            state.notice(),
            Some("Too early. Press the key after 1 second without a key.")
        );
    }
}

#[test]
fn should_keep_a_key_that_the_list_does_not_use_out_of_a_message() {
    let (mut state, now) = list_with_2_entries_and_a_time_after_its_quiet_time();
    take_event(&mut state, plain('m'), now);
    for unused in [
        key(KeyCode::Char('d'), KeyModifiers::CONTROL),
        key(KeyCode::Insert, KeyModifiers::NONE),
    ] {
        assert_eq!(take_event(&mut state, unused, now), None);
    }
    assert_eq!(state.message(), Some(""));
}

#[test]
fn should_quit_on_ctrl_c() {
    let (mut state, now) = list_with_2_entries_and_a_time_after_its_quiet_time();
    assert_eq!(
        take_event(
            &mut state,
            key(KeyCode::Char('c'), KeyModifiers::CONTROL),
            now
        ),
        Some(Action::Quit)
    );
}

#[test]
fn should_take_no_key_from_another_event() {
    let (mut state, now) = list_with_2_entries_and_a_time_after_its_quiet_time();
    for event in [Event::FocusGained, Event::Resize(80, 24)] {
        assert_eq!(take_event(&mut state, event, now), None);
    }
    assert_eq!(state.notice(), None);
}

#[test]
fn should_quit_only_1_second_after_the_window_got_the_focus_but_answer_without_a_wait() {
    let (mut state, now) = list_with_2_entries_and_a_time_after_its_quiet_time();
    assert_eq!(take_event(&mut state, Event::FocusGained, now), None);
    assert_eq!(
        take_event(&mut state, plain('q'), now + Duration::from_millis(999)),
        None
    );
    let (mut state, now) = list_with_2_entries_and_a_time_after_its_quiet_time();
    take_event(&mut state, Event::FocusGained, now);
    assert_eq!(
        answer_after_press(&mut state, plain('a'), now + Duration::from_millis(1)),
        Some(Action::Answer {
            target: listed("1-1").target,
            answer: Answer::ALLOW
        })
    );
}

#[test]
fn should_answer_after_the_window_lost_the_focus() {
    let (mut state, now) = list_with_2_entries_and_a_time_after_its_quiet_time();
    assert_eq!(take_event(&mut state, Event::FocusLost, now), None);
    assert!(answer_after_press(&mut state, plain('a'), now).is_some());
}

#[test]
fn should_take_no_key_into_an_open_message_right_after_the_window_got_the_focus() {
    let (mut state, now) = list_with_2_entries_and_a_time_after_its_quiet_time();
    take_event(&mut state, plain('m'), now);
    take_event(&mut state, plain('x'), now);
    take_event(&mut state, Event::FocusGained, now);
    let enter = key(KeyCode::Enter, KeyModifiers::NONE);
    for (event, after) in [(plain('l'), 10), (plain('s'), 500), (enter.clone(), 1400)] {
        assert_eq!(
            take_event(&mut state, event, now + Duration::from_millis(after)),
            None
        );
        assert_eq!(state.message(), Some("x"));
        assert_eq!(
            state.notice(),
            Some("Too early. Press the key after 1 second without a key.")
        );
    }
    take_event(&mut state, plain('y'), now + Duration::from_millis(2400));
    assert_eq!(state.message(), Some("xy"));
    assert_eq!(
        take_event(&mut state, enter, now + Duration::from_millis(2500)),
        None
    );
    assert_eq!(state.kept_message(), Some("xy"));
    assert_eq!(
        answer_after_press(&mut state, plain('d'), now + Duration::from_millis(3500)),
        Some(Action::Answer {
            target: listed("1-1").target,
            answer: Answer::Deny {
                message: Some("xy".to_owned())
            }
        })
    );
}

#[test]
fn should_take_the_keys_of_a_message_at_once_without_a_new_focus() {
    let (mut state, now) = list_with_2_entries_and_a_time_after_its_quiet_time();
    take_event(&mut state, plain('m'), now);
    take_event(&mut state, plain('x'), now);
    take_event(&mut state, plain('y'), now);
    assert_eq!(state.message(), Some("xy"));
}

#[test]
fn should_take_no_pasted_text_into_an_open_message_right_after_the_window_got_the_focus() {
    let (mut state, now) = list_with_2_entries_and_a_time_after_its_quiet_time();
    take_event(&mut state, plain('m'), now);
    take_event(&mut state, plain('x'), now);
    take_event(&mut state, Event::FocusGained, now);
    let paste = Event::Paste("rm -r build".to_owned());
    take_event(&mut state, paste.clone(), now + Duration::from_millis(500));
    assert_eq!(state.message(), Some("x"));
    assert_eq!(
        state.notice(),
        Some("Too early. Press the key after 1 second without a key.")
    );
    take_event(&mut state, paste, now + Duration::from_millis(1500));
    assert_eq!(state.message(), Some("xrm -r build"));
    assert_eq!(state.notice(), None);
}

#[test]
fn should_say_too_early_for_esc_right_after_a_new_focus_when_the_prompt_of_the_message_left() {
    let (mut state, now) = list_with_2_entries_and_a_time_after_its_quiet_time();
    take_event(&mut state, plain('m'), now);
    state.refresh(vec![listed("2-1")], now);
    assert_eq!(
        state.notice(),
        Some("The prompt left the queue. Esc closes the message.")
    );
    take_event(&mut state, Event::FocusGained, now);
    let escape = key(KeyCode::Esc, KeyModifiers::NONE);
    take_event(&mut state, escape.clone(), now + Duration::from_millis(10));
    assert_eq!(state.message(), Some(""));
    assert_eq!(
        state.notice(),
        Some("Too early. Press the key after 1 second without a key.")
    );
    take_event(&mut state, escape, now + Duration::from_millis(1010));
    assert_eq!(state.message(), None);
}
