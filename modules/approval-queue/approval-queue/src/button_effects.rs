use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
};

pub const MOVING_BORDER_STEP_MILLIS: u64 = 80;
pub const MOVING_BORDER_LENGTH: usize = 4;
pub const BUTTON_FLASH_MILLIS: u64 = 200;
pub const REFUSAL_SHAKE_MILLIS: u64 = 300;
pub const REFUSAL_SHAKE_STEP_MILLIS: u64 = 50;

#[must_use]
pub fn shake_offset(elapsed_millis: u64) -> i8 {
    if elapsed_millis >= REFUSAL_SHAKE_MILLIS {
        0
    } else if (elapsed_millis / REFUSAL_SHAKE_STEP_MILLIS).is_multiple_of(2) {
        1
    } else {
        -1
    }
}

pub fn moving_border(buffer: &mut Buffer, area: Rect, now_millis: u64) {
    let ring = ring_of(area);
    if ring.is_empty() {
        return;
    }
    let step = now_millis / MOVING_BORDER_STEP_MILLIS;
    let start = usize::try_from(step % ring.len() as u64).unwrap_or(0);
    for offset in 0..MOVING_BORDER_LENGTH.min(ring.len()) {
        let position = ring[(start + offset) % ring.len()];
        if !buffer.area.contains(position) {
            continue;
        }
        let cell = &mut buffer[position];
        if let Some(heavy) = heavy_of(cell.symbol()) {
            cell.set_symbol(heavy);
        }
    }
}

#[must_use]
pub fn ring_of(area: Rect) -> Vec<Position> {
    if area.width < 2 || area.height < 2 {
        return Vec::new();
    }
    let (left, top) = (area.x, area.y);
    let (right, bottom) = (area.right() - 1, area.bottom() - 1);
    let mut ring: Vec<Position> = (left..right).map(|x| Position::new(x, top)).collect();
    ring.extend((top..bottom).map(|y| Position::new(right, y)));
    ring.extend((left + 1..=right).rev().map(|x| Position::new(x, bottom)));
    ring.extend((top + 1..=bottom).rev().map(|y| Position::new(left, y)));
    ring
}

fn heavy_of(symbol: &str) -> Option<&'static str> {
    Some(match symbol {
        "─" => "━",
        "│" => "┃",
        "┌" => "┏",
        "┐" => "┓",
        "└" => "┗",
        "┘" => "┛",
        _ => return None,
    })
}
