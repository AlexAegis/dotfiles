use command_center_api::{EntryKind, FieldValue, MAX_TITLE_CHARACTERS};
use ratatui::{
    style::{Color, Modifier, Style},
    text::{Line, Span},
};

pub(crate) use crate::display_text::{SESSION_START, age, folder_name};
use crate::{
    PromptDetails,
    display_text::{visible_line, visible_lines},
    highlight::{self, Language},
    question_draft::QuestionDraft,
    review::Verdict,
    review::{JudgeState, Judgment},
};

const LIST_ONLY: &str = "The terminal waits for the queue before showing this prompt.";

pub(crate) fn mark_span<'a>(entry: &PromptDetails) -> Option<Span<'a>> {
    judge_span(Judgment::state_of(entry.judge.as_ref()))
}

fn judge_span<'a>(state: &JudgeState) -> Option<Span<'a>> {
    let (foreground, background) = match state {
        JudgeState::NoJudge => return None,
        JudgeState::Waiting | JudgeState::NotJudged => (Color::Black, Color::Gray),
        JudgeState::InReview { .. } => (Color::White, Color::Blue),
        JudgeState::Judged(given) => match given.verdict {
            Verdict::Safe | Verdict::Capped => (Color::Black, Color::Green),
            Verdict::Suspicious => (Color::Black, Color::Yellow),
            Verdict::Dangerous => (Color::White, Color::Red),
        },
        JudgeState::DeclinedByJudge(_) => (Color::White, Color::Red),
        JudgeState::ApprovedByJudge(_) => (Color::Black, Color::LightGreen),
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
            Verdict::Safe | Verdict::Capped => "safe",
            Verdict::Suspicious => "suspicious",
            Verdict::Dangerous => "dangerous",
        },
        JudgeState::NotJudged => "not judged",
        JudgeState::DeclinedByJudge(_) => "declined by the judge",
        JudgeState::ApprovedByJudge(_) => "approved by the judge",
    })
}

fn push_judgment(lines: &mut Vec<String>, state: &JudgeState) {
    let Some(label) = judge_label(state) else {
        return;
    };
    lines.push(format!("judge: {label}"));
    if let JudgeState::Judged(given)
    | JudgeState::DeclinedByJudge(given)
    | JudgeState::ApprovedByJudge(given) = state
    {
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

pub(crate) fn kind_span<'a>(entry: &PromptDetails) -> Span<'a> {
    let (name, color) = match entry.kind {
        EntryKind::Permission => ("PERMISSION", Color::Yellow),
        EntryKind::Question => ("QUESTION", Color::Blue),
    };
    Span::styled(name, Style::new().fg(color).add_modifier(Modifier::BOLD))
}

pub(crate) fn title(entry: &PromptDetails) -> String {
    if let Some(title) = &entry.title {
        return visible_line(title);
    }
    let summary = &entry.summary;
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

pub(crate) fn head(entry: &PromptDetails, has_badge_column: bool) -> (Vec<Line<'static>>, usize) {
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
    if !has_badge_column {
        push_judgment(&mut lines, Judgment::state_of(entry.judge.as_ref()));
    }
    let mut lines: Vec<Line<'static>> = lines.into_iter().map(Line::from).collect();
    lines.push(Line::default());
    let title_index = lines.len();
    lines.push(Line::from(Span::styled(
        title(entry),
        Style::new().add_modifier(Modifier::BOLD),
    )));
    lines.push(Line::default());
    (lines, title_index)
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

pub(crate) fn detail(entry: &PromptDetails, has_badge_column: bool) -> (Vec<Line<'static>>, usize) {
    let (mut lines, title_index) = head(entry, has_badge_column);
    let title = title(entry);
    for field in &entry.fields {
        let name = visible_line(&field.name);
        match &field.value {
            FieldValue::Text(text)
                if matches!(field.name.as_str(), "description" | "toolSummary")
                    && visible_line(text) == title => {}
            FieldValue::Text(text) => {
                let mut field = Vec::new();
                push_field(&mut field, &name, text);
                lines.extend(field.into_iter().map(Line::from));
            }
            FieldValue::Structured(text) => {
                lines.push(Line::from(format!("{name}: {}", visible_line(text))));
            }
            FieldValue::Command(text) => push_code(
                &mut lines,
                &name,
                highlight::code_lines(text, Language::Shell),
            ),
            FieldValue::File { path, content } => push_code(
                &mut lines,
                &name,
                highlight::code_lines(content, Language::OfPath(path)),
            ),
            FieldValue::Edit { before, after } => {
                push_code(&mut lines, &name, highlight::diff_lines(before, after));
            }
        }
    }
    (lines, title_index)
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
