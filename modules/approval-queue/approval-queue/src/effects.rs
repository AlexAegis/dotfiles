use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Color, Modifier},
};
use tachyonfx::{Effect, Interpolation, Motion, SimpleRng, fx};

use crate::judge_state::{JudgeState, Judgment};

pub const SLIDE_IN_MILLIS: u64 = 300;
pub const SLIDE_OUT_MILLIS: u64 = 200;
pub const FLASH_MILLIS: u64 = 200;
pub const STRIPE_STEP_MILLIS: u64 = 120;
pub const BOUNCE_PERIOD_MILLIS: u64 = 1_500;
pub const BOUNCE_MILLIS: u64 = 200;
pub const BUBBLE_PERIOD_MILLIS: u64 = 2_000;
pub const BUBBLE_START_MILLIS: u64 = 900;
pub const BUBBLE_STEP_MILLIS: u64 = 150;
pub const SHIMMER_STEP_MILLIS: u64 = 90;
pub const TITLE_WAVE_MILLIS: u64 = 600;
pub const STRIPE_DARK: Color = Color::Blue;
pub const STRIPE_LIGHT: Color = Color::LightBlue;
pub const SHIMMER_LEVELS: [Color; 4] = [Color::DarkGray, Color::Gray, Color::White, Color::Gray];
const STRIPE_WIDTH: u16 = 2;
const WAVE_HALF_WIDTH: u64 = 2;
const BUBBLE_FRAMES: [&str; 3] = ["o", "O", "*"];
const FLASH_LIGHTNESS: f32 = 0.6;

pub fn run_effect(mut effect: Effect, elapsed_millis: u64, buffer: &mut Buffer, area: Rect) {
    let area = area.intersection(buffer.area);
    if area.is_empty() {
        return;
    }
    let millis = u32::try_from(elapsed_millis).unwrap_or(u32::MAX);
    effect.process(tachyonfx::Duration::from_millis(millis), buffer, area);
}

pub fn slide_in(buffer: &mut Buffer, area: Rect, elapsed_millis: u64, duration_millis: u64) {
    run_effect(
        fx::slide_in(
            Motion::RightToLeft,
            3,
            0,
            Color::Reset,
            (timer_millis(duration_millis), Interpolation::CubicIn),
        )
        .with_rng(SimpleRng::new(1)),
        elapsed_millis,
        buffer,
        area,
    );
}

pub fn slide_out(buffer: &mut Buffer, area: Rect, elapsed_millis: u64) {
    run_effect(
        fx::slide_out(
            Motion::LeftToRight,
            3,
            0,
            Color::Reset,
            (timer_millis(SLIDE_OUT_MILLIS), Interpolation::CubicIn),
        )
        .with_rng(SimpleRng::new(1)),
        elapsed_millis,
        buffer,
        area,
    );
}

pub fn flash(buffer: &mut Buffer, area: Rect, elapsed_millis: u64, duration_millis: u64) {
    if elapsed_millis >= duration_millis {
        return;
    }
    run_effect(
        fx::lighten(
            Some(FLASH_LIGHTNESS),
            Some(FLASH_LIGHTNESS),
            (timer_millis(duration_millis), Interpolation::QuadOut),
        )
        .reversed(),
        elapsed_millis,
        buffer,
        area,
    );
}

pub fn title_wave(buffer: &mut Buffer, area: Rect, elapsed_millis: u64) {
    if elapsed_millis >= TITLE_WAVE_MILLIS {
        return;
    }
    let travel = u64::from(area.width) + 2 * WAVE_HALF_WIDTH;
    let front = elapsed_millis * travel / TITLE_WAVE_MILLIS;
    for position in cells_of(buffer, area) {
        let reach = u64::from(position.x - area.x) + WAVE_HALF_WIDTH;
        let cell = &mut buffer[position];
        match front.checked_sub(reach) {
            None if reach - front > WAVE_HALF_WIDTH => {
                cell.set_symbol(" ");
            }
            Some(behind) if behind > WAVE_HALF_WIDTH => {}
            Some(0) | None => {
                cell.set_fg(Color::Black).set_bg(Color::White);
            }
            Some(_) => {
                cell.set_fg(Color::Black).set_bg(Color::Gray);
            }
        }
    }
}

pub fn title_shimmer(buffer: &mut Buffer, area: Rect, now_millis: u64) {
    let step = now_millis / SHIMMER_STEP_MILLIS;
    for position in cells_of(buffer, area) {
        let bubble = noise(u64::from(position.x), step / 3) % 2;
        let level = (u64::from(position.x) + step + bubble) % 4;
        buffer[position].set_fg(SHIMMER_LEVELS[usize::try_from(level).unwrap_or(0)]);
    }
}

