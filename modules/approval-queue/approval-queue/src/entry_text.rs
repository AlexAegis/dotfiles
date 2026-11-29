use std::sync::{Mutex, PoisonError};

use ratatui::{
    style::{Color, Modifier, Style},
    text::{Line, Span},
};
use serde_json::Value;

use crate::{
    display_text::{visible_line, visible_lines},
    entry::Entry,
    highlight::{self, Language},
    judge_lines::Verdict,
    judge_state::{JudgeState, Judgment},
    list_state::ListState,
    question_draft::QuestionDraft,
    request::{MAX_TITLE_CHARACTERS, Risk},
    tray_view::EntryKind,
};

pub(crate) const SESSION_START: usize = 8;
const LIST_ONLY: &str = "only in this list: its terminal shows the prompt when no list is open";
const DIFF_NAME: &str = "change";

pub(crate) fn message_field(state: &ListState) -> (String, bool) {
    match (state.message(), state.kept_message()) {
        (Some(typed), _) if state.message_is_of_selected() => {
            (format!("Message: {}_", visible_line(typed)), true)
        }
        (_, Some(kept)) => (format!("Message: {}", visible_line(kept)), false),
        _ => (String::new(), false),
    }
}

pub(crate) fn risk_span<'a>(risk: Risk) -> Span<'a> {
    let (text, foreground, background) = match risk {
        Risk::Ok => (" okay ", Color::Black, Color::Green),
        Risk::Suspicious => (" suspicious ", Color::Black, Color::Yellow),
        Risk::Dangerous => (" dangerous ", Color::White, Color::Red),
    };
    Span::styled(
        text,
        Style::new()
            .fg(foreground)
            .bg(background)
            .remove_modifier(Modifier::BOLD),
    )
}

pub(crate) fn mark_span<'a>(entry: &Entry) -> Option<Span<'a>> {
    judge_span(Judgment::state_of(entry.judge.as_ref())).or_else(|| entry.risk.map(risk_span))
}

fn judge_span<'a>(state: &JudgeState) -> Option<Span<'a>> {
    let (foreground, background) = match state {
        JudgeState::NoJudge => return None,
        JudgeState::Waiting | JudgeState::NotJudged => (Color::Black, Color::Gray),
        JudgeState::InReview { .. } => (Color::White, Color::Blue),
        JudgeState::Judged(given) => match given.verdict {
            Verdict::Capped => (Color::Black, Color::Green),
            Verdict::Suspicious => (Color::Black, Color::Yellow),
            Verdict::Dangerous => (Color::White, Color::Red),
        },
        JudgeState::DeclinedByJudge(_) => (Color::White, Color::Red),
    };
    Some(Span::styled(
        format!(" {} ", judge_label(state)?),
        Style::new()
            .fg(foreground)
            .bg(background)
            .remove_modifier(Modifier::BOLD),
    ))
}

fn judge_label(state: &JudgeState) -> Option<&'static str> {
    Some(match state {
        JudgeState::NoJudge => return None,
        JudgeState::Waiting => "waiting",
        JudgeState::InReview { judging: false, .. } => "waiting for a judge",
        JudgeState::InReview { judging: true, .. } => "in review",
        JudgeState::Judged(given) => match given.verdict {
            Verdict::Capped => "safe",
            Verdict::Suspicious => "suspicious",
            Verdict::Dangerous => "dangerous",
        },
        JudgeState::NotJudged => "not judged",
        JudgeState::DeclinedByJudge(_) => "declined by the judge",
    })
}

fn push_judgment(lines: &mut Vec<String>, state: &JudgeState) {
    let Some(label) = judge_label(state) else {
        return;
    };
    lines.push(format!("judge: {label}"));
    if let JudgeState::Judged(given) | JudgeState::DeclinedByJudge(given) = state {
        for (name, text) in [
            ("judge reason", &given.reason),
            ("judge summary", &given.summary),
        ] {
            if !text.is_empty() {
                push_field(lines, name, text);
            }
        }
    }
}

pub(crate) fn kind_span<'a>(entry: &Entry) -> Span<'a> {
    let (name, color) = match EntryKind::of_tool(&entry.tool) {
        EntryKind::Permission => ("PERMISSION", Color::Yellow),
        EntryKind::Question => ("QUESTION", Color::Blue),
    };
    Span::styled(name, Style::new().fg(color).add_modifier(Modifier::BOLD))
}

pub(crate) fn title(entry: &Entry) -> String {
    if let Some(title) = &entry.title {
        return visible_line(title);
    }
    let summary = summary(entry);
    let words: Vec<&str> = entry
        .tool
        .split_whitespace()
        .chain(summary.split_whitespace())
        .collect();
    let title = visible_line(&words.join(" "));
    if title.chars().count() <= MAX_TITLE_CHARACTERS {
        return title;
    }
    let start: String = title.chars().take(MAX_TITLE_CHARACTERS - 3).collect();
    format!("{start}...")
}

pub(crate) fn folder_name(folder: &str) -> String {
    let name = folder
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(folder);
    visible_line(name)
}

fn summary(entry: &Entry) -> String {
    ["command", "file_path"]
        .into_iter()
        .find_map(|key| entry.input.get(key).and_then(Value::as_str))
        .map_or_else(
            || Value::Object(entry.input.clone()).to_string(),
            str::to_owned,
        )
}

pub(crate) fn detail_of(entry: &Entry) -> Vec<Line<'static>> {
    static LAST: Mutex<Option<(String, Vec<Line<'static>>)>> = Mutex::new(None);
    let Ok(key) = serde_json::to_string(entry) else {
        return detail(entry);
    };
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    match &*last {
        Some((last_key, lines)) if *last_key == key => lines.clone(),
        _ => {
            let lines = detail(entry);
            *last = Some((key, lines.clone()));
            lines
        }
    }
}

