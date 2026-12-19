mod key_taps;
mod question_setup;

use std::time::Duration;

use approval_queue::{
    action::Action,
    action::Response as Answer,
    key::Key,
    list_state::{KEY_RELEASE_GRACE, SAME_KEY_WINDOW},
    listed_entry::ListedEntry,
};
use command_center_api::{ReadStatus, Selection};
use key_taps::answer_without_release;
use question_setup::{
    answered, asked, chosen, entry, press, question, state_with, two_questions, type_text,
};
use serde_json::json;

const SAME_KEY_DOWN: &str = "Same key within 0.7 s: release it first";

#[test]
fn should_read_the_questions_whose_longest_answer_the_queue_takes() {
    let longest = "x".repeat(500);
    let halves = ["x".repeat(249), "x".repeat(249)];
    let (mut state, mut time) = state_with(vec![asked(&[
        question("One?", &[&longest, &longest], false),
        question("Several?", &[&halves[0], &halves[1]], true),
    ])]);
    for key in ['2', '\n', '1', '2'] {
        if key == '\n' {
            state.press(Key::Enter, time);
        } else {
            state.press(Key::Character(key), time);
        }
    }
    time += Duration::from_secs(2);
    let Some(Action::Answer { answer, .. }) = answer_without_release(&mut state, Key::Enter, time)
    else {
        panic!("no answer");
    };
    assert_eq!(
        answer,
        Answer::Allow {
            answers: Some(vec![
                Selection {
                    choices: vec![1],
                    typed: None
                },
                Selection {
                    choices: vec![0, 1],
                    typed: None
                },
            ]),
            message: None
        }
    );
}

#[test]
fn should_mark_and_unmark_options_at_once_and_send_0_7_seconds_after_the_last_enter() {
    let (mut state, time) = state_with(vec![two_questions()]);
    state.gain_focus(time);
    for key in ['2', '1', '1', '2'] {
        assert_eq!(state.press(Key::Character(key), time), None);
        assert_eq!(state.notice(), None);
    }
    assert_eq!(state.press(Key::Enter, time), None);
    assert_eq!(state.question_draft().unwrap().position(), (2, 2));
    for key in ['1', '3', '1'] {
        state.press(Key::Character(key), time);
    }
    assert_eq!(state.press(Key::Enter, time), None);
    assert_eq!(state.notice(), Some(SAME_KEY_DOWN));
    assert_eq!(state.due_answer(time + SAME_KEY_WINDOW), None);
    let later = time + Duration::from_secs(1);
    let expected = chosen(&[1, 2], None);
    assert_eq!(state.press(Key::Enter, later), None);
    assert_eq!(state.answer_of("1-0"), None);
    assert_eq!(
        state.due_answer(later + SAME_KEY_WINDOW),
        Some(answered(&state, "1-0", expected.clone()))
    );
    assert_eq!(state.answer_of("1-0"), Some(&expected));
    assert_eq!(state.press(Key::Character('1'), later), None);
    assert_eq!(state.notice(), Some("The prompt has its answer"));
}

#[test]
fn should_keep_an_own_text_with_enter_and_send_it_with_the_last_enter() {
    let (mut state, time) = state_with(vec![asked(&[question("Why?", &["a"], false)])]);
    assert_eq!(state.press(Key::Character('t'), time), None);
    assert_eq!(state.question_text(), Some(""));
    type_text(&mut state, "a1dq", time);
    state.paste(" and\nmore", time);
    state.press(Key::Backspace, time);
    assert_eq!(state.question_text(), Some("a1dq and mor"));
    assert_eq!(state.press(Key::Enter, time), None);
    assert_eq!(state.question_text(), None);
    assert_eq!(state.answer_of("1-0"), None);
    assert_eq!(
        state.question_draft().unwrap().own_answer(),
        Some("a1dq and mor")
    );
    assert_eq!(state.press(Key::Enter, time), None);
    assert_eq!(state.notice(), Some(SAME_KEY_DOWN));
    assert_eq!(
        answer_without_release(&mut state, Key::Enter, time + Duration::from_secs(1)),
        Some(answered(
            &state,
            "1-0",
            Answer::Allow {
                answers: Some(vec![Selection {
                    choices: vec![],
                    typed: Some("a1dq and mor".into())
                }]),
                message: None
            }
        ))
    );
}