pub fn review_stripes(buffer: &mut Buffer, area: Rect, since_millis: u64) {
    let shift = since_millis / STRIPE_STEP_MILLIS;
    for position in cells_of(buffer, area) {
        let band =
            (u64::from(position.x) + u64::from(position.y) + shift) / u64::from(STRIPE_WIDTH);
        let background = if band.is_multiple_of(2) {
            STRIPE_DARK
        } else {
            STRIPE_LIGHT
        };
        buffer[position].set_fg(Color::White).set_bg(background);
    }
}

pub fn review_bounce(buffer: &mut Buffer, area: Rect, room: Rect, since_millis: u64) {
    if since_millis % BOUNCE_PERIOD_MILLIS >= BOUNCE_MILLIS || area.width < 3 {
        return;
    }
    let room = room.intersection(buffer.area);
    let cycle = since_millis / BOUNCE_PERIOD_MILLIS;
    if cycle == 0 {
        return;
    }
    let letters: Vec<Position> = cells_of(buffer, area)
        .filter(|position| buffer[*position].symbol() != " ")
        .collect();
    if letters.is_empty() {
        return;
    }
    let count = 1 + usize::from(noise(cycle, 7).is_multiple_of(2));
    for index in 0..count {
        let pick = usize::try_from(noise(cycle, index as u64)).unwrap_or(0) % letters.len();
        let letter = letters[pick];
        let Some(above_y) = letter.y.checked_sub(1) else {
            continue;
        };
        let above = Position::new(letter.x, above_y);
        if !room.contains(above) {
            continue;
        }
        let cell = buffer[letter].clone();
        buffer[above] = cell.clone();
        buffer[above].set_bg(Color::Reset);
        buffer[letter].set_symbol(" ");
    }
}

pub fn review_bubbles(buffer: &mut Buffer, area: Rect, since_millis: u64) {
    let in_cycle = since_millis % BUBBLE_PERIOD_MILLIS;
    let Some(frame) = in_cycle
        .checked_sub(BUBBLE_START_MILLIS)
        .map(|after| after / BUBBLE_STEP_MILLIS)
        .and_then(|frame| BUBBLE_FRAMES.get(usize::try_from(frame).ok()?))
    else {
        return;
    };
    if area.width == 0 {
        return;
    }
    let cycle = since_millis / BUBBLE_PERIOD_MILLIS;
    let x = if cycle.is_multiple_of(2) {
        area.x
    } else {
        area.right() - 1
    };
    let position = Position::new(x, area.y);
    if buffer.area.contains(position) {
        let cell = &mut buffer[position];
        cell.set_symbol(frame).set_fg(Color::White);
        cell.modifier.insert(Modifier::BOLD);
    }
}

pub fn sparkle(buffer: &mut Buffer, area: Rect, elapsed_millis: u64, seed: u64) {
    let step = elapsed_millis / 60;
    for position in cells_of(buffer, area) {
        let cell_key = u64::from(position.x) * 31 + u64::from(position.y);
        if noise(cell_key ^ seed, step).is_multiple_of(9) {
            let cell = &mut buffer[position];
            cell.set_symbol("*").set_fg(Color::White);
            cell.modifier.insert(Modifier::BOLD);
        }
    }
}

pub fn review_motion(
    buffer: &mut Buffer,
    mark: Rect,
    room: Rect,
    judgment: Option<&Judgment>,
    flash_elapsed: Option<u64>,
    now_millis: u64,
) {
    let Some(Judgment {
        state: JudgeState::InReview { judging: true, .. },
        at,
    }) = judgment
    else {
        return;
    };
    let since = now_millis.saturating_sub(*at);
    review_stripes(buffer, mark, since);
    review_bubbles(buffer, mark, since);
    if let Some(elapsed) = flash_elapsed {
        flash(buffer, mark, elapsed, FLASH_MILLIS);
    }
    review_bounce(buffer, mark, room, since);
}

pub fn title_motion(
    buffer: &mut Buffer,
    title: Rect,
    is_pending: bool,
    wave_elapsed: Option<u64>,
    now_millis: u64,
) {
    if is_pending {
        title_shimmer(buffer, title, now_millis);
    }
    if let Some(elapsed) = wave_elapsed {
        title_wave(buffer, title, elapsed);
    }
}

fn cells_of(buffer: &Buffer, area: Rect) -> impl Iterator<Item = Position> + use<> {
    area.intersection(buffer.area).positions()
}

fn noise(key: u64, step: u64) -> u64 {
    let mixed = key
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add(step.wrapping_mul(0xBF58_476D_1CE4_E5B9));
    (mixed ^ (mixed >> 29)).wrapping_mul(0x94D0_49BB_1331_11EB) >> 32
}

fn timer_millis(millis: u64) -> u32 {
    u32::try_from(millis).unwrap_or(u32::MAX)
}
