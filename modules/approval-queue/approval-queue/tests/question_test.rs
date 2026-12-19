mod question_setup;

use std::time::Duration;

use approval_queue::{
    answer::Answer,
    entry::Entry,
    key::Key,
    listed_entry::ListedEntry,
    question::questions_of,
    question_draft::{QuestionDraft, Step},
};
use question_setup::{allow, asked, entry, press, question, state_with, two_questions, type_text};
use serde_json::{Value, json};

#[test]
fn should_read_the_questions_of_a_question_prompt() {
    let questions = questions_of(&two_questions()).unwrap();
    assert_eq!(questions.len(), 2);
    assert_eq!(questions[0].question, "Which library?");
    assert_eq!(questions[0].header, "Pick");
    assert_eq!(questions[0].options[1].label, "luxon");
    assert_eq!(questions[0].options[1].description, "about luxon");
    assert!(!questions[0].multi_select);
    assert!(questions[1].multi_select);
    let bare = asked(&[json!({ "question": "Why?" })]);
    assert_eq!(questions_of(&bare).unwrap()[0].options, []);
    let nine: Vec<String> = (1..=9).map(|number| number.to_string()).collect();
    let nine: Vec<&str> = nine.iter().map(String::as_str).collect();
    let four: Vec<Value> = (0..4)
        .map(|number| question(&format!("Q{number}?"), &nine, false))
        .collect();
    assert_eq!(questions_of(&asked(&four)).unwrap().len(), 4);
}

#[test]
fn should_read_no_questions_that_the_list_cannot_answer() {
    let one = question("Why?", &["a"], false);
    let many_options: Vec<String> = (0..10).map(|number| number.to_string()).collect();
    let many_options: Vec<&str> = many_options.iter().map(String::as_str).collect();
    let five: Vec<Value> = (0..5)
        .map(|number| question(&format!("Q{number}?"), &["a"], false))
        .collect();
    for input in [
        json!({}),
        json!({ "questions": [] }),
        json!({ "questions": "Why?" }),
        json!({ "questions": [{ "header": "no text" }] }),
        json!({ "questions": [question("", &["a"], false)] }),
        json!({ "questions": [question("Why?", &[""], false)] }),
        json!({ "questions": [one.clone(), one.clone()] }),
        json!({ "questions": [question("Why?", &many_options, false)] }),
        json!({ "questions": five }),
        json!({ "questions": [question("Why?", &["yes\u{1b}[2J"], false)] }),
        json!({ "questions": [question("Why?", &[&"x".repeat(501)], false)] }),
        json!({ "questions": [question("Why?", &[&"x".repeat(249), &"x".repeat(250)], true)] }),
    ] {
        assert_eq!(
            questions_of(&entry("AskUserQuestion", &input)),
            None,
            "{input}"
        );
    }
    let other_tool = entry("Bash", &json!({ "questions": [one] }));
    assert_eq!(questions_of(&other_tool), None);
}

const TOO_EARLY: &str = "Too early. Press the key after 1 second without a key.";

fn draft_of(entry: &Entry) -> QuestionDraft {
    QuestionDraft::new("1-0".to_owned(), questions_of(entry).unwrap())
}

#[test]
fn should_mark_one_option_of_a_question_with_one_answer_and_stay() {
    let mut draft = draft_of(&two_questions());
    assert!(!draft.pick(0));
    assert!(!draft.pick(3));
    assert!(draft.pick(1));
    assert!(draft.pick(2));
    assert!(!draft.is_picked(0));
    assert!(draft.is_picked(1));
    assert_eq!(draft.position(), (1, 2));
    assert!(draft.pick(2));
    assert!(!draft.is_picked(1));
    assert!(matches!(draft.go_on(), Step::Refused(_)));
    assert_eq!(draft.position(), (1, 2));
}

#[test]
fn should_answer_a_question_with_several_answers_by_its_marked_options_in_their_order() {
    let mut draft = draft_of(&two_questions());
    draft.pick(1);
    assert_eq!(draft.go_on(), Step::Next);
    assert!(draft.is_at_last());
    assert!(matches!(draft.go_on(), Step::Refused(_)));
    for number in [3, 1, 2, 2] {
        assert!(draft.pick(number));
    }
    draft.open_text();
    for character in " own ".chars() {
        draft.push(character);
    }
    draft.keep_text();
    assert_eq!(draft.own_answer(), Some("own"));
    assert_eq!(
        draft.go_on(),
        Step::Finished(vec![
            command_center_api::Selection {
                choices: vec![0],
                typed: None
            },
            command_center_api::Selection {
                choices: vec![0, 2],
                typed: Some("own".into())
            },
        ])
    );
}