#[test]
fn should_go_back_at_escape_and_decline_as_a_permission_prompt() {
    let (mut state, time) = state_with(vec![two_questions()]);
    assert_eq!(state.press(Key::Escape, time), None);
    assert_eq!(state.notice(), Some("Key Esc has no function"));
    state.press(Key::Character('1'), time);
    state.press(Key::Enter, time);
    assert_eq!(state.question_draft().unwrap().position(), (2, 2));
    assert_eq!(state.press(Key::Escape, time), None);
    let draft = state.question_draft().unwrap();
    assert_eq!(draft.position(), (1, 2));
    assert!(draft.is_picked(0));
    assert_eq!(
        answer_without_release(&mut state, Key::Character('d'), time),
        Some(answered(&state, "1-0", Answer::Deny { message: None }))
    );
}

#[test]
fn should_keep_the_keys_of_a_prompt_without_questions() {
    let bash = entry("Bash", &json!({ "command": "ls" }));
    let unreadable = entry("AskUserQuestion", &json!({ "questions": [] }));
    for prompt in [bash, unreadable] {
        let (mut state, mut time) = state_with(vec![prompt]);
        assert_eq!(state.question_draft(), None);
        assert_eq!(press(&mut state, '1', &mut time), None);
        assert_eq!(state.notice(), Some("Key 1 has no function"));
        assert_eq!(press(&mut state, 'a', &mut time), None);
        assert_eq!(
            state.due_answer(time + SAME_KEY_WINDOW),
            Some(answered(&state, "1-0", Answer::ALLOW))
        );
    }
}

#[test]
fn should_keep_an_own_text_open_when_its_prompt_leaves() {
    let command = entry("Bash", &json!({ "command": "ls" }));
    let (mut state, mut time) = state_with(vec![two_questions(), command.clone()]);
    press(&mut state, 't', &mut time);
    state.press(Key::Character('x'), time);
    let left = || {
        vec![
            ListedEntry {
                id: "1-1".to_owned(),
                entry: command.clone(),
            }
            .prompt(ReadStatus::Initial)
            .unwrap(),
        ]
    };
    state.refresh(left(), time);
    assert_eq!(
        state.notice(),
        Some("The prompt left the queue. Esc closes the text.")
    );
    assert_eq!(press(&mut state, 'a', &mut time), None);
    assert_eq!(press(&mut state, '1', &mut time), None);
    assert_eq!(state.question_text(), Some("xa1"));
    state.paste("d\n", time);
    assert_eq!(state.question_text(), Some("xa1d "));
    assert_eq!(state.press(Key::Enter, time), None);
    assert_eq!(state.question_text(), None);
    assert_eq!(state.notice(), None);
    assert!(answer_without_release(&mut state, Key::Character('a'), time).is_some());
    assert_eq!(state.answer_of("1-1"), Some(&Answer::ALLOW));

    let (mut state, mut time) = state_with(vec![two_questions(), command.clone()]);
    press(&mut state, 't', &mut time);
    state.refresh(left(), time);
    assert_eq!(state.press(Key::Escape, time), None);
    assert_eq!(state.question_text(), None);
    press(&mut state, 'a', &mut time);
    assert_eq!(
        state.due_answer(time + SAME_KEY_WINDOW),
        Some(answered(&state, "1-1", Answer::ALLOW))
    );
}

