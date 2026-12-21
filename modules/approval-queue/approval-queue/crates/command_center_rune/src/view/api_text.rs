use crate::theme::{Ink, MONO};
use command_center_api::{
    PromptDetails,
    display_text::{
        SESSION_START, line_diff, origin_label, visible_line, visible_lines, visible_preview,
    },
};
use rune::{Color, ColorSpan, El, text, tok::TextStyle};
use rune_kit::syntax::{Highlighter, SyntaxTheme};
use std::rc::Rc;

#[cfg(test)]
mod tests;

pub(super) fn plain(value: String, style: TextStyle, color: Color) -> El {
    text(value).font(style).color(color).text_byte_order(true)
}

pub fn line(value: &str, style: TextStyle, color: Color) -> El {
    plain(visible_line(value), style, color)
}

pub fn prompt_title(details: &PromptDetails) -> String {
    if let Some(title) = &details.title {
        return visible_line(title);
    }
    let summary = details
        .questions
        .as_deref()
        .and_then(|questions| questions.first())
        .map_or(details.summary.as_str(), |question| {
            question.question.as_str()
        });
    let space = (!summary.is_empty()).then_some(' ');
    visible_preview(details.tool.chars().chain(space).chain(summary.chars()))
}

pub fn session_start(id: &str) -> String {
    visible_line(&id.chars().take(SESSION_START).collect::<String>())
}

pub fn origin(user: &str, verified: bool, folder: &str, style: TextStyle, color: Color) -> El {
    plain(origin_label(user, verified, folder), style, color)
}

fn escaped(value: &str) -> String {
    visible_lines(value).join("\n")
}

fn spans(code: &str, lang: &str) -> Option<Rc<[ColorSpan]>> {
    if code.len() > 64 * 1024 || code.split('\n').any(|line| line.len() > 4096) {
        return None;
    }
    Highlighter::builtin().shared_color_spans(Some(lang), code, &SyntaxTheme::neutral(true), 0)
}

pub fn code(value: &str, lang: &str, ink: &Ink) -> El {
    let value = escaped(value);
    let colors = spans(&value, lang);
    let code = plain(value, MONO, ink.text).w_full().wrap_anywhere();
    if let Some(colors) = colors {
        code.color_spans_shared(colors)
    } else {
        code
    }
}

pub fn edit(before: &str, after: &str, ink: &Ink) -> El {
    code(&unified(before, after), "diff", ink)
}

fn unified(before: &str, after: &str) -> String {
    let mut diff = String::new();
    for (prefix, line) in line_diff(before, after) {
        if !diff.is_empty() {
            diff.push('\n');
        }
        diff.push(prefix);
        diff.push_str(line);
    }
    diff
}
