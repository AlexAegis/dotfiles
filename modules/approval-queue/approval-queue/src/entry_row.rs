use ratatui::{
    Frame,
    layout::Rect,
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::Paragraph,
};

use crate::{
    Prompt,
    action::Response,
    display_text::visible_line,
    effects,
    entry_text::{SESSION_START, age, folder_name, kind_span, mark_span, title},
    list_clock::DrawClocks,
    list_state::ListState,
    notification::{ListedNotification, view as notification_view},
};

const KIND_WIDTH: u16 = 11;

pub(crate) fn draw_entry(
    frame: &mut Frame,
    area: Rect,
    listed: &Prompt,
    state: &ListState,
    clocks: DrawClocks,
    is_selected: bool,
) {
    let now_millis = clocks.wall_millis;
    let now = now_millis / 1000;
    let entry = &listed.details;
    let base = row_style(is_selected);
    let waits = match state.recorded_answer(listed.target.id()) {
        Some(Response::Allow { .. }) => "approved".to_owned(),
        Some(Response::Deny { .. }) => "declined".to_owned(),
        None if state.answer_of(listed.target.id()).is_some() => "pending".to_owned(),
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
    render_row(frame, area, lines, &waits, KIND_WIDTH, base);
    if area.height < 2 {
        return;
    }
    let effects = state.effects();
    let title_area = Rect::new(area.x, area.y + 1, title_width.min(area.width), 1);
    effects::title_motion(
        frame.buffer_mut(),
        title_area,
        entry.title_pending,
        effects.title_wave_elapsed(listed.target.id(), clocks.effects_millis),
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
                effects.message_flash_elapsed(listed.target.id(), clocks.effects_millis),
                now_millis,
            );
        }
    }
}

pub(crate) fn draw_notification(
    frame: &mut Frame,
    area: Rect,
    listed: &ListedNotification,
    state: &ListState,
    clocks: DrawClocks,
    is_selected: bool,
) {
    let now = clocks.wall_millis / 1000;
    let status =
        notification_view::row_status(&listed.notification, now, state.is_dismissed(&listed.key));
    render_row(
        frame,
        area,
        notification_view::row_lines(listed),
        &status,
        notification_view::NOTIFICATION_KIND_WIDTH,
        row_style(is_selected),
    );
}

fn row_style(is_selected: bool) -> Style {
    if is_selected {
        Style::new().add_modifier(Modifier::REVERSED)
    } else {
        Style::new()
    }
}

fn render_row(
    frame: &mut Frame,
    area: Rect,
    lines: Vec<Line<'static>>,
    status: &str,
    kind_width: u16,
    base: Style,
) {
    frame.render_widget(Paragraph::new(lines).style(base), area);
    let status_width = u16::try_from(status.chars().count()).unwrap_or(u16::MAX);
    if area.height > 0 && area.width >= kind_width.saturating_add(status_width) {
        frame.render_widget(
            Paragraph::new(status).style(base),
            Rect {
                x: area.x + area.width - status_width,
                width: status_width,
                height: 1,
                ..area
            },
        );
    }
}
