use crate::{
    Client,
    board::DraftKind,
    theme::{BODY, HEADING, Ink, REVIEW, bright},
};
use command_center_api::question::MAX_MESSAGE_CHARS;
use rune::{El, Tx, col, row, text, text_input};

pub fn view(client: &Client, ink: &Ink) -> El {
    let mut body = col().w_full().padding(12.0).gap(8.0).fill(ink.rail);
    let Some(draft) = &client.board.draft else {
        return body;
    };
    let label = match draft.kind {
        DraftKind::Message => "Message",
        DraftKind::Typed => "Your answer",
        DraftKind::Changed => "Questions changed: answers cleared",
    };
    let blocked = client.board.text_blocked();
    let mut heading = col().grow(1.0).min_w(0.0).gap(2.0).child(
        text(label)
            .font(HEADING)
            .color(ink.text)
            .w_full()
            .wrap_anywhere(),
    );
    if draft.departed {
        let status = draft
            .departure
            .as_ref()
            .and_then(|j| super::verdict::status(&j.state));
        let (name, hue) = status.unwrap_or(("Prompt left the queue", REVIEW));
        heading = heading.child(
            text(name)
                .font(BODY)
                .color(bright(hue))
                .w_full()
                .wrap_anywhere(),
        );
    }
    if blocked {
        body = body.child(
            text(crate::gestures::NOT_QUIET)
                .key("wait-for-input")
                .font(BODY)
                .color(ink.dim)
                .w_full()
                .wrap_anywhere(),
        );
    }
    let field = text_input(&client.editor, BODY)
        .key("draft")
        .label(label)
        .focusable(!blocked)
        .max_len(MAX_MESSAGE_CHARS)
        .on_edit(|client: &mut Client| &mut client.editor)
        .color(ink.text)
        .fill(ink.surface)
        .w_full()
        .h(40.0)
        .padding(10.0)
        .focus_ring(1.5, 0.0, bright(REVIEW));
    let close = if draft.departed || draft.kind == DraftKind::Changed {
        "Close"
    } else {
        "Done"
    };
    let done = text(close)
        .key("done")
        .role("button")
        .label(close)
        .focusable(false)
        .font(HEADING)
        .color(bright(REVIEW))
        .padding(6.0)
        .on_press(|client: &mut Client, tx: &mut Tx| {
            if client.board.text_input() {
                client
                    .board
                    .close_draft(&client.editor.text, true, rune::commit_generation());
                client.editor = rune::TextEdit::default();
                tx.blur();
            }
        });
    let header = row()
        .key("draft-header")
        .w_full()
        .center_y()
        .gap(10.0)
        .child(heading)
        .child(done);
    let body = body.child(header);
    if draft.kind == DraftKind::Changed {
        body.child(
            text("Press Enter or Esc to return to the queue")
                .font(BODY)
                .color(ink.dim)
                .w_full()
                .wrap_anywhere(),
        )
    } else {
        body.child(field)
    }
}
