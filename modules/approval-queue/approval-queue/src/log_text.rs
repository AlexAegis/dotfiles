//! The lines that the service writes to the journal.

use anyhow::Error;

use crate::{
    display_text::{user_text, visible_line},
    entry::Entry,
    notification::NotificationOutcome,
    outcome::Outcome,
    session_state::SessionState,
};

/// How one prompt ended. The text of the request shows as the list shows it,
/// so it cannot start a line of its own.
#[must_use]
pub fn served(entry: &Entry, outcome: &Outcome) -> String {
    format!(
        "Prompt of {} for {} in session {}: {outcome}",
        entry.user_text(),
        visible_line(&entry.tool),
        visible_line(&entry.session),
    )
}

/// The state that a session reported. `None` for a session that ended.
#[must_use]
pub fn reported(session: &str, state: Option<&SessionState>) -> String {
    match state {
        Some(state) => format!(
            "Session {} of {}: {}",
            visible_line(session),
            state.user_text(),
            state.activity.name()
        ),
        None => format!("Session {}: ended", visible_line(session)),
    }
}

/// What one notification report did to the queue.
#[must_use]
pub fn notified(id: &str, outcome: &NotificationOutcome) -> String {
    match outcome {
        NotificationOutcome::Active {
            user,
            user_is_verified,
            host,
        } => format!(
            "Notification {} of {} from {}: active",
            visible_line(id),
            user_text(user, *user_is_verified),
            visible_line(host),
        ),
        NotificationOutcome::Dismissed {
            user,
            user_is_verified,
        } => format!(
            "Notification {} of {}: dismissed",
            visible_line(id),
            user_text(user, *user_is_verified),
        ),
        NotificationOutcome::Kept => format!("Notification {}: kept", visible_line(id)),
    }
}

/// Why the service ended without an outcome, with every inner reason.
#[must_use]
pub fn failed(error: &Error) -> String {
    visible_line(&format!("{error:#}"))
}

pub(crate) fn log_failure(result: anyhow::Result<()>) {
    if let Err(error) = result {
        eprintln!("{}", failed(&error));
    }
}
