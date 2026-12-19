#![allow(
    dead_code,
    reason = "each test file of the list uses a part of the helpers"
)]

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use approval_queue::{
    command_center_page::CommandCenterPage,
    command_center_view::draw_page,
    entry::Entry,
    judge_deadlines::millis_of,
    list_state::{DrawnPane, ListState},
    listed_entry::ListedEntry,
};
use ratatui::{
    Terminal,
    backend::TestBackend,
    buffer::Buffer,
    style::{Color, Modifier},
};
use serde_json::{Value, json};

pub const RECEIVED: u64 = 1_795_000_000;

pub fn listed(
    id: &str,
    user: &str,
    tool: &str,
    input: &Value,
    reason: Option<&str>,
) -> ListedEntry {
    ListedEntry {
        id: id.to_owned(),
        entry: Entry {
            received: RECEIVED,
            user: user.to_owned(),
            user_is_verified: true,
            host: "claude-code".to_owned(),
            session: "0a1b".to_owned(),
            folder: "/home/agent/git/pont".to_owned(),
            mode: "auto".to_owned(),
            tool: tool.to_owned(),
            title: None,
            title_pending: false,
            answer_format: approval_queue::request::AnswerFormat::Joined,
            input: input.as_object().unwrap().clone(),
            reason: reason.map(str::to_owned),
            list_only: false,
            judge: None,
        },
    }
}

pub fn push() -> ListedEntry {
    listed(
        "1-1",
        "agent",
        "Bash",
        &json!({ "command": "git push origin 1a2b:master", "timeout": 5000 }),
        Some("Push to master"),
    )
}

pub fn screen(state: &ListState, seconds_after: u64) -> Vec<String> {
    drawn(state, seconds_after).0
}

pub fn drawn(state: &ListState, seconds_after: u64) -> (Vec<String>, DrawnPane) {
    drawn_at_width(state, seconds_after, 110)
}

pub fn drawn_at_width(
    state: &ListState,
    seconds_after: u64,
    width: u16,
) -> (Vec<String>, DrawnPane) {
    let now = UNIX_EPOCH + Duration::from_secs(RECEIVED + seconds_after);
    let (buffer, drawn_pane) = buffer_of(state, width, 24, now);
    (lines_of(&buffer), drawn_pane)
}

pub fn buffer_of(
    state: &ListState,
    width: u16,
    height: u16,
    now: SystemTime,
) -> (Buffer, DrawnPane) {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    let mut drawn_pane = DrawnPane::default();
    terminal
        .draw(|frame| {
            let window = frame.area();
            drawn_pane = draw_page(
                frame,
                window,
                CommandCenterPage::Queue,
                state,
                now,
                millis_of(now),
            )
            .unwrap();
        })
        .unwrap();
    (terminal.backend().buffer().clone(), drawn_pane)
}

pub fn lines_of(buffer: &Buffer) -> Vec<String> {
    (0..buffer.area.height)
        .map(|y| {
            (0..buffer.area.width)
                .map(|x| buffer[(x, y)].symbol())
                .collect::<String>()
                .trim_end()
                .to_owned()
        })
        .collect()
}

pub fn screen_as_the_list_draws_it(state: &mut ListState) -> Vec<String> {
    let (lines, drawn_pane) = drawn(state, 5);
    state.show_drawn_pane(drawn_pane, Instant::now());
    lines
}

pub fn shown_at_size(state: &mut ListState, width: u16, height: u16) -> Vec<String> {
    let (buffer, drawn_pane) = buffer_of(state, width, height, UNIX_EPOCH);
    state.show_drawn_pane(drawn_pane, Instant::now());
    lines_of(&buffer)
}

pub fn shown_state_with(entries: Vec<ListedEntry>) -> (ListState, Instant) {
    let (mut state, later) = state_with(entries);
    shown_at_size(&mut state, 80, 24);
    (state, later)
}

pub fn long_command() -> ListedEntry {
    let lines_of_command: Vec<String> = (1..=40).map(|number| format!("line {number}")).collect();
    listed(
        "1-1",
        "agent",
        "Bash",
        &json!({ "command": lines_of_command.join("\n") }),
        None,
    )
}