#[test]
fn should_take_enter_as_down_after_it_closed_the_own_text_of_a_prompt_that_left() {
    let command = entry("Bash", &json!({ "command": "ls" }));
    let (mut state, mut time) = state_with(vec![two_questions(), command.clone()]);
    press(&mut state, 't', &mut time);
    let left = ListedEntry {
        id: "1-1".to_owned(),
        entry: command,
    }
    .prompt(ReadStatus::Initial)
    .unwrap();
    state.refresh(vec![left], time);
    assert_eq!(state.press(Key::Enter, time), None);
    assert_eq!(state.question_text(), None);
    let pressed = time + Duration::from_millis(300);
    assert_eq!(state.press(Key::Enter, pressed), None);
    assert_eq!(state.notice(), Some(SAME_KEY_DOWN));
    assert_eq!(
        state.selected().map(|listed| listed.target.id()),
        Some("1-1")
    );
    assert_eq!(state.until_due_answer(pressed), None);
    assert_eq!(state.due_answer(pressed + Duration::from_secs(5)), None);
    assert_eq!(state.answer_of("1-1"), None);
}

#[test]
fn should_send_the_kept_message_with_an_approval_a_decline_and_the_answers() {
    let command = entry("Bash", &json!({ "command": "ls" }));
    let (mut state, mut time) = state_with(vec![
        command.clone(),
        command,
        asked(&[question("Why?", &["a"], false)]),
    ]);
    for _ in 0..3 {
        assert_eq!(press(&mut state, 'm', &mut time), None);
        assert_eq!(state.message(), Some(""));
        type_text(&mut state, " use staging ", time);
        assert_eq!(state.press(Key::Enter, time), None);
        assert_eq!(state.message(), None);
        assert_eq!(state.kept_message(), Some("use staging"));
        state.press(Key::Character('j'), time);
    }
    let message = Some("use staging".to_owned());
    state.press(Key::Character('k'), time);
    state.press(Key::Character('k'), time);
    press(&mut state, 'a', &mut time);
    assert_eq!(
        state.due_answer(time + SAME_KEY_WINDOW),
        Some(answered(
            &state,
            "1-0",
            Answer::Allow {
                answers: None,
                message: message.clone(),
            }
        ))
    );
    press(&mut state, 'j', &mut time);
    press(&mut state, 'd', &mut time);
    assert_eq!(
        state.due_answer(time + SAME_KEY_WINDOW),
        Some(answered(&state, "1-1", Answer::Deny { message }))
    );
    press(&mut state, 'j', &mut time);
    press(&mut state, '1', &mut time);
    time += Duration::from_secs(2);
    assert_eq!(
        answer_without_release(&mut state, Key::Enter, time),
        Some(answered(&state, "1-2", chosen(&[0], Some("use staging"))))
    );
}

#[test]
fn should_open_the_kept_message_again_and_take_it_away_as_an_empty_text() {
    let (mut state, mut time) = state_with(vec![entry("Bash", &json!({ "command": "ls" }))]);
    state.press(Key::Character('m'), time);
    type_text(&mut state, "ad", time);
    assert_eq!(state.press(Key::Escape, time), None);
    assert_eq!(state.kept_message(), Some("ad"));
    assert_eq!(state.answer_of("1-0"), None);
    press(&mut state, 'm', &mut time);
    assert_eq!(state.message(), Some("ad"));
    state.press(Key::Backspace, time);
    state.press(Key::Backspace, time);
    state.press(Key::Enter, time);
    assert_eq!(state.kept_message(), None);
    assert_eq!(
        answer_without_release(&mut state, Key::Character('a'), time),
        Some(answered(&state, "1-0", Answer::ALLOW))
    );
}

#[test]
fn should_drop_the_message_of_a_prompt_that_left() {
    let command = entry("Bash", &json!({ "command": "ls" }));
    let (mut state, mut time) = state_with(vec![command.clone(), command.clone()]);
    state.press(Key::Character('m'), time);
    type_text(&mut state, "x", time);
    let second = || {
        vec![
            ListedEntry {
                id: "1-1".to_owned(),
                entry: command.clone(),
            }
            .prompt(ReadStatus::Initial)
            .unwrap(),
        ]
    };
    state.refresh(second(), time);
    assert_eq!(
        state.notice(),
        Some("The prompt left the queue. Esc closes the message.")
    );
    type_text(&mut state, "a", time);
    assert_eq!(state.message(), Some("xa"));
    assert_eq!(state.press(Key::Enter, time), None);
    assert_eq!(state.message(), None);
    assert_eq!(state.kept_message(), None);
    press(&mut state, 'a', &mut time);
    assert_eq!(
        state.due_answer(time + SAME_KEY_WINDOW),
        Some(answered(&state, "1-1", Answer::ALLOW))
    );
}