#[test]
fn should_keep_an_own_text_as_the_one_answer_of_a_question() {
    let mut draft = draft_of(&two_questions());
    draft.pick(1);
    draft.open_text();
    for character in "dayjs\u{1b}".chars() {
        draft.push(character);
    }
    draft.close_text();
    assert_eq!(draft.own_answer(), None);
    assert!(draft.is_picked(0));
    draft.open_text();
    for _ in 0..600 {
        draft.push('é');
    }
    assert_eq!(draft.text().unwrap().chars().count(), 500);
    draft.keep_text();
    assert!(!draft.is_picked(0));
    draft.open_text();
    assert_eq!(draft.text().unwrap().chars().count(), 500);
    for _ in 0..500 {
        draft.pop();
    }
    draft.push(' ');
    draft.keep_text();
    assert_eq!(draft.own_answer(), None);
    assert!(matches!(draft.go_on(), Step::Refused(_)));
    draft.open_text();
    draft.push('x');
    draft.keep_text();
    draft.pick(2);
    assert_eq!(draft.own_answer(), None);
    assert!(draft.is_picked(1));
}

#[test]
fn should_refuse_marks_and_an_own_answer_that_are_longer_than_the_longest_answer() {
    let label = "x".repeat(400);
    let mut draft = draft_of(&asked(&[question("Why?", &[&label], true)]));
    draft.pick(1);
    draft.open_text();
    for _ in 0..200 {
        draft.push('y');
    }
    draft.keep_text();
    assert_eq!(
        draft.go_on(),
        Step::Refused("The marked options and the own answer are longer than 500 characters")
    );
}

#[test]
fn should_go_back_to_the_question_before_and_keep_its_marks() {
    let mut draft = draft_of(&two_questions());
    assert!(!draft.go_back());
    draft.pick(2);
    draft.go_on();
    draft.pick(1);
    assert_eq!(
        draft.answered().collect::<Vec<_>>(),
        [("Which library?", "luxon".to_owned())]
    );
    assert!(draft.go_back());
    assert_eq!(draft.position(), (1, 2));
    assert!(draft.is_picked(1));
    assert_eq!(draft.answered().count(), 0);
    draft.go_on();
    assert!(draft.is_picked(0));
}

#[test]
fn should_not_go_on_from_a_question_without_a_mark() {
    let (mut state, mut time) = state_with(vec![two_questions()]);
    time += Duration::from_secs(2);
    assert_eq!(state.press(Key::Enter, time), None);
    assert_eq!(
        state.notice(),
        Some("Mark an option with its number first, or give an own answer with t")
    );
    assert_eq!(state.question_draft().unwrap().position(), (1, 2));
    press(&mut state, '7', &mut time);
    assert_eq!(
        state.notice(),
        Some("The question has no option with this number")
    );
}

#[test]
fn should_close_an_own_text_with_escape_without_a_change() {
    let (mut state, time) = state_with(vec![asked(&[question("Why?", &["a"], false)])]);
    state.press(Key::Character('1'), time);
    assert_eq!(state.press(Key::Character('t'), time), None);
    assert_eq!(state.notice(), None);
    type_text(&mut state, "x", time);
    assert_eq!(state.question_text(), Some("x"));
    assert_eq!(state.press(Key::Escape, time), None);
    assert_eq!(state.question_text(), None);
    let draft = state.question_draft().unwrap();
    assert_eq!(draft.own_answer(), None);
    assert!(draft.is_picked(0));
}

#[test]
fn should_name_the_keys_of_a_question_and_not_allow_it_with_a() {
    let (mut state, mut time) = state_with(vec![two_questions()]);
    assert_eq!(press(&mut state, 'a', &mut time), None);
    assert_eq!(
        state.notice(),
        Some(
            "A question takes an answer: a number marks an option, t opens a text, Enter goes on."
        )
    );
    assert_eq!(state.answer_of("1-0"), None);
}

#[test]
fn should_take_no_key_in_an_open_own_text_right_after_a_new_focus() {
    let (mut state, mut time) = state_with(vec![asked(&[question("Why?", &["a"], false)])]);
    state.press(Key::Character('t'), time);
    state.press(Key::Character('x'), time);
    state.gain_focus(time);
    time += Duration::from_millis(10);
    assert_eq!(state.press(Key::Enter, time), None);
    assert_eq!(state.notice(), Some(TOO_EARLY));
    state.paste("y", time);
    assert_eq!(state.question_text(), Some("x"));
    time += Duration::from_secs(2);
    state.press(Key::Character('z'), time);
    assert_eq!(state.question_text(), Some("xz"));
}

