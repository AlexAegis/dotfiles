use std::time::{SystemTime, UNIX_EPOCH};

use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Paragraph},
};

use crate::{
    display_text::visible_line,
    entry_pane::draw_pane,
    entry_row::{draw_entry, draw_notification},
    entry_text::{SESSION_START, age, folder_name},
    judge_deadlines::millis_of,
    list_clock::DrawClocks,
    list_state::{DrawnPane, ListState},
    queue_folder,
    queue_item::QueueItemRef,
    session_state::{Activity, ListedSession},
};

const KEYS: &str =
    "j/k select   PgUp/PgDn scroll   s/S mute pings 10 min/1 hour   u unmute   q quit";
const MESSAGE_KEYS: &str = "Enter or Esc keeps the message for the answer to this prompt";
const OWN_ANSWER_KEYS: &str = "Enter keeps the own answer   Esc closes the text";
/// The lines of one entry in the list: kind, title, details and a gap.
const ENTRY_HEIGHT: u16 = 4;
/// From this width on, the list and the selected prompt are side by side.
const TWO_COLUMN_WIDTH: u16 = 100;

pub fn draw(
    frame: &mut Frame,
    area: Rect,
    state: &ListState,
    now: SystemTime,
    effects_millis: u64,
) -> DrawnPane {
    let clocks = DrawClocks {
        wall_millis: millis_of(now),
        effects_millis,
    };
    let [body_area, footer_area] =
        Layout::vertical([Constraint::Min(6), Constraint::Length(2)]).areas(area);
    let session_count = u16::try_from(state.sessions().len()).unwrap_or(u16::MAX);
    let wanted_session_height = if session_count == 0 {
        0
    } else {
        session_count.saturating_add(2)
    };
    let [list_area, session_area, pane_area] = if body_area.width >= TWO_COLUMN_WIDTH {
        let [left_area, pane_area] =
            Layout::horizontal([Constraint::Percentage(40), Constraint::Fill(1)]).areas(body_area);
        let session_height = wanted_session_height.min(left_area.height / 2);
        let [list_area, session_area] =
            Layout::vertical([Constraint::Fill(1), Constraint::Length(session_height)])
                .areas(left_area);
        [list_area, session_area, pane_area]
    } else {
        let list_height = (body_area.height / 2).min(
            u16::try_from(state.item_count())
                .unwrap_or(u16::MAX)
                .saturating_mul(ENTRY_HEIGHT)
                .saturating_add(2)
                .max(ENTRY_HEIGHT + 2),
        );
        // The sessions take their rows from the pane, not from the prompts
        let session_height =
            wanted_session_height.min(body_area.height.saturating_sub(list_height) / 2);
        Layout::vertical([
            Constraint::Length(list_height),
            Constraint::Length(session_height),
            Constraint::Fill(1),
        ])
        .areas(body_area)
    };
    let session_height = session_area.height;
    draw_list(frame, list_area, state, now, clocks);
    if session_height > 0 {
        draw_sessions(frame, session_area, state.sessions(), now);
    }
    let drawn_pane = draw_pane(frame, pane_area, state, clocks);
    let notice = state.notice().map(visible_line);
    let footer = match (state.message(), state.question_text()) {
        (Some(_), _) if state.message_is_of_selected() => {
            [notice.unwrap_or_default(), MESSAGE_KEYS.to_owned()]
        }
        (Some(typed), _) => [
            format!("Message: {}_", visible_line(typed)),
            notice.unwrap_or_default(),
        ],
        (None, Some(text)) => [
            format!("Own answer: {}_", visible_line(text)),
            notice.unwrap_or_else(|| OWN_ANSWER_KEYS.to_owned()),
        ],
        (None, None) => [notice.unwrap_or_default(), KEYS.to_owned()],
    };
    frame.render_widget(Paragraph::new(footer.map(Line::from).to_vec()), footer_area);
    drawn_pane
}

