mod list_state_setup;

use std::time::Instant;

use approval_queue::{action::Action, answer::Answer, key::Key};
use list_state_setup::{
    assert_answers, entries, milliseconds, selected_id, state_with, type_at_5_keys_per_second,
};

#[test]
fn should_send_no_answer_from_text_typed_at_5_keys_per_second() {
    let start = Instant::now();
    let later = start + milliseconds(5000);
    for (text, kept) in [
        ("read the docs and add a test", None),
        ("remember me, a madam\n", Some("ember me, a madam")),
        ("the queue", None),
        ("ja, ja, da da da", None),
        ("kjkjkjkjkja", None),
    ] {
        let mut waiting = vec!["1-1", "2-1", "3-1"];
        let mut state = state_with(&waiting, start);
        let (actions, last) = type_at_5_keys_per_second(&mut state, &mut waiting, text, later);
        assert_eq!(actions, [], "{text}");
        assert_eq!(state.message(), None, "{text}");
        assert_eq!(
            state.press(Key::Character('a'), last + milliseconds(999)),
            None,
            "{text}"
        );
        assert_eq!(state.kept_message(), kept, "{text}");
        let selected = selected_id(&state).map(str::to_owned);
        assert_answers(
            state.press(Key::Character('a'), last + milliseconds(1999)),
            selected.as_deref().unwrap_or_default(),
            Answer::Allow {
                answers: None,
                message: kept.map(str::to_owned),
            },
        );
    }
}

#[test]
fn should_answer_one_prompt_at_most_from_text_that_starts_with_a_key_of_the_list() {
    let start = Instant::now();
    let later = start + milliseconds(5000);
    for (text, answered, answer, open_message) in [
        ("add a test and add a doc", "1-1", Answer::ALLOW, None),
        (
            "do a dance, madam",
            "1-1",
            Answer::Deny { message: None },
            Some("adam"),
        ),
        ("ajkjkjkjkjkja", "1-1", Answer::ALLOW, None),
        ("dada", "1-1", Answer::Deny { message: None }, None),
    ] {
        let mut waiting = vec!["1-1", "2-1", "3-1"];
        let mut state = state_with(&waiting, start);
        let (actions, _) = type_at_5_keys_per_second(&mut state, &mut waiting, text, later);
        assert_eq!(
            actions,
            [Action::Answer {
                id: answered.to_owned(),
                answer
            }],
            "{text}"
        );
        assert_eq!(state.message(), open_message, "{text}");
    }
}

#[test]
fn should_send_no_answer_from_text_that_starts_on_an_empty_queue() {
    let start = Instant::now();
    let mut state = state_with(&[], start);
    assert_eq!(state.press(Key::Character('m'), start), None);
    assert_eq!(state.notice(), Some("No prompt waits"));
    let mut waiting = vec!["1-1", "2-1"];
    state.refresh(entries(&waiting), start + milliseconds(100));
    let (actions, last) = type_at_5_keys_per_second(
        &mut state,
        &mut waiting,
        "adamadamadam\n",
        start + milliseconds(200),
    );
    assert_eq!(actions, []);
    assert_eq!(state.message(), None);
    assert_eq!(state.kept_message(), Some("adamadam"));
    assert_answers(
        state.press(Key::Character('a'), last + milliseconds(1000)),
        "1-1",
        Answer::Allow {
            answers: None,
            message: Some("adamadam".to_owned()),
        },
    );
}

#[test]
fn should_quit_on_q_after_the_typed_text_stopped() {
    let start = Instant::now();
    let mut state = state_with(&["1-1"], start);
    assert_eq!(state.press(Key::Character('x'), start), None);
    assert_eq!(
        state.press(Key::Character('q'), start + milliseconds(999)),
        None
    );
    assert_eq!(
        state.notice(),
        Some("Too early. Press the key after 1 second without a key.")
    );
    assert_eq!(
        state.press(Key::Character('q'), start + milliseconds(1998)),
        None
    );
    assert_eq!(
        state.press(Key::Character('q'), start + milliseconds(2998)),
        Some(Action::Quit)
    );
}
