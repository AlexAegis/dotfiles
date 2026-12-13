//! Pure display formatting for notifications in the command center.

use ratatui::{
    style::{Color, Modifier, Style},
    text::{Line, Span},
};

use crate::{
    display_text::{SESSION_START, age, folder_name, visible_line, visible_lines},
    notification::{ActiveNotification, ListedNotification},
};

pub(crate) const NOTIFICATION_KIND_WIDTH: u16 = 13;

pub(crate) fn kind_span<'a>() -> Span<'a> {
    Span::styled(
        "NOTIFICATION",
        Style::new().fg(Color::Cyan).add_modifier(Modifier::BOLD),
    )
}

pub(crate) fn row_lines(listed: &ListedNotification) -> Vec<Line<'static>> {
    let notification = &listed.notification;
    let content = &notification.content;
    let mut meta = vec![notification.user_text(), visible_line(&content.host)];
    if let Some(folder) = &content.folder {
        meta.push(folder_name(folder));
    }
    if let Some(session) = &content.session {
        let short: String = visible_line(session).chars().take(SESSION_START).collect();
        meta.push(short);
    }
    vec![
        Line::from(kind_span()),
        Line::from(Span::styled(
            visible_line(&content.title),
            Style::new().add_modifier(Modifier::BOLD),
        )),
        Line::from(meta.join("  ")),
    ]
}

pub(crate) fn row_status(
    notification: &ActiveNotification,
    now_secs: u64,
    is_dismissed: bool,
) -> String {
    if is_dismissed {
        "dismissed".to_owned()
    } else {
        age(now_secs.saturating_sub(notification.created_at))
    }
}

pub(crate) fn pane_title(notification: &ActiveNotification) -> Line<'static> {
    Line::from(vec![
        Span::raw(" "),
        kind_span(),
        Span::raw(format!(": {} ", visible_line(&notification.content.host))),
    ])
}

pub(crate) fn detail(notification: &ActiveNotification) -> (Vec<Line<'static>>, usize) {
    let content = &notification.content;
    let mut lines = vec![Line::from(format!(
        "user {}   host {}",
        notification.user_text(),
        visible_line(&content.host),
    ))];
    if let Some(session) = &content.session {
        lines.push(Line::from(format!("session {}", visible_line(session))));
    }
    if let Some(folder) = &content.folder {
        lines.push(Line::from(format!("folder {}", visible_line(folder))));
    }
    lines.push(Line::default());
    let title_index = lines.len();
    lines.push(Line::from(Span::styled(
        visible_line(&content.title),
        Style::new().add_modifier(Modifier::BOLD),
    )));
    if let Some(body) = &content.body {
        lines.push(Line::default());
        lines.extend(visible_lines(body).into_iter().map(Line::from));
    }
    (lines, title_index)
}
