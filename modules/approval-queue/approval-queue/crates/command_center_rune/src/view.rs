use crate::{
    Board,
    theme::{BODY, CAUTION, Ink, REVIEW},
};
use command_center_api::EntryKind;
use rune::{El, col, row, text};

mod actions;
mod api_text;
mod bar;
mod fields;
mod prompt;
mod questions;
mod queue_list;
mod session_list;
mod verdict;

fn kind_label(kind: EntryKind) -> (&'static str, f32) {
    match kind {
        EntryKind::Permission => ("PERMISSION", CAUTION),
        EntryKind::Question => ("QUESTION", REVIEW),
    }
}

#[must_use]
pub fn queue<S: 'static>(board: &Board, width: f32, access: fn(&mut S) -> &mut Board) -> El {
    let ink = Ink::dark();
    let root = col().key("queue").w_full().h_full().fill(ink.window);
    let Some(page) = board.newest() else {
        return root
            .center()
            .child(text("Connecting to the queue").font(BODY).color(ink.dim));
    };
    let narrow = width < 800.0;
    let lists = col()
        .key("lists")
        .fill(ink.rail)
        .child(queue_list::view(page, &ink, access))
        .child(session_list::view(page, &ink));
    let content = if narrow {
        col().child(lists.w_full().h(158.0))
    } else {
        row().child(
            lists
                .w(348.0)
                .h_full()
                .border_sides([0.0, 1.0, 0.0, 0.0], ink.line),
        )
    };
    root.child(bar::view(page, &ink, narrow)).child(
        content
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(prompt::view(page, &ink)),
    )
}
