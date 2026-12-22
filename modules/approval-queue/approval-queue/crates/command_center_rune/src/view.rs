use crate::{
    Client,
    theme::{BODY, CAUTION, Ink, REVIEW},
};
use command_center_api::EntryKind;
use rune::{Cx, El, Tx, col, row, text};

mod actions;
mod api_text;
mod bar;
mod draft;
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
pub fn queue(client: &Client, cx: &mut Cx<Client>) -> El {
    let ink = Ink::dark();
    let board = &client.board;
    let width = cx.window_size().0;
    let root = col()
        .key("queue")
        .instant_changes()
        .w_full()
        .h_full()
        .fill(ink.window)
        .on_window_focus(Client::focus)
        .on_paste(|client: &mut Client, _: &str, _: &mut Tx| {
            client.board.text_input();
        });
    let Some(page) = board.newest() else {
        return root
            .center()
            .child(text("Connecting to the queue").font(BODY).color(ink.dim));
    };
    let narrow = width < 800.0;
    let lists = col()
        .key("lists")
        .fill(ink.rail)
        .child(queue_list::view(page, &ink, board.draft.is_some()))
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
    root.child(bar::view(client, page, &ink, width)).child(
        content
            .key("content")
            .w_full()
            .grow(1.0)
            .min_h(0.0)
            .child(prompt::view(client, page, &ink, cx)),
    )
}
