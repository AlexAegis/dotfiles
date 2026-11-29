use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
};

use crate::{
    answer::Answer,
    display_text::visible_line,
    entry_text::{SESSION_START, age, folder_name, kind_span, risk_span, title},
    list_state::ListState,
    listed_entry::ListedEntry,
};

const KIND_WIDTH: u16 = 11;

pub(crate) fn draw_entry(
    frame: &mut Frame,
    area: Rect,
    listed: &ListedEntry,
    state: &ListState,
    now: u64,
    is_selected: bool,
) {
    let entry = &listed.entry;
    let base = if is_selected {
        Style::new().add_modifier(Modifier::REVERSED)
    } else {
        Style::new()
    };
    let waits = match state.answer_of(&listed.id) {
        Some(Answer::Allow { .. }) => "approved".to_owned(),
        Some(Answer::Deny { .. }) => "declined".to_owned(),
        None => age(now.saturating_sub(entry.received)),
    };
    let session: String = visible_line(&entry.session)
        .chars()
        .take(SESSION_START)
        .collect();
    let lines = vec![
        Line::from(kind_span(entry)),
        Line::from(Span::styled(
            title(entry),
            Style::new().add_modifier(Modifier::BOLD),
        )),
        Line::from(format!(
            "{}  {}  {}  {session}",
            entry.user_text(),
            visible_line(&entry.tool),
            folder_name(&entry.folder),
        )),
    ];
    frame.render_widget(Paragraph::new(lines).style(base), area);
    let waits_width = u16::try_from(waits.chars().count()).unwrap_or(u16::MAX);
    if area.height > 0 && area.width >= KIND_WIDTH.saturating_add(waits_width) {
        frame.render_widget(
            Paragraph::new(waits).style(base),
            Rect {
                x: area.x + area.width - waits_width,
                width: waits_width,
                height: 1,
                ..area
            },
        );
    }
    if let Some(risk) = entry.risk {
        let mark = risk_span(risk);
        let mark_width = u16::try_from(mark.width()).unwrap_or(u16::MAX);
        if area.height > 1 && area.width >= KIND_WIDTH.saturating_add(mark_width) {
            frame.render_widget(
                Paragraph::new(Line::from(mark))
                    .style(Style::new().remove_modifier(Modifier::REVERSED)),
                Rect {
                    x: area.x + area.width - mark_width,
                    y: area.y + 1,
                    width: mark_width,
                    height: 1,
                },
            );
        }
    }
}
