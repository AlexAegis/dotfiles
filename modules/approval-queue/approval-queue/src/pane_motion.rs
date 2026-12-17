use std::ops::Range;

use ratatui::{
    buffer::Buffer,
    layout::{Constraint, Layout, Rect},
};

use crate::{
    effects,
    judge_state::{JudgeState, Judgment},
    list_clock::DrawClocks,
    list_effects::ListEffects,
    listed_entry::ListedEntry,
    verdict_badge::{BADGE_COLUMN_WIDTH, Badge, draw_badge_column},
};

pub(crate) struct PaneParts {
    pub(crate) area: Rect,
    pub(crate) text_area: Rect,
    pub(crate) column: Option<(Rect, Badge)>,
    pub(crate) title_rows: Range<usize>,
    pub(crate) scroll: u16,
    pub(crate) mark: Option<Rect>,
}

pub(crate) fn split_badge_column(
    detail_area: Rect,
    badge: Option<Badge>,
) -> (Rect, Option<(Rect, Badge)>) {
    let Some(badge) = badge else {
        return (detail_area, None);
    };
    let [text_area, column] =
        Layout::horizontal([Constraint::Fill(1), Constraint::Length(BADGE_COLUMN_WIDTH)])
            .areas(detail_area);
    (text_area, Some((column, badge)))
}

pub(crate) fn draw_pane_motion(
    buffer: &mut Buffer,
    listed: &ListedEntry,
    effects: &ListEffects,
    parts: &PaneParts,
    clocks: DrawClocks,
) {
    let judgment = listed.entry.judge.as_ref();
    if let Some((column, badge)) = parts.column {
        let given = match Judgment::state_of(judgment) {
            JudgeState::Judged(given)
            | JudgeState::DeclinedByJudge(given)
            | JudgeState::ApprovedByJudge(given) => Some(given),
            _ => None,
        };
        let frame = effects.badge_frame(&listed.id, badge, clocks.effects_millis);
        draw_badge_column(buffer, column, frame, given);
    }
    if let Some(mark) = parts.mark {
        let flash = effects.message_flash_elapsed(&listed.id, clocks.effects_millis);
        effects::review_motion(
            buffer,
            mark,
            parts.area,
            judgment,
            flash,
            clocks.wall_millis,
        );
    }
    let wave = effects.title_wave_elapsed(&listed.id, clocks.effects_millis);
    if !listed.entry.title_pending && wave.is_none() {
        return;
    }
    let scroll = usize::from(parts.scroll);
    let area = parts.text_area;
    let first = parts.title_rows.start.max(scroll);
    let end = parts.title_rows.end.min(scroll + usize::from(area.height));
    if first >= end {
        return;
    }
    let title_area = Rect {
        y: area.y + u16::try_from(first - scroll).unwrap_or(0),
        height: u16::try_from(end - first).unwrap_or(0),
        ..area
    };
    effects::title_motion(
        buffer,
        title_area,
        listed.entry.title_pending,
        wave,
        clocks.wall_millis,
    );
}
