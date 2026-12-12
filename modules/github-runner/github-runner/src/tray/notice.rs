use std::{collections::HashMap, io::ErrorKind};

use zbus::{Message, blocking::Connection, message::Flags, zvariant::Value};

use crate::{
    systemd_units::SYSTEMD_ANSWER_TIME,
    tray::{
        children::{ChildEnd, ChildOutcome, MAX_CHILDREN, NotStarted},
        commands::{TrayCommand, UnitCommand},
        launch::{CHILD_TIMEOUT, ChildCommand},
        markup::escape_markup,
        view::TrayView,
    },
};

const OUTPUT_HINT: &str = "journalctl --user -u aegis-runner-tray.service shows its output";

/// A desktop notification. The body is plain text; `send` escapes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub summary: String,
    pub body: String,
}

#[must_use]
pub fn refused(command: TrayCommand, view: &TrayView) -> Notice {
    Notice {
        summary: format!("{} not sent", command.label()),
        body: format!(
            "The state changed since the menu showed the item. Now: {}",
            view.summary()
        ),
    }
}

#[must_use]
pub fn drain_sent() -> Notice {
    Notice {
        summary: "Drain sent".to_owned(),
        body: "The supervisor drains at the end of its current step; the running jobs finish."
            .to_owned(),
    }
}

#[must_use]
pub fn call_failed(command: UnitCommand, error: &anyhow::Error) -> Notice {
    let bus_error = error
        .chain()
        .find_map(|cause| cause.downcast_ref::<zbus::Error>());
    let body = match bus_error {
        Some(zbus::Error::MethodError(name, message, _)) => match message {
            Some(message) => format!("{name}: {message}"),
            None => name.to_string(),
        },
        Some(zbus::Error::InputOutput(io_error)) if io_error.kind() == ErrorKind::TimedOut => {
            format!(
                "No answer from systemd within {} s; systemd can still run the call.",
                SYSTEMD_ANSWER_TIME.as_secs()
            )
        }
        _ => format!("{error:#}"),
    };
    Notice {
        summary: format!("{} failed", command.label()),
        body,
    }
}

#[must_use]
pub fn not_started(command: &ChildCommand, reason: &NotStarted) -> Notice {
    Notice {
        summary: format!("{} not started", command.label()),
        body: match reason {
            NotStarted::Full => format!("{MAX_CHILDREN} programs still start."),
            NotStarted::Spawn(error) => error.clone(),
        },
    }
}

/// The notice of a child that did not end with exit status 0.
#[must_use]
pub fn child_failed(end: &ChildEnd) -> Option<Notice> {
    let problem = match &end.outcome {
        ChildOutcome::Exited(status) if status.success() => return None,
        ChildOutcome::Exited(status) => status.to_string(),
        ChildOutcome::TimedOut => format!("no end within {} s", CHILD_TIMEOUT.as_secs()),
        ChildOutcome::WaitFailed(error) => format!("end unknown: {error}"),
    };
    Some(Notice {
        summary: format!("{} failed", end.command.label()),
        body: format!("{problem}; {OUTPUT_HINT}"),
    })
}

/// Sends the notice without a wait for the answer of the server.
pub fn send(connection: &Connection, notice: &Notice) -> zbus::Result<()> {
    let actions: &[&str] = &[];
    let hints: HashMap<&str, Value<'_>> = HashMap::new();
    let message = Message::method_call("/org/freedesktop/Notifications", "Notify")?
        .destination("org.freedesktop.Notifications")?
        .interface("org.freedesktop.Notifications")?
        .with_flags(Flags::NoReplyExpected)?
        .build(&(
            "Aegis runner",
            0_u32,
            "",
            notice.summary.as_str(),
            escape_markup(&notice.body).as_str(),
            actions,
            hints,
            -1_i32,
        ))?;
    connection.send(&message)
}
