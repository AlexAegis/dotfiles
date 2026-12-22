use super::{actions, api_text};
use crate::{
    Client, Page,
    gestures::{Control, LONG_MUTE, SHORT_MUTE},
    theme::{CAUTION, DANGER, HEADING, Ink, LABEL, SMALL, bright},
};
use command_center_api::EntryKind;
use rune::{El, ScrollSpec, col, el, row, text};

fn toolbar(client: &Client, page: &Page, ink: &Ink, width: f32) -> El {
    let narrow = width < 800.0;
    let snapshot = &page.snapshot;
    let title = if narrow {
        format!(
            "Queue: {}",
            snapshot.prompts.len() + snapshot.notifications.len()
        )
    } else {
        "Queue".to_owned()
    };
    let mut bar = row()
        .key("bar")
        .w_full()
        .h(46.0)
        .px(16.0)
        .gap(if narrow { 6.0 } else { 14.0 })
        .center_y()
        .fill(ink.rail)
        .border_sides([0.0, 0.0, 1.0, 0.0], ink.line)
        .child(text(title).font(HEADING).color(ink.text));
    if snapshot.stale {
        bar = bar.child(
            text("Stale")
                .key("stale")
                .font(HEADING)
                .color(bright(DANGER)),
        );
    }
    if let Some(minutes) = page.mute_minutes_left() {
        bar = bar.child(
            text(format!("Mute: {minutes} min"))
                .font(SMALL)
                .color(ink.dim),
        );
    }
    bar = bar.child(el().grow(1.0));
    if width >= 960.0 {
        let questions = snapshot
            .prompts
            .iter()
            .filter(|p| p.details.kind == EntryKind::Question)
            .count();
        for (name, count) in [
            ("PERMISSIONS", snapshot.prompts.len() - questions),
            ("QUESTIONS", questions),
            ("NOTIFICATIONS", snapshot.notifications.len()),
        ] {
            bar = bar.child(
                row()
                    .gap(6.0)
                    .center_y()
                    .child(text(name).font(LABEL).color(ink.dim))
                    .child(text(count.to_string()).font(HEADING).color(ink.text)),
            );
        }
    }
    if page.mute_minutes_left().is_some() {
        bar = bar.child(actions::small(client, Control::Unmute, "Unmute", ink, None));
    } else {
        bar = bar
            .child(actions::small(
                client,
                Control::Mute(SHORT_MUTE),
                "Mute 10 min",
                ink,
                None,
            ))
            .child(actions::small(
                client,
                Control::Mute(LONG_MUTE),
                "1 hour",
                ink,
                None,
            ));
    }
    bar
}

pub fn view(client: &Client, page: &Page, ink: &Ink, width: f32) -> El {
    let snapshot = &page.snapshot;
    let mut header = col()
        .key("header")
        .w_full()
        .child(toolbar(client, page, ink, width));
    let failures = client.board.gestures.failures();
    if !failures.is_empty() {
        let mut results = col()
            .key("command-results")
            .role("status")
            .w_full()
            .max_h(88.0)
            .scroll(ScrollSpec::default())
            .px(16.0);
        for reason in failures {
            results = results.child(
                api_text::line(reason, HEADING, bright(CAUTION))
                    .w_full()
                    .wrap_anywhere()
                    .py(4.0),
            );
        }
        header = header.child(results);
    }
    if let Some(status) = client.buttons.instructions().as_ref().or(client
        .board
        .gestures
        .status
        .as_ref())
    {
        header = header.child(
            api_text::line(status, HEADING, bright(CAUTION))
                .key("status")
                .role("status")
                .w_full()
                .wrap_anywhere()
                .px(16.0)
                .py(4.0),
        );
    }
    if snapshot.stopped {
        header = header.child(
            text(format!(
                "Queue stopped: {}",
                command_center_api::START_COMMAND
            ))
            .key("stopped")
            .font(SMALL)
            .color(bright(DANGER))
            .w_full()
            .wrap_anywhere()
            .padding(10.0),
        );
    }
    if !snapshot.errors.is_empty() {
        let mut errors = col()
            .key("errors")
            .w_full()
            .max_h(72.0)
            .scroll(ScrollSpec::default())
            .px(16.0);
        for error in &snapshot.errors {
            errors = errors.child(
                api_text::line(error, SMALL, bright(DANGER))
                    .w_full()
                    .wrap_anywhere(),
            );
        }
        header = header.child(errors);
    }
    header
}