pub(crate) fn head(entry: &Entry) -> Vec<Line<'static>> {
    let mut lines = vec![
        format!(
            "user {}   host {}   mode {}",
            entry.user_text(),
            visible_line(&entry.host),
            visible_line(&entry.mode),
        ),
        format!("session {}", visible_line(&entry.session)),
        format!("folder {}", visible_line(&entry.folder)),
    ];
    if entry.list_only {
        lines.push(LIST_ONLY.to_owned());
    }
    if let Some(reason) = &entry.reason {
        push_field(&mut lines, "reason", reason);
    }
    push_judgment(&mut lines, Judgment::state_of(entry.judge.as_ref()));
    let mut lines: Vec<Line<'static>> = lines.into_iter().map(Line::from).collect();
    lines.push(Line::default());
    let title = title(entry);
    lines.push(Line::from(Span::styled(
        title.clone(),
        Style::new().add_modifier(Modifier::BOLD),
    )));
    lines.push(Line::default());
    lines
}

pub(crate) fn question_lines(draft: &QuestionDraft) -> Vec<Line<'static>> {
    let question = draft.current();
    let (number, count) = draft.position();
    let mut lines = vec![
        Line::from(if question.header.is_empty() {
            format!("Question {number} of {count}")
        } else {
            format!(
                "Question {number} of {count}: {}",
                visible_line(&question.header)
            )
        }),
        Line::from(Span::styled(
            visible_line(&question.question),
            Style::new().add_modifier(Modifier::BOLD),
        )),
        Line::default(),
    ];
    for (index, choice) in question.options.iter().enumerate() {
        let mark = match (question.multi_select, draft.is_picked(index)) {
            (false, false) => "( ) ",
            (false, true) => "(x) ",
            (true, false) => "[ ] ",
            (true, true) => "[x] ",
        };
        let description = if choice.description.is_empty() {
            String::new()
        } else {
            format!(": {}", visible_line(&choice.description))
        };
        lines.push(Line::from(format!(
            "  {}  {mark}{}{description}",
            index + 1,
            visible_line(&choice.label)
        )));
    }
    lines.push(Line::from(match draft.own_answer() {
        Some(own) => format!("  t  own answer: {}", visible_line(own)),
        None => "  t  an own answer as text".to_owned(),
    }));
    if draft.answered().next().is_some() {
        lines.push(Line::default());
        lines.push(Line::from("Answers so far, Esc goes back:"));
        for (question, answer) in draft.answered() {
            lines.push(Line::from(format!(
                "  {}: {}",
                visible_line(question),
                visible_line(&answer)
            )));
        }
    }
    lines
}

fn detail(entry: &Entry) -> Vec<Line<'static>> {
    let mut lines = head(entry);
    let title = title(entry);
    for (key, value) in &entry.input {
        let name = visible_line(key);
        match value {
            Value::String(text) if key == "description" && visible_line(text) == title => {}
            Value::String(text) => match code(entry, key, text) {
                Some(Code::Lines(name, code)) => push_code(&mut lines, name, code),
                Some(Code::InOtherField) => {}
                None => {
                    let mut field = Vec::new();
                    push_field(&mut field, &name, text);
                    lines.extend(field.into_iter().map(Line::from));
                }
            },
            other => lines.push(Line::from(format!(
                "{name}: {}",
                visible_line(&other.to_string())
            ))),
        }
    }
    lines
}

enum Code {
    Lines(&'static str, Vec<Line<'static>>),
    InOtherField,
}

fn code(entry: &Entry, key: &str, text: &str) -> Option<Code> {
    let other = |key: &str| entry.input.get(key).and_then(Value::as_str);
    let has_diff = !entry.input.contains_key(DIFF_NAME);
    match (entry.tool.as_str(), key) {
        ("Bash", "command") => Some(Code::Lines(
            "command",
            highlight::code_lines(text, Language::Shell),
        )),
        ("Write", "content") => Some(Code::Lines(
            "content",
            highlight::code_lines(
                text,
                Language::OfPath(other("file_path").unwrap_or_default()),
            ),
        )),
        ("Edit", "old_string") if has_diff => {
            other("new_string").map(|new| Code::Lines(DIFF_NAME, highlight::diff_lines(text, new)))
        }
        ("Edit", "new_string") if has_diff => other("old_string").map(|_| Code::InOtherField),
        _ => None,
    }
}

fn push_code(lines: &mut Vec<Line<'static>>, name: &str, mut code: Vec<Line<'static>>) {
    if code.len() == 1 {
        let mut spans = vec![Span::raw(format!("{name}: "))];
        spans.append(&mut code[0].spans);
        lines.push(Line::from(spans));
    } else {
        lines.push(Line::from(format!("{name}:")));
        lines.extend(code.into_iter().map(|mut line| {
            line.spans.insert(0, Span::raw("  "));
            line
        }));
    }
}

fn push_field(lines: &mut Vec<String>, name: &str, text: &str) {
    let text_lines = visible_lines(text);
    if let [line] = text_lines.as_slice() {
        lines.push(format!("{name}: {line}"));
    } else {
        lines.push(format!("{name}:"));
        lines.extend(text_lines.into_iter().map(|line| format!("  {line}")));
    }
}

pub(crate) fn age(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3600 => format!("{}m", seconds / 60),
        3600..86_400 => format!("{}h", seconds / 3600),
        _ => format!("{}d", seconds / 86_400),
    }
}