#[test]
fn should_keep_the_marks_of_each_prompt_and_drop_them_when_the_prompt_leaves() {
    let (mut state, time) = state_with(vec![two_questions(), two_questions()]);
    state.press(Key::Character('1'), time);
    state.press(Key::Enter, time);
    state.press(Key::Character('j'), time);
    state.press(Key::Character('2'), time);
    assert_eq!(state.question_draft().unwrap().position(), (1, 2));
    state.press(Key::Character('k'), time);
    let first = state.question_draft().unwrap();
    assert_eq!(first.id(), "1-0");
    assert_eq!(first.position(), (2, 2));
    let both = ["1-0", "1-1"].map(|id| {
        ListedEntry {
            id: id.to_owned(),
            entry: two_questions(),
        }
        .prompt(command_center_api::ReadStatus::Initial)
        .unwrap()
    });
    state.refresh(both[1..].to_vec(), time);
    state.refresh(both.to_vec(), time);
    state.press(Key::Character('k'), time);
    assert_eq!(state.question_draft().unwrap().id(), "1-0");
    assert_eq!(state.question_draft().unwrap().position(), (1, 2));
    state.press(Key::Character('j'), time);
    assert!(state.question_draft().unwrap().is_picked(1));
}

#[test]
fn should_show_another_question_from_the_top_of_the_pane() {
    let (mut state, time) = state_with(vec![two_questions()]);
    state.limit_scroll(30);
    state.press(Key::PageDown, time);
    state.press(Key::Character('1'), time);
    assert_eq!(state.scroll(), 10);
    state.press(Key::Enter, time);
    assert_eq!(state.scroll(), 0);
    state.press(Key::PageDown, time);
    state.press(Key::Character('3'), time);
    assert_eq!(state.scroll(), 10);
    state.press(Key::Escape, time);
    assert_eq!(state.scroll(), 0);
}

#[test]
fn should_name_the_text_key_for_pasted_text_on_a_question() {
    let (mut state, time) = state_with(vec![two_questions()]);
    state.paste("1", time);
    assert_eq!(
        state.notice(),
        Some("Pasted text is no answer. The t key opens a text.")
    );
    assert!(!state.question_draft().unwrap().is_picked(0));
}

#[test]
fn should_check_the_answers_and_the_message_of_an_allow() {
    let allow = |pairs: &[(&str, &str)]| allow(pairs, None);
    assert!(Answer::ALLOW.check().is_ok());
    assert!(allow(&[("Why?", "a, b")]).check().is_ok());
    assert!(allow(&[]).check().is_err());
    assert!(allow(&[("Why?", "")]).check().is_err());
    assert!(allow(&[("Why?", "a\nb")]).check().is_err());
    assert!(allow(&[("Why?", &"é".repeat(500))]).check().is_ok());
    assert!(allow(&[("Why?", &"é".repeat(501))]).check().is_err());
    assert!(
        allow(&[("1", "a"), ("2", "a"), ("3", "a"), ("4", "a")])
            .check()
            .is_ok()
    );
    assert!(
        allow(&[("1", "a"), ("2", "a"), ("3", "a"), ("4", "a"), ("5", "a")])
            .check()
            .is_err()
    );
    let with_message = |message: &str| Answer::Allow {
        answers: None,
        message: Some(message.to_owned()),
    };
    assert!(with_message(&"é".repeat(500)).check().is_ok());
    assert!(with_message(&"é".repeat(501)).check().is_err());
    assert!(with_message("a\nb").check().is_err());
    assert_eq!(
        serde_json::to_string(&self::allow(&[("Why?", "a")], Some("b"))).unwrap(),
        r#"{"behavior":"allow","answers":{"Why?":"a"},"message":"b"}"#
    );
    assert_eq!(
        serde_json::to_string(&Answer::ALLOW).unwrap(),
        r#"{"behavior":"allow"}"#
    );
    assert_eq!(
        serde_json::from_str::<Answer>(r#"{"behavior":"allow"}"#).unwrap(),
        Answer::ALLOW
    );
    assert_eq!(
        serde_json::from_str::<Answer>(r#"{"behavior":"allow","message":"b"}"#).unwrap(),
        with_message("b")
    );
}
