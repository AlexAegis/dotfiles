use super::api_text;
use crate::{
    Page,
    theme::{CAUTION, DANGER, HEADING, Ink, LABEL, SMALL, bright},
};
use command_center_api::EntryKind;
use rune::{El, ScrollSpec, col, el, row, text};

pub fn view(page: &Page, ink: &Ink, narrow: bool) -> El {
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
        .gap(16.0)
        .center_y()
        .fill(ink.rail)
        .border_sides([0.0, 0.0, 1.0, 0.0], ink.line)
        .child(text(title).font(HEADING).color(ink.text))
        .child(text("Read only").font(SMALL).color(bright(CAUTION)));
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
    if !narrow {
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
    let mut header = col().w_full().child(bar);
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
