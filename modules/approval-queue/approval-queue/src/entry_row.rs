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
    effects,
    entry_text::{SESSION_START, age, folder_name, kind_span, mark_span, title},
    list_clock::DrawClocks,
    list_state::ListState,
    listed_entry::ListedEntry,
};

const KIND_WIDTH: u16 = 11;

pub(crate) fn draw_entry(
    frame: &mut Frame,
    area: Rect,
    listed: &ListedEntry,
    state: &ListState,
    clocks: DrawClocks,
    is_selected: bool,
) {
    let now_millis = clocks.wall_millis;
    let now = now_millis / 1000;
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
    let title = title(entry);
    let title_width = u16::try_from(Span::raw(title.as_str()).width()).unwrap_or(u16::MAX);
    let lines = vec![
        Line::from(kind_span(entry)),
        Line::from(Span::styled(
            title,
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
    if area.height < 2 {
        return;
    }
    let effects = state.effects();
    let title_area = Rect::new(area.x, area.y + 1, title_width.min(area.width), 1);
    effects::title_motion(
        frame.buffer_mut(),
        title_area,
        entry.title_pending,
        effects.title_wave_elapsed(&listed.id, clocks.effects_millis),
        now_millis,
    );
    if let Some(mark) = mark_span(entry) {
        let mark_width = u16::try_from(mark.width()).unwrap_or(u16::MAX);
        if area.width >= KIND_WIDTH.saturating_add(mark_width) {
            let mark_area = Rect {
                x: area.x + area.width - mark_width,
                y: area.y + 1,
                width: mark_width,
                height: 1,
            };
            frame.render_widget(
                Paragraph::new(Line::from(mark))
                    .style(Style::new().remove_modifier(Modifier::REVERSED)),
                mark_area,
            );
            effects::review_motion(
                frame.buffer_mut(),
                mark_area,
                area,
                entry.judge.as_ref(),
                effects.message_flash_elapsed(&listed.id, clocks.effects_millis),
                now_millis,
            );
        }
    }
}