fn draw_list(
    frame: &mut Frame,
    area: Rect,
    state: &ListState,
    now: SystemTime,
    clocks: DrawClocks,
) {
    let mute = state
        .pings_muted_until()
        .and_then(|until| queue_folder::muted_minutes(until, now));
    let count = state.item_count();
    let mut block = Block::bordered().title(format!(" approval-queue: {count} waiting "));
    // A stopped queue sends no pings, so the border leaves out the mute
    if state.queue_stopped() {
        block = block.title_bottom(" queue stopped ");
    } else if let Some(minutes) = mute {
        block = block.title_bottom(format!(" pings muted for {minutes} min "));
    }
    let inner = block.inner(area);
    let shown = usize::from((inner.height.saturating_add(1) / ENTRY_HEIGHT).max(1));
    let selected = state.selected_index();
    let first = selected.map_or(0, |index| (index + 1).saturating_sub(shown));
    if first > 0 {
        block = block.title_top(Line::from(format!(" above: {first} ")).right_aligned());
    }
    let below = count.saturating_sub(first + shown);
    if below > 0 {
        block = block.title_bottom(Line::from(format!(" below: {below} ")).right_aligned());
    }
    frame.render_widget(block, area);
    if count == 0 {
        frame.render_widget(Paragraph::new("No prompt waits"), inner);
        return;
    }
    let mut top = inner.y;
    for (index, item) in state.items().enumerate().skip(first).take(shown) {
        let height = (ENTRY_HEIGHT - 1).min(inner.bottom().saturating_sub(top));
        let entry_area = Rect::new(inner.x, top, inner.width, height);
        match item {
            QueueItemRef::Prompt(listed) => draw_entry(
                frame,
                entry_area,
                listed,
                state,
                clocks,
                selected == Some(index),
            ),
            QueueItemRef::Notification(listed) => draw_notification(
                frame,
                entry_area,
                listed,
                state,
                clocks,
                selected == Some(index),
            ),
        }
        top = top.saturating_add(ENTRY_HEIGHT);
    }
}

/// Draws one line for each session: its lamp, its folder, what it does
/// since when, its user and the start of its ID. A narrow part cuts the end
/// of the line. The sessions that need the owner come first, then the
/// oldest state.
fn draw_sessions(frame: &mut Frame, area: Rect, sessions: &[ListedSession], now: SystemTime) {
    let now = now
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let mut sessions: Vec<&ListedSession> = sessions.iter().collect();
    sessions.sort_by_key(|listed| {
        let rank = match listed.state.activity {
            Activity::Idle => 0,
            Activity::Waiting => 1,
            Activity::Active => 2,
            Activity::Open => 3,
        };
        (rank, listed.state.since)
    });
    let mut block = Block::bordered().title(format!(" sessions: {} ", sessions.len()));
    let shown = usize::from(block.inner(area).height);
    let below = sessions.len().saturating_sub(shown);
    if below > 0 {
        block = block.title_bottom(Line::from(format!(" below: {below} ")).right_aligned());
    }
    let lines: Vec<Line> = sessions
        .into_iter()
        .take(shown)
        .map(|listed| session_line(listed, now))
        .collect();
    frame.render_widget(Paragraph::new(lines).block(block), area);
}

/// The lamp of a session: full green while a turn runs, half green while
/// the session waits, yellow when idle and empty when activity is unknown.
fn lamp(activity: Activity) -> Span<'static> {
    let (text, color) = match activity {
        Activity::Active => ("[##]", Color::Green),
        Activity::Waiting => ("[# ]", Color::Green),
        Activity::Idle => ("[##]", Color::Yellow),
        Activity::Open => ("[  ]", Color::Reset),
    };
    Span::styled(text, Style::new().fg(color).add_modifier(Modifier::BOLD))
}

fn session_line(listed: &ListedSession, now: u64) -> Line<'static> {
    let state = &listed.state;
    let time = age(now.saturating_sub(state.since));
    let does = match (state.activity, state.waits_for.as_slice()) {
        (Activity::Active, _) => format!("active {time}"),
        (Activity::Idle, _) => format!("idle {time}"),
        (Activity::Open, _) => state.activity.name().to_owned(),
        (Activity::Waiting, []) => format!("waits {time}"),
        (Activity::Waiting, [only]) => format!("waits {time}: {}", visible_line(only)),
        (Activity::Waiting, [first, more @ ..]) => {
            format!("waits {time}: {} (+{})", visible_line(first), more.len())
        }
    };
    let start: String = listed.session.chars().take(SESSION_START).collect();
    Line::from(vec![
        lamp(state.activity),
        Span::raw(format!(
            " {}  {does}  {}  {start}",
            folder_name(&state.folder),
            state.user_text(),
        )),
    ])
}
