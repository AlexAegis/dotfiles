use std::sync::Arc;

use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Paragraph, Wrap},
};

use crate::{
    Prompt, PromptDetails, START_COMMAND,
    button_looks::ButtonLooks,
    buttons::{
        AnswerButton, BUTTON_AREA_HEIGHT, BUTTON_AREA_WIDTH, DISMISS_AREA_WIDTH, GREY_FACE,
        GREY_TEXT,
    },
    display_text::visible_line,
    entry_text::{head, kind_span, mark_span, question_lines},
    list_clock::DrawClocks,
    list_state::{DrawnPane, ListState},
    notification::{ListedNotification, view as notification_view},
    pane_motion::{PaneParts, draw_pane_motion, split_badge_column},
    pane_text::PaneLines,
    question_draft::QuestionDraft,
    queue_item::QueueItemRef,
    verdict_badge::{Badge, fits_column},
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
const NOTIFICATION_ACTIONS: [(&str, &str); 1] = [("d", "Dismiss")];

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
    clocks: DrawClocks,
) -> DrawnPane {
    let now_millis = clocks.wall_millis;
    match state.selected_item() {
        None => {
            draw_empty_pane(frame, area, state);
            DrawnPane {
                at_millis: now_millis,
                ..DrawnPane::default()
            }
        }
        Some(QueueItemRef::Prompt(listed)) => draw_prompt_pane(frame, area, listed, state, clocks),
        Some(QueueItemRef::Notification(listed)) => {
            draw_notification_pane(frame, area, listed, state, clocks)
        }
    }
}

fn message_field(state: &ListState) -> (String, bool) {
    match (state.message(), state.kept_message()) {
        (Some(typed), _) if state.message_is_of_selected() => {
            (format!("Message: {}_", visible_line(typed)), true)
        }
        (_, Some(kept)) => (format!("Message: {}", visible_line(kept)), false),
        _ => (String::new(), false),
    }
}

fn draw_prompt_pane(
    frame: &mut Frame,
    area: Rect,
    listed: &Prompt,
    state: &ListState,
    clocks: DrawClocks,
) -> DrawnPane {
    let now_millis = clocks.wall_millis;
    let entry = &listed.details;
    let (mut pane, mut mark_area) = pane_block(entry, area);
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
    let badge =
        Badge::verdict_of(entry).filter(|_| questions.is_none() && fits_column(inner.width));
    let (text_area, column) = split_badge_column(detail_area, badge);
    let text = pane_lines(
        state,
        listed,
        questions.as_ref(),
        badge.is_some(),
        text_area.width,
    );
    let scroll_limit = u16::try_from(text.row_count())
        .unwrap_or(u16::MAX)
        .saturating_sub(text_area.height);
    let scroll = state.scroll().min(scroll_limit);
    if scroll > 0 {
        mark_area = None;
    }
    pane = apply_scroll_titles(pane, scroll, scroll_limit);
    if message_lines_hidden > 0 {
        pane = pane.title_bottom(
            Line::from(format!(
                " message: {message_lines_hidden} more lines, in a larger window "
            ))
            .right_aligned(),
        );
    }
    frame.render_widget(pane, area);
    draw_lines_in_view(frame, text_area, &text, scroll);
    let parts = PaneParts {
        area,
        text_area,
        column,
        title_rows: text.title_rows(),
        scroll,
        mark: mark_area,
    };
    draw_pane_motion(frame.buffer_mut(), listed, state.effects(), &parts, clocks);
    let actions = match &questions {
        Some(draft) if draft.is_at_last() => &LAST_QUESTION_ACTIONS[..],
        Some(_) => &QUESTION_ACTIONS[..],
        None if has_buttons => &BUTTON_ACTIONS[..],
        None => &ACTIONS[..],
    };
    let looks = if !has_buttons && state.answer_of(listed.target.id()).is_some() {
        ButtonLooks::GREY
    } else {
        state.button_looks(listed, now_millis)
    };
    draw_actions(
        frame,
        action_area,
        state,
        actions,
        looks,
        has_buttons,
        now_millis,
    );
    let above = if is_typed { message_lines_hidden } else { 0 };
    frame.render_widget(message.scroll((above, 0)), message_area);
    DrawnPane {
        scroll_limit,
        shows_buttons: has_buttons,
        at_millis: now_millis,
    }
}