pub fn state_with(entries: Vec<ListedEntry>) -> (ListState, Instant) {
    let start = Instant::now();
    let mut state = ListState::default();
    state.refresh(prompts(entries), start);
    (state, start + Duration::from_secs(5))
}

pub fn assert_shows(lines: &[String], part: &str) {
    assert!(
        lines.iter().any(|line| line.contains(part)),
        "{part:?} is not in:\n{}",
        lines.join("\n")
    );
}

pub fn text_of_the_pane(lines: &[String]) -> String {
    lines
        .iter()
        .filter_map(|line| line.split_once('│'))
        .filter_map(|(_, rest)| rest.rsplit_once('│'))
        .map(|(inner, _)| inner.rsplit_once('│').map_or(inner, |(_, pane)| pane))
        .collect::<Vec<_>>()
        .join("")
}

pub fn drawn_at_size(state: &ListState, width: u16, height: u16) -> Vec<String> {
    lines_of(&buffer_of(state, width, height, UNIX_EPOCH).0)
}

fn buffer_at_received(state: &ListState, width: u16, height: u16) -> Buffer {
    buffer_of(
        state,
        width,
        height,
        UNIX_EPOCH + Duration::from_secs(RECEIVED),
    )
    .0
}

pub fn colors_of(state: &ListState, text: &str) -> Vec<(Color, Color)> {
    let buffer = buffer_at_received(state, 110, 24);
    let mut colors = Vec::new();
    for y in 0..buffer.area.height {
        let line: String = (0..buffer.area.width)
            .map(|x| buffer[(x, y)].symbol())
            .collect();
        if let Some(byte) = line.find(text) {
            let x = u16::try_from(line[..byte].chars().count()).unwrap();
            colors.push((buffer[(x, y)].fg, buffer[(x, y)].bg));
        }
    }
    colors
}

pub fn marks_with_modifier(state: &ListState, text: &str, modifier: Modifier) -> usize {
    let buffer = buffer_at_received(state, 110, 24);
    (0..buffer.area.height)
        .filter(|y| {
            let line: String = (0..buffer.area.width)
                .map(|x| buffer[(x, *y)].symbol())
                .collect();
            line.find(text).is_some_and(|byte| {
                let x = u16::try_from(line[..byte].chars().count()).unwrap();
                buffer[(x, *y)].modifier.contains(modifier)
            })
        })
        .count()
}

pub fn color_at(state: &ListState, text: &str) -> Color {
    let buffer = buffer_at_received(state, 80, 30);
    for y in (0..buffer.area.height).rev() {
        let line: String = (0..buffer.area.width)
            .map(|x| buffer[(x, y)].symbol())
            .collect();
        if let Some(byte) = line.find(text) {
            let x = u16::try_from(line[..byte].chars().count()).unwrap();
            return buffer[(x, y)].fg;
        }
    }
    panic!("{text:?} is not on the screen");
}

pub fn question_prompt() -> ListedEntry {
    let mut prompt = listed(
        "1-1",
        "agent",
        "AskUserQuestion",
        &json!({ "questions": [
            {
                "question": "Which library\u{1b}?",
                "header": "Library",
                "options": [
                    { "label": "date-fns", "description": "small" },
                    { "label": "luxon" },
                ],
                "multiSelect": false,
            },
            {
                "question": "Which features?",
                "header": "Features",
                "options": [{ "label": "zones" }, { "label": "locales" }],
                "multiSelect": true,
            },
        ] }),
        None,
    );
    prompt.entry.title = Some("Which library?".to_owned());
    prompt
}

pub fn prompts(entries: Vec<ListedEntry>) -> Vec<command_center_api::Prompt> {
    entries
        .into_iter()
        .map(|listed| {
            listed
                .prompt(command_center_api::ReadStatus::Initial)
                .unwrap()
        })
        .collect()
}

pub fn approved(id: &str) -> approval_queue::action::Action {
    use approval_queue::action::{Action, Response};
    let listed = match id {
        "1-1" => push(),
        "1-2" => listed(id, "agent", "Bash", &json!({ "command": "ls" }), None),
        _ => panic!("Unexpected approval: {id}"),
    };
    Action::Answer {
        target: listed
            .prompt(command_center_api::ReadStatus::Initial)
            .unwrap()
            .target,
        answer: Response::ALLOW,
    }
}
