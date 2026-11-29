use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Paragraph, Wrap},
};

use crate::{
    button_looks::ButtonLooks,
    buttons::{AnswerButton, BUTTON_AREA_HEIGHT, BUTTON_AREA_WIDTH, GREY_FACE, GREY_TEXT},
    display_text::visible_line,
    entry_text::{detail_of, head, kind_span, mark_span, message_field, question_lines},
    list_state::{DrawnPane, ListState},
    queue_units::START_COMMAND,
};

const MIN_DETAIL_HEIGHT: u16 = 4;
const QUESTION_ACTIONS: [(&str, &str); 5] = [
    ("1-9", "Mark"),
    ("t", "Own answer"),
    ("Enter", "Next"),
    ("d", "Decline"),
    ("m", "Message"),
];
const LAST_QUESTION_ACTIONS: [(&str, &str); 5] = [
    ("1-9", "Mark"),
    ("t", "Own answer"),
    ("Enter", "Send"),
    ("d", "Decline"),
    ("m", "Message"),
];
const ACTIONS: [(&str, &str); 3] = [("a", "Approve"), ("d", "Decline"), ("m", "Message")];
const BUTTON_ACTIONS: [(&str, &str); 1] = [("m", "Message")];

fn draw_empty_pane(frame: &mut Frame, area: Rect, state: &ListState) {
    let text = if state.queue_stopped() {
        Paragraph::new(vec![
            Line::from(START_COMMAND),
            Line::default(),
            Line::from(
                "The command above starts the queue. Until then, new prompts wait in the \
                 terminals of their sessions.",
            ),
        ])
        .wrap(Wrap { trim: false })
    } else {
        Paragraph::new("No prompt waits")
    };
    frame.render_widget(text.block(Block::bordered()), area);
}

pub(crate) fn draw_pane(
    frame: &mut Frame,
    area: Rect,
    state: &ListState,
    now_millis: u64,
) -> DrawnPane {
    let Some(listed) = state.selected() else {
        draw_empty_pane(frame, area, state);
        return DrawnPane {
            at_millis: now_millis,
            ..DrawnPane::default()
        };
    };
    let entry = &listed.entry;
    let pane_title = Line::from(vec![
        Span::raw(" "),
        kind_span(entry),
        Span::raw(format!(": {} ", visible_line(&entry.tool))),
    ]);
    let pane_title_width = pane_title.width();
    let mut pane = Block::bordered().title(pane_title);
    if let Some(mark) = mark_span(entry)
        && usize::from(area.width) >= pane_title_width + mark.width() + 3
    {
        pane = pane.title_top(Line::from(mark).right_aligned());
    }
    let inner = pane.inner(area);
    let questions = state.question_draft();
    let (message, is_typed) = message_field(state);
    let has_message = !message.is_empty();
    let has_buttons = questions.is_none()
        && inner.width >= BUTTON_AREA_WIDTH
        && inner.height >= BUTTON_AREA_HEIGHT + MIN_DETAIL_HEIGHT + u16::from(has_message);
    let action_height = if has_buttons { BUTTON_AREA_HEIGHT } else { 1 };
    let message = Paragraph::new(message).wrap(Wrap { trim: false });
    let message_lines = if has_message {
        u16::try_from(message.line_count(inner.width)).unwrap_or(u16::MAX)
    } else {
        0
    };
    let message_height = shown_message_lines(message_lines, inner.height, action_height);
    let message_lines_hidden = message_lines - message_height;
    let [detail_area, message_area, action_area] = Layout::vertical([
        Constraint::Fill(1),
        Constraint::Length(message_height),
        Constraint::Length(action_height),
    ])
    .areas(inner);
    let lines = match &questions {
        Some(draft) => {
            let mut lines = head(entry);
            lines.extend(question_lines(draft));
            lines
        }
        None => detail_of(entry),
    };
    let detail = Paragraph::new(lines).wrap(Wrap { trim: false });
    let scroll_limit = u16::try_from(detail.line_count(detail_area.width))
        .unwrap_or(u16::MAX)
        .saturating_sub(detail_area.height);
    let scroll = state.scroll().min(scroll_limit);
    if scroll > 0 {
        pane = pane.title_top(Line::from(format!(" lines above: {scroll}, PgUp ")).right_aligned());
    }
    if scroll < scroll_limit {
        pane = pane.title_bottom(format!(" lines below: {}, PgDn ", scroll_limit - scroll));
    }
    if message_lines_hidden > 0 {
        pane = pane.title_bottom(
            Line::from(format!(
                " message: {message_lines_hidden} more lines, in a larger window "
            ))
            .right_aligned(),
        );
    }
    frame.render_widget(pane, area);
    frame.render_widget(detail.scroll((scroll, 0)), detail_area);
    let actions = match &questions {
        Some(draft) if draft.is_at_last() => &LAST_QUESTION_ACTIONS[..],
        Some(_) => &QUESTION_ACTIONS[..],
        None if has_buttons => &BUTTON_ACTIONS[..],
        None => &ACTIONS[..],
    };
    let looks = ButtonLooks::of(entry, now_millis);
    if has_buttons {
        let [hint_area, button_area] =
            Layout::horizontal([Constraint::Fill(1), Constraint::Length(BUTTON_AREA_WIDTH)])
                .areas(action_area);
        let label_row = Rect {
            y: hint_area.y + 1,
            height: 1,
            ..hint_area
        };
        frame.render_widget(Paragraph::new(legend(actions, looks)), label_row);
        state.buttons().draw(frame, button_area, looks);
    } else {
        frame.render_widget(Paragraph::new(legend(actions, looks)), action_area);
    }
    let above = if is_typed { message_lines_hidden } else { 0 };
    frame.render_widget(message.scroll((above, 0)), message_area);
    DrawnPane {
        scroll_limit,
        shows_buttons: has_buttons,
        at_millis: now_millis,
    }
}

fn shown_message_lines(message_lines: u16, inner_height: u16, action_height: u16) -> u16 {
    let room = inner_height
        .saturating_sub(MIN_DETAIL_HEIGHT + action_height)
        .max(1);
    message_lines
        .min(room)
        .min(inner_height.saturating_sub(action_height))
}

fn legend(actions: &[(&str, &str)], looks: ButtonLooks) -> Line<'static> {
    let spans: Vec<Span> = actions
        .iter()
        .flat_map(|(key, name)| {
            let (key_style, name_style) = if button_of_key(key)
                .is_some_and(|button| !looks.of_button(button).takes_press())
            {
                (
                    Style::new().fg(GREY_TEXT).bg(GREY_FACE),
                    Style::new().fg(GREY_TEXT),
                )
            } else {
                (Style::new().add_modifier(Modifier::REVERSED), Style::new())
            };
            [
                Span::styled(format!(" {key} "), key_style),
                Span::styled(format!(" {name}   "), name_style),
            ]
        })
        .collect();
    Line::from(spans)
}

fn button_of_key(key: &str) -> Option<AnswerButton> {
    match key {
        "a" => Some(AnswerButton::Approve),
        "d" => Some(AnswerButton::Decline),
        _ => None,
    }
}
