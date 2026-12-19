use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier, Style},
    text::Line,
    widgets::{Paragraph, Widget, Wrap},
};

use crate::{
    PromptDetails,
    action::Response,
    display_text::visible_line,
    effects::{self, SLIDE_IN_MILLIS, SLIDE_OUT_MILLIS},
    review::{GivenVerdict, Verdict},
    review::{JudgeState, Judgment},
};

pub const BADGE_WIDTH: u16 = 21;
pub const BADGE_HEIGHT: u16 = 3;
pub const BADGE_COLUMN_WIDTH: u16 = BADGE_WIDTH + 1;
pub const MIN_TEXT_WIDTH: u16 = 28;
pub const SHADOW_COLOR: Color = Color::DarkGray;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Badge {
    Safe,
    Suspicious,
    Dangerous,
    DeclinedByJudge,
    ApprovedByJudge,
    Approved,
    DeclinedByOwner,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BadgeChange {
    pub before: Option<Badge>,
    pub after: Badge,
    pub at_millis: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BadgeFrame {
    Rest(Badge),
    SlidingOut(Badge, u64),
    SlidingIn(Badge, u64),
}

impl Badge {
    #[must_use]
    pub fn verdict_of(entry: &PromptDetails) -> Option<Self> {
        Self::of_judge_state(Judgment::state_of(entry.judge.as_ref()))
    }

    #[must_use]
    pub fn event_of(entry: &PromptDetails, answer: Option<&Response>) -> Option<Self> {
        let verdict = Self::verdict_of(entry)?;
        Some(match answer {
            Some(Response::Allow { .. }) => Self::Approved,
            Some(Response::Deny { .. }) => Self::DeclinedByOwner,
            None => verdict,
        })
    }

    #[must_use]
    pub fn of_judge_state(state: &JudgeState) -> Option<Self> {
        match state {
            JudgeState::Judged(given) => Some(match given.verdict {
                Verdict::Safe | Verdict::Capped => Self::Safe,
                Verdict::Suspicious => Self::Suspicious,
                Verdict::Dangerous => Self::Dangerous,
            }),
            JudgeState::DeclinedByJudge(_) => Some(Self::DeclinedByJudge),
            JudgeState::ApprovedByJudge(_) => Some(Self::ApprovedByJudge),
            _ => None,
        }
    }

    #[must_use]
    pub fn word(self) -> &'static str {
        match self {
            Self::Safe => "SAFE",
            Self::Suspicious => "SUSPICIOUS",
            Self::Dangerous => "DANGEROUS",
            Self::DeclinedByJudge | Self::DeclinedByOwner => "DECLINED",
            Self::Approved => "LGTM!",
            Self::ApprovedByJudge => "APPROVED",
        }
    }

    #[must_use]
    pub fn note(self) -> &'static str {
        match self {
            Self::Safe => "needs approval",
            Self::DeclinedByJudge | Self::ApprovedByJudge => "by the judge",
            _ => "",
        }
    }

    #[must_use]
    pub fn colors(self) -> (Color, Color) {
        match self {
            Self::Safe => (Color::Black, Color::Green),
            Self::Suspicious => (Color::Black, Color::Yellow),
            Self::Dangerous | Self::DeclinedByJudge | Self::DeclinedByOwner => {
                (Color::White, Color::Red)
            }
            Self::Approved | Self::ApprovedByJudge => (Color::Black, Color::LightGreen),
        }
    }
}

impl BadgeFrame {
    #[must_use]
    pub fn at(current: Badge, change: Option<&BadgeChange>, now_millis: u64) -> Self {
        let Some(change) = change.filter(|change| change.after == current) else {
            return Self::Rest(current);
        };
        let elapsed = now_millis.saturating_sub(change.at_millis);
        let slide_in_from = match change.before {
            Some(before) if elapsed < SLIDE_OUT_MILLIS => return Self::SlidingOut(before, elapsed),
            Some(_) => SLIDE_OUT_MILLIS,
            None => 0,
        };
        let sliding_in = elapsed - slide_in_from;
        if sliding_in < SLIDE_IN_MILLIS {
            Self::SlidingIn(current, sliding_in)
        } else {
            Self::Rest(current)
        }
    }

    #[must_use]
    pub fn moves(self) -> bool {
        !matches!(self, Self::Rest(_))
    }
}

#[must_use]
pub fn fits_column(inner_width: u16) -> bool {
    inner_width >= BADGE_COLUMN_WIDTH + MIN_TEXT_WIDTH
}

pub fn draw_badge(buffer: &mut Buffer, area: Rect, frame: BadgeFrame) {
    let area = Rect {
        width: area.width.min(BADGE_WIDTH),
        height: area.height.min(BADGE_HEIGHT),
        ..area
    };
    let (badge, motion) = match frame {
        BadgeFrame::Rest(badge) => (badge, None),
        BadgeFrame::SlidingOut(badge, elapsed) => (badge, Some((false, elapsed))),
        BadgeFrame::SlidingIn(badge, elapsed) => (badge, Some((true, elapsed))),
    };
    draw_face(buffer, area, badge);
    match motion {
        Some((true, elapsed)) => effects::slide_in(buffer, area, elapsed, SLIDE_IN_MILLIS),
        Some((false, elapsed)) => effects::slide_out(buffer, area, elapsed),
        None => {}
    }
}

pub fn draw_badge_column(
    buffer: &mut Buffer,
    column: Rect,
    frame: BadgeFrame,
    given: Option<&GivenVerdict>,
) {
    if column.height < 2 {
        return;
    }
    let badge_area = Rect {
        x: column.right().saturating_sub(BADGE_WIDTH),
        y: column.y + 1,
        width: BADGE_WIDTH.min(column.width),
        height: BADGE_HEIGHT.min(column.height - 1),
    };
    draw_badge(buffer, badge_area, frame);
    let text_top = badge_area.bottom() + 1;
    if text_top >= column.bottom() {
        return;
    }
    let text_area = Rect {
        x: badge_area.x,
        y: text_top,
        width: badge_area.width,
        height: column.bottom() - text_top,
    };
    let Some(given) = given else {
        return;
    };
    let mut lines = Vec::new();
    if !given.summary.is_empty() {
        lines.push(Line::from(visible_line(&given.summary)));
        lines.push(Line::default());
    }
    if !given.reason.is_empty() {
        lines.push(Line::styled(
            format!("judge: {}", visible_line(&given.reason)),
            Style::new().add_modifier(Modifier::DIM),
        ));
    }
    Paragraph::new(lines)
        .wrap(Wrap { trim: true })
        .render(text_area, buffer);
}

fn draw_face(buffer: &mut Buffer, area: Rect, badge: Badge) {
    let (foreground, background) = badge.colors();
    let face = Style::new().fg(foreground).bg(background);
    let rows = [
        Line::styled(badge.word(), face.add_modifier(Modifier::BOLD)).centered(),
        Line::styled(badge.note(), face).centered(),
    ];
    for (row, line) in (area.y..area.bottom()).zip(rows) {
        let row_area = Rect {
            y: row,
            height: 1,
            ..area
        };
        buffer.set_style(row_area, face);
        line.render(row_area, buffer);
    }
    if area.height == BADGE_HEIGHT {
        let edge = Rect {
            y: area.bottom() - 1,
            height: 1,
            ..area
        };
        for position in edge.positions() {
            buffer[position]
                .set_symbol("▀")
                .set_style(Style::new().fg(background).bg(SHADOW_COLOR));
        }
    }
}
