use std::collections::VecDeque;

use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::Line,
    widgets::Widget,
};

use crate::{
    effects,
    float_in_sound::{FloatInSound, SoundRequest},
    verdict_badge::{Badge, SHADOW_COLOR},
};

pub const FLOAT_IN_LIFETIME_MILLIS: u64 = 10_000;
pub const LATE_LANDING_SOUND_MILLIS: u64 = 1_000;
pub const FLOAT_IN_SLIDE_MILLIS: u64 = 400;
pub const FLOAT_IN_LANDING_MILLIS: u64 = 150;
pub const FLOAT_IN_SWAP_MILLIS: u64 = 400;
pub const MAX_FLOAT_INS: usize = 5;
pub const FLOAT_IN_BACKGROUND: Color = Color::Rgb(240, 240, 240);
const PADDING: u16 = 2;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FloatIn {
    pub entry_id: String,
    pub event: Badge,
    pub shown_at_millis: u64,
    pub updated_at_millis: u64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FloatIns {
    items: Vec<FloatIn>,
    landings: Vec<(String, u64)>,
    pending: VecDeque<(String, Badge)>,
}

#[must_use]
pub fn is_large(event: Badge) -> bool {
    matches!(event, Badge::Dangerous | Badge::DeclinedByJudge)
}

#[must_use]
pub fn text_of(event: Badge) -> String {
    let word = event.word();
    if is_large(event) {
        format!("<!> {word} <!>")
    } else if event == Badge::ApprovedByJudge {
        format!("{word} {}", event.note())
    } else {
        word.to_owned()
    }
}

#[must_use]
pub fn color_of(event: Badge) -> Color {
    match event {
        Badge::Safe => Color::Rgb(0, 135, 0),
        Badge::Suspicious => Color::Rgb(175, 115, 0),
        Badge::Dangerous | Badge::DeclinedByJudge | Badge::DeclinedByOwner => Color::Rgb(200, 0, 0),
        Badge::Approved | Badge::ApprovedByJudge => Color::Rgb(0, 175, 95),
    }
}

impl FloatIns {
    pub fn add(&mut self, entry_id: &str, event: Badge, now_millis: u64) {
        if self.update(entry_id, event, now_millis) {
            return;
        }
        self.pending.push_back((entry_id.to_owned(), event));
        self.discard_old(now_millis);
    }

    fn show(&mut self, entry_id: String, event: Badge, now_millis: u64) {
        if self.items.len() == MAX_FLOAT_INS {
            self.items.remove(0);
        }
        self.items.push(FloatIn {
            entry_id: entry_id.clone(),
            event,
            shown_at_millis: now_millis,
            updated_at_millis: now_millis,
        });
        self.landings.push((entry_id, now_millis));
    }

    pub fn take_landing_sounds(&mut self, now_millis: u64) -> Vec<SoundRequest> {
        let (landed, flying): (Vec<_>, Vec<_>) = self
            .landings
            .drain(..)
            .partition(|(_, shown_at)| now_millis >= shown_at + FLOAT_IN_SLIDE_MILLIS);
        self.landings = flying;
        landed
            .into_iter()
            .filter(|(_, shown_at)| {
                now_millis - (shown_at + FLOAT_IN_SLIDE_MILLIS) < LATE_LANDING_SOUND_MILLIS
            })
            .filter_map(|(entry_id, shown_at)| {
                let item = self
                    .items
                    .iter()
                    .find(|item| item.entry_id == entry_id && item.shown_at_millis == shown_at)?;
                let sound = if is_large(item.event) {
                    FloatInSound::Thud
                } else {
                    FloatInSound::Click
                };
                Some(SoundRequest { sound, entry_id })
            })
            .collect()
    }

    pub fn update(&mut self, entry_id: &str, event: Badge, now_millis: u64) -> bool {
        if let Some((_, pending)) = self.pending.iter_mut().find(|(id, _)| id == entry_id) {
            *pending = event;
            return true;
        }
        let Some(found) = self
            .items
            .iter_mut()
            .find(|item| item.entry_id == entry_id && is_shown(item, now_millis))
        else {
            return false;
        };
        found.event = event;
        found.updated_at_millis = now_millis;
        true
    }

    pub fn discard_old(&mut self, now_millis: u64) {
        self.items.retain(|item| is_shown(item, now_millis));
        let items = &self.items;
        self.landings.retain(|(entry_id, shown_at)| {
            items
                .iter()
                .any(|item| item.entry_id == *entry_id && item.shown_at_millis == *shown_at)
        });
        while !self.would_hide_approval()
            && let Some((id, event)) = self.pending.pop_front()
        {
            self.show(id, event, now_millis);
        }
    }

    fn would_hide_approval(&self) -> bool {
        self.items.len() == MAX_FLOAT_INS
            && self.items[0].event == Badge::ApprovedByJudge
            && self
                .landings
                .iter()
                .any(|(id, _)| *id == self.items[0].entry_id)
    }

    pub fn shown(&self, now_millis: u64) -> impl Iterator<Item = &FloatIn> {
        self.items
            .iter()
            .filter(move |item| is_shown(item, now_millis))
    }

    #[must_use]
    pub fn animates(&self, now_millis: u64) -> bool {
        self.shown(now_millis).any(|item| {
            now_millis.saturating_sub(item.shown_at_millis)
                < FLOAT_IN_SLIDE_MILLIS + FLOAT_IN_LANDING_MILLIS
                || now_millis.saturating_sub(item.updated_at_millis) < FLOAT_IN_SWAP_MILLIS
        })
    }

    pub fn draw(&self, buffer: &mut Buffer, window: Rect, now_millis: u64) {
        let mut top = window.y;
        for item in self.shown(now_millis) {
            let has_landed =
                now_millis.saturating_sub(item.shown_at_millis) >= FLOAT_IN_SLIDE_MILLIS;
            let height = if has_landed && is_large(item.event) {
                3
            } else {
                2
            };
            let text = text_of(item.event);
            let width = u16::try_from(text.chars().count()).unwrap_or(u16::MAX) + 2 * PADDING;
            let area = Rect {
                x: window.x + window.width.saturating_sub(width) / 2,
                y: top,
                width,
                height,
            }
            .intersection(window);
            if area.height < height {
                break;
            }
            let mut layer = Buffer::empty(area);
            draw_float_in(&mut layer, area, item.event, &text);
            animate(&mut layer, area, item, now_millis);
            for position in area.positions() {
                let cell = &layer[position];
                if cell.symbol() != " " || cell.bg != Color::Reset {
                    buffer[position] = cell.clone();
                }
            }
            top = top.saturating_add(height);
        }
    }
}

fn is_shown(item: &FloatIn, now_millis: u64) -> bool {
    now_millis.saturating_sub(item.updated_at_millis) < FLOAT_IN_LIFETIME_MILLIS
}

fn draw_float_in(buffer: &mut Buffer, area: Rect, event: Badge, text: &str) {
    let face = Style::new().fg(color_of(event)).bg(FLOAT_IN_BACKGROUND);
    let text_row = Rect { height: 1, ..area };
    buffer.set_style(text_row, face);
    Line::styled(text, face.add_modifier(Modifier::BOLD))
        .centered()
        .render(text_row, buffer);
    for row in area.y + 1..area.bottom() {
        let (symbol, style) = if row + 1 == area.bottom() {
            ("▔", Style::new().fg(Color::White).bg(Color::Reset))
        } else {
            ("▀", Style::new().fg(FLOAT_IN_BACKGROUND).bg(SHADOW_COLOR))
        };
        for x in area.x..area.right() {
            buffer[(x, row)]
                .set_symbol(symbol)
                .set_style(style)
                .modifier = Modifier::empty();
        }
    }
}

fn animate(buffer: &mut Buffer, area: Rect, item: &FloatIn, now_millis: u64) {
    let since_shown = now_millis.saturating_sub(item.shown_at_millis);
    let since_update = now_millis.saturating_sub(item.updated_at_millis);
    if since_shown < FLOAT_IN_SLIDE_MILLIS {
        effects::sparkle(buffer, area, since_shown, item.shown_at_millis);
        effects::slide_in(buffer, area, since_shown, FLOAT_IN_SLIDE_MILLIS);
    } else if item.updated_at_millis != item.shown_at_millis && since_update < FLOAT_IN_SWAP_MILLIS
    {
        effects::sparkle(buffer, area, since_update, item.updated_at_millis);
        effects::flash(buffer, area, since_update, FLOAT_IN_SWAP_MILLIS);
    } else if !is_large(item.event) {
        effects::flash(
            buffer,
            area,
            since_shown - FLOAT_IN_SLIDE_MILLIS,
            FLOAT_IN_LANDING_MILLIS,
        );
    }
}
