#![allow(
    dead_code,
    reason = "each test file of the questions uses a part of the helpers"
)]

use std::time::{Duration, Instant};

use approval_queue::{
    action::{Action, Response},
    answer::{Answer, Answers},
    entry::Entry,
    key::Key,
    list_state::ListState,
    listed_entry::ListedEntry,
};
use command_center_api::Selection;
use serde_json::{Value, json};

pub fn answered(state: &ListState, id: &str, answer: Response) -> Action {
    let target = state
        .entries()
        .iter()
        .find(|p| p.target.id() == id)
        .unwrap()
        .target
        .clone();
    Action::Answer { target, answer }
}

pub fn chosen(indices: &[usize], message: Option<&str>) -> Response {
    Response::Allow {
        answers: Some(
            indices
                .iter()
                .map(|&i| Selection {
                    choices: vec![i],
                    typed: None,
                })
                .collect(),
        ),
        message: message.map(str::to_owned),
    }
}

pub fn entry(tool: &str, input: &Value) -> Entry {
    Entry {
        received: 0,
        user: "agent".to_owned(),
        user_is_verified: false,
        host: "claude-code".to_owned(),
        session: "0a1b".to_owned(),
        folder: "/home/agent".to_owned(),
        mode: "auto".to_owned(),
        tool: tool.to_owned(),
        title: None,
        input: input.as_object().unwrap().clone(),
        reason: None,
        list_only: false,
        ..Entry::default()
    }
}

pub fn question(text: &str, labels: &[&str], multi_select: bool) -> Value {
    let options: Vec<Value> = labels
        .iter()
        .map(|label| json!({ "label": label, "description": format!("about {label}") }))
        .collect();
    json!({ "question": text, "header": "Pick", "options": options, "multiSelect": multi_select })
}

pub fn asked(questions: &[Value]) -> Entry {
    entry("AskUserQuestion", &json!({ "questions": questions }))
}

pub fn two_questions() -> Entry {
    asked(&[
        question("Which library?", &["date-fns", "luxon"], false),
        question("Which features?", &["zones", "locales", "ranges"], true),
    ])
}

pub fn answers(pairs: &[(&str, &str)]) -> Answers {
    Answers::Joined(
        pairs
            .iter()
            .map(|(question, answer)| ((*question).to_owned(), (*answer).to_owned()))
            .collect(),
    )
}

pub fn state_with(entries: Vec<Entry>) -> (ListState, Instant) {
    let start = Instant::now();
    let mut state = ListState::default();
    let listed = entries
        .into_iter()
        .enumerate()
        .map(|(index, entry)| ListedEntry {
            id: format!("1-{index}"),
            entry,
        })
        .map(|listed| {
            listed
                .prompt(command_center_api::ReadStatus::Initial)
                .unwrap()
        })
        .collect();
    state.refresh(listed, start);
    (state, start + Duration::from_secs(2))
}

pub fn press(state: &mut ListState, key: char, time: &mut Instant) -> Option<Action> {
    *time += Duration::from_secs(2);
    state.press(Key::Character(key), *time)
}

pub fn allow(pairs: &[(&str, &str)], message: Option<&str>) -> Answer {
    Answer::Allow {
        answers: Some(answers(pairs)),
        message: message.map(str::to_owned),
    }
}

pub fn type_text(state: &mut ListState, text: &str, time: Instant) {
    for character in text.chars() {
        state.press(Key::Character(character), time);
    }
}