fn draw_notification_pane(
    frame: &mut Frame,
    area: Rect,
    listed: &ListedNotification,
    state: &ListState,
    clocks: DrawClocks,
) -> DrawnPane {
    let now_millis = clocks.wall_millis;
    let pane = Block::bordered().title(notification_view::pane_title(&listed.notification));
    let inner = pane.inner(area);
    let has_buttons =
        inner.width >= DISMISS_AREA_WIDTH && inner.height >= BUTTON_AREA_HEIGHT + MIN_DETAIL_HEIGHT;
    let action_height = if has_buttons { BUTTON_AREA_HEIGHT } else { 1 };
    let [detail_area, action_area] =
        Layout::vertical([Constraint::Fill(1), Constraint::Length(action_height)]).areas(inner);
    let text = state
        .pane_text()
        .notification_detail_of(listed, detail_area.width);
    let scroll_limit = u16::try_from(text.row_count())
        .unwrap_or(u16::MAX)
        .saturating_sub(detail_area.height);
    let scroll = state.scroll().min(scroll_limit);
    let pane = apply_scroll_titles(pane, scroll, scroll_limit);
    frame.render_widget(pane, area);
    draw_lines_in_view(frame, detail_area, &text, scroll);
    let looks = if state.stale || state.is_dismissed(&listed.key) {
        ButtonLooks::GREY
    } else {
        ButtonLooks::default()
    };
    if has_buttons {
        state
            .buttons()
            .draw_dismiss(frame, action_area, looks.decline, now_millis);
    } else {
        frame.render_widget(
            Paragraph::new(legend(&NOTIFICATION_ACTIONS, looks)),
            action_area,
        );
    }
    DrawnPane {
        scroll_limit,
        shows_buttons: has_buttons,
        at_millis: now_millis,
    }
}

fn apply_scroll_titles(mut pane: Block<'static>, scroll: u16, scroll_limit: u16) -> Block<'static> {
    if scroll > 0 {
        pane = pane.title_top(Line::from(format!(" lines above: {scroll}, PgUp ")).right_aligned());
    }
    if scroll < scroll_limit {
        pane = pane.title_bottom(format!(" lines below: {}, PgDn ", scroll_limit - scroll));
    }
    pane
}

fn pane_lines(
    state: &ListState,
    listed: &Prompt,
    questions: Option<&QuestionDraft>,
    has_badge_column: bool,
    width: u16,
) -> Arc<PaneLines> {
    match questions {
        Some(draft) => {
            let (mut lines, title_index) = head(&listed.details, has_badge_column);
            lines.extend(question_lines(draft));
            Arc::new(PaneLines::wrap(lines, title_index, width))
        }
        None => state.pane_text().detail_of(listed, has_badge_column, width),
    }
}

fn draw_lines_in_view(frame: &mut Frame, area: Rect, text: &PaneLines, scroll: u16) {
    let (shown_lines, first_row) = text.visible(usize::from(scroll), usize::from(area.height));
    frame.render_widget(
        Paragraph::new(shown_lines)
            .wrap(Wrap { trim: false })
            .scroll((first_row, 0)),
        area,
    );
}

fn pane_block(entry: &PromptDetails, area: Rect) -> (Block<'static>, Option<Rect>) {
    let pane_title = Line::from(vec![
        Span::raw(" "),
        kind_span(entry),
        Span::raw(format!(": {} ", visible_line(&entry.tool))),
    ]);
    let pane_title_width = pane_title.width();
    let pane = Block::bordered().title(pane_title);
    match mark_span(entry) {
        Some(mark) if usize::from(area.width) >= pane_title_width + mark.width() + 3 => {
            let width = u16::try_from(mark.width()).unwrap_or(0);
            let mark_area = Rect::new(area.right() - 1 - width, area.y, width, 1);
            (
                pane.title_top(Line::from(mark).right_aligned()),
                Some(mark_area),
            )
        }
        _ => (pane, None),
    }
}

fn draw_actions(
    frame: &mut Frame,
    action_area: Rect,
    state: &ListState,
    actions: &[(&str, &str)],
    looks: ButtonLooks,
    has_buttons: bool,
    now_millis: u64,
) {
    if !has_buttons {
        frame.render_widget(Paragraph::new(legend(actions, looks)), action_area);
        return;
    }
    let [hint_area, button_area] =
        Layout::horizontal([Constraint::Fill(1), Constraint::Length(BUTTON_AREA_WIDTH)])
            .areas(action_area);
    let label_row = Rect {
        y: hint_area.y + 1,
        height: 1,
        ..hint_area
    };
    frame.render_widget(Paragraph::new(legend(actions, looks)), label_row);
    state.buttons().draw(frame, button_area, looks, now_millis);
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
