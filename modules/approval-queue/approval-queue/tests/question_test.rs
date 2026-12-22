mod question_setup;

use approval_queue::{answer::Answer, question::questions_of};
use question_setup::{allow, asked, entry, question, two_questions};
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