#[test]
fn should_keep_the_marks_and_the_message_after_a_refused_answer() {
    let (mut state, mut time) = state_with(vec![two_questions()]);
    press(&mut state, 'm', &mut time);
    type_text(&mut state, "note", time);
    state.press(Key::Enter, time);
    state.press(Key::Character('2'), time);
    time += Duration::from_secs(2);
    state.press(Key::Enter, time);
    state.press(Key::Character('1'), time);
    time += Duration::from_secs(2);
    assert!(answer_without_release(&mut state, Key::Enter, time).is_some());
    state.report_refused_answer("1-0", "Answer not stored");
    let draft = state.question_draft().unwrap();
    assert_eq!(draft.position(), (2, 2));
    assert!(draft.is_picked(0));
    assert_eq!(state.kept_message(), Some("note"));
    time += Duration::from_secs(2);
    assert_eq!(
        answer_without_release(&mut state, Key::Enter, time),
        Some(answered(&state, "1-0", chosen(&[1, 0], Some("note"))))
    );
}

#[test]
fn should_name_marks_and_an_own_answer_that_are_too_long_and_stay() {
    let label = "x".repeat(400);
    let (mut state, mut time) = state_with(vec![asked(&[
        question("Why?", &[&label], true),
        question("How?", &["a"], false),
    ])]);
    state.press(Key::Character('1'), time);
    press(&mut state, 't', &mut time);
    state.paste(&"y".repeat(200), time);
    state.press(Key::Enter, time);
    time += SAME_KEY_WINDOW;
    assert_eq!(state.press(Key::Enter, time), None);
    assert_eq!(
        state.notice(),
        Some("The marked options and the own answer are longer than 500 characters")
    );
    assert_eq!(state.question_draft().unwrap().position(), (1, 2));
}

#[test]
fn should_take_no_key_of_a_question_for_a_prompt_that_has_its_answer() {
    let (mut state, mut time) = state_with(vec![two_questions()]);
    state.press(Key::Character('1'), time);
    press(&mut state, 'd', &mut time);
    assert!(state.due_answer(time + SAME_KEY_WINDOW).is_some());
    for key in [Key::Enter, Key::Character('2'), Key::Character('t')] {
        time += Duration::from_secs(2);
        assert_eq!(state.press(key, time), None);
        assert_eq!(state.notice(), Some("The prompt has its answer"));
    }
    let draft = state.question_draft().unwrap();
    assert_eq!(draft.position(), (1, 2));
    assert!(draft.is_picked(0));
    assert_eq!(state.question_text(), None);
}

#[test]
fn should_send_the_answers_and_decline_a_question_at_the_key_release() {
    for (key, expected) in [
        (Key::Enter, chosen(&[0], None)),
        (Key::Character('d'), Answer::Deny { message: None }),
    ] {
        let (mut state, time) = state_with(vec![asked(&[question("Why?", &["a"], false)])]);
        state.expect_key_releases();
        state.release(&Key::Character('x'), time);
        state.press(Key::Character('1'), time);
        assert_eq!(state.press(key.clone(), time), None, "{key:?}");
        assert_eq!(state.pressed_button(), None, "{key:?}");
        assert_eq!(state.due_answer(time + SAME_KEY_WINDOW), None, "{key:?}");
        assert_eq!(state.answer_of("1-0"), None, "{key:?}");
        let released = time + Duration::from_secs(3);
        state.release(&key, released);
        assert_eq!(state.due_answer(released), None, "{key:?}");
        assert_eq!(
            state.due_answer(released + KEY_RELEASE_GRACE),
            Some(answered(&state, "1-0", expected)),
            "{key:?}"
        );
    }
}
