use super::{actions, api_text, draft, fields, kind_label, questions, verdict};
use crate::{
    Client, Item, Page,
    theme::{BODY, CAUTION, DISPLAY, HEADING, Ink, LABEL, MONO, NOTICE, SMALL, bright},
};
use command_center_api::{FieldValue, PromptDetails, display_text::age};
use rune::{Cx, El, ScrollSpec, col, row, text};

pub fn view(client: &Client, page: &Page, ink: &Ink, cx: &Cx<Client>) -> El {
    let detail = col().key("detail").grow(1.0).min_w(0.0).min_h(0.0);
    if client.board.draft.as_ref().is_some_and(|d| d.departed) {
        return detail.justify_center().child(draft::view(client, ink));
    }
    let Some(item) = page.selected() else {
        return detail
            .center()
            .child(text("No requests waiting").font(DISPLAY).color(ink.dim));
    };
    let scroll_key = item.scroll_key(page);
    let mut content = col().w_full().gap(14.0).padding(20.0);
    match item {
        Item::Prompt(p) => {
            let viewport = page
                .question()
                .and_then(|_| cx.layout(&scroll_key))
                .unwrap_or_default();
            content = prompt(content, &p.details, page, ink, client, viewport);
        }
        Item::Notification(n) => {
            let data = &n.notification;
            let notice = &data.content;
            content = content
                .child(text("NOTIFICATION").font(LABEL).color(bright(NOTICE)))
                .child(
                    api_text::line(&notice.title, DISPLAY, ink.text)
                        .w_full()
                        .wrap_anywhere(),
                )
                .child(
                    api_text::origin(
                        &data.user,
                        data.user_is_verified,
                        notice.folder.as_deref().unwrap_or(""),
                        HEADING,
                        ink.dim,
                    )
                    .w_full()
                    .wrap_anywhere(),
                );
            content = content.child(metadata(
                data.user_is_verified,
                [
                    ("Host", Some(&notice.host)),
                    ("Session", notice.session.as_ref()),
                    ("Folder", notice.folder.as_ref()),
                ],
                ink,
            ));
            if let Some(value) = &notice.body {
                content = content.child(
                    api_text::line(value, BODY, ink.text)
                        .w_full()
                        .wrap_anywhere(),
                );
            }
        }
    }
    let bottom = if client.board.draft.is_some() {
        draft::view(client, ink)
    } else {
        actions::view(
            client,
            page,
            item,
            ink,
            cx.window_size().0,
            cx.is_reduced_motion(),
        )
    };
    detail
        .child(
            col()
                .key(scroll_key)
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .scroll(ScrollSpec::default())
                .child(content),
        )
        .child(bottom)
}

fn prompt(
    mut content: El,
    d: &PromptDetails,
    page: &Page,
    ink: &Ink,
    client: &Client,
    viewport: [f32; 4],
) -> El {
    let now = page.now_millis;
    let (kind, hue) = kind_label(d.kind);
    let mut header = row()
        .center_y()
        .w_full()
        .gap(10.0)
        .child(text(kind).font(LABEL).color(bright(hue)))
        .child(
            api_text::line(&d.tool, HEADING, ink.text)
                .grow(1.0)
                .min_w(0.0)
                .wrap_anywhere(),
        )
        .child(
            text(format!(
                "Waits: {}",
                age((now / 1000).saturating_sub(d.received))
            ))
            .font(SMALL)
            .color(ink.dim),
        );
    if d.list_only {
        header = header.child(text("List only").font(SMALL).color(ink.dim));
    }
    content = content.child(header);
    if d.title_pending {
        content = content.child(text("Title pending").font(SMALL).color(ink.dim));
    }
    content = content.child(
        api_text::plain(api_text::prompt_title(d), DISPLAY, ink.text)
            .w_full()
            .wrap_anywhere(),
    );
    content = content.child(
        api_text::origin(&d.user, d.user_is_verified, &d.folder, HEADING, ink.dim)
            .w_full()
            .wrap_anywhere(),
    );
    content = content.child(verdict::view(d, ink)).child(metadata(
        d.user_is_verified,
        [
            ("Host", Some(&d.host)),
            ("Session", Some(&d.session)),
            ("Folder", Some(&d.folder)),
            ("Mode", Some(&d.mode)),
        ],
        ink,
    ));
    if let Some(reason) = &d.reason {
        content = content.child(
            api_text::line(reason, BODY, ink.dim)
                .w_full()
                .wrap_anywhere(),
        );
    }
    if let Some(question) = page.question() {
        content = content.child(questions::view(question, page, client, ink, viewport));
    }
    if let Some(message) = page.answers().and_then(|a| a.message.as_deref()) {
        content = content
            .child(text("Message").font(LABEL).color(ink.dim))
            .child(
                api_text::line(message, BODY, ink.text)
                    .w_full()
                    .wrap_anywhere(),
            );
    }
    let file_path = d.fields.iter().find_map(|field| match &field.value {
        FieldValue::File { path, .. } => Some(path),
        _ => None,
    });
    for field in &d.fields {
        match (field.name.as_str(), &field.value) {
            ("questions", FieldValue::Structured(_)) if d.questions.is_some() => {}
            ("file_path", FieldValue::Text(path)) if Some(path) == file_path => {}
            _ => content = content.child(fields::view(field, ink)),
        }
    }
    content
}

fn metadata<const N: usize>(
    verified: bool,
    values: [(&'static str, Option<&String>); N],
    ink: &Ink,
) -> El {
    let mut block = col().gap(3.0).w_full();
    if !verified {
        block = block.child(text("Unverified user").font(SMALL).color(bright(CAUTION)));
    }
    for (name, value) in values {
        let Some(value) = value else { continue };
        block = block.child(
            row()
                .w_full()
                .child(text(name).font(SMALL).color(ink.dim).w(72.0))
                .child(
                    api_text::line(value, MONO, ink.text)
                        .grow(1.0)
                        .wrap_anywhere(),
                ),
        );
    }
    block
}
