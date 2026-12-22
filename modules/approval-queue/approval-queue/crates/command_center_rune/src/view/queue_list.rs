use crate::{
    Client, Item, Page,
    theme::{HEADING, Ink, LABEL, NOTICE, SMALL, bright, tint},
};
use command_center_api::display_text::{age, origin_label, visible_line, visible_preview};
use rune::{El, ScrollSpec, col, el, row, text};

use super::{api_text, kind_label, verdict};

struct RequestRow {
    kind: &'static str,
    hue: f32,
    title: String,
    source: String,
    session: String,
    status: Option<(&'static str, f32)>,
    origin: String,
    since: u64,
}

impl RequestRow {
    fn label(&self) -> String {
        let mut name = format!("{}: {}, {}", self.kind, self.title, self.source);
        if !self.session.is_empty() {
            name.push(' ');
            name.push_str(&self.session);
        }
        name.push_str(", ");
        name.push_str(&self.origin);
        if let Some((status, _)) = self.status {
            name.push_str(", ");
            name.push_str(status);
        }
        name
    }
}

fn request_row(item: Item<'_>) -> RequestRow {
    match item {
        Item::Prompt(p) => {
            let d = &p.details;
            let (kind, hue) = kind_label(d.kind);
            RequestRow {
                kind,
                hue,
                title: api_text::prompt_title(d),
                source: visible_preview(d.tool.chars()),
                session: api_text::session_start(&d.session),
                status: d.judge.as_ref().and_then(|j| verdict::status(&j.state)),
                origin: origin_label(&d.user, d.user_is_verified, &d.folder),
                since: d.received,
            }
        }
        Item::Notification(n) => {
            let n = &n.notification;
            RequestRow {
                kind: "NOTIFICATION",
                hue: NOTICE,
                title: visible_line(&n.content.title),
                source: visible_preview(n.content.host.chars()),
                session: api_text::session_start(n.content.session.as_deref().unwrap_or_default()),
                status: None,
                origin: origin_label(
                    &n.user,
                    n.user_is_verified,
                    n.content.folder.as_deref().unwrap_or(""),
                ),
                since: n.created_at,
            }
        }
    }
}

pub fn view(page: &Page, ink: &Ink, drafting: bool) -> El {
    let mut list = col()
        .key("requests")
        .w_full()
        .grow(2.0)
        .min_h(0.0)
        .scroll(ScrollSpec::default());
    for item in page.items() {
        let key = item.key();
        let selected = page.selection.as_ref() == Some(&key);
        let request = request_row(item);
        let name = request.label();
        let RequestRow {
            kind,
            hue,
            title,
            source,
            session,
            status,
            origin,
            since,
        } = request;
        let elapsed = age((page.now_millis / 1000).saturating_sub(since));
        let mut header = row().w_full().center_y();
        if selected {
            let selected_key = key.clone();
            header = header
                .key("selected-request")
                .on_mount(move |_: &mut Client, tx| {
                    tx.scroll_into_view(selected_key.clone());
                    tx.live_only();
                });
        }
        header = header
            .gap(8.0)
            .child(text(kind).font(LABEL).color(bright(hue)));
        let mut metadata = row()
            .w_full()
            .gap(8.0)
            .child(api_text::plain(origin, SMALL, ink.dim).grow(1.0).truncate())
            .child(
                api_text::plain(source, SMALL, ink.dim)
                    .max_w(164.0)
                    .truncate(),
            );
        if !session.is_empty() {
            metadata = metadata.child(
                api_text::plain(session, SMALL, ink.dim)
                    .max_w(76.0)
                    .truncate(),
            );
        }
        if let Some((label, color)) = status {
            header = header.child(
                text(label)
                    .font(SMALL)
                    .color(bright(color))
                    .shrink()
                    .truncate(),
            );
        }
        let entry = col()
            .key(key.clone())
            .role("button")
            .a11y_selected(selected)
            .focusable(!drafting)
            .preserve_focus_on_press(drafting)
            .aria_disabled(drafting)
            .focus_ring(2.0, -3.0, ink.text)
            .hover_fill(if selected { tint(hue) } else { ink.surface })
            .label(name)
            .w_full()
            .px(16.0)
            .py(10.0)
            .gap(4.0)
            .fill(if selected { tint(hue) } else { ink.rail })
            .border_sides(
                [0.0, 0.0, 0.0, 3.0],
                if selected { bright(hue) } else { ink.rail },
            )
            .child(
                header
                    .child(el().grow(1.0))
                    .child(text(elapsed).font(SMALL).color(ink.dim)),
            )
            .child(
                api_text::plain(title, HEADING, ink.text)
                    .w_full()
                    .truncate(),
            )
            .child(metadata)
            .on_press(move |client: &mut Client| {
                client.board.select(key.clone(), rune::commit_generation());
            });
        list = list.child(entry);
    }
    list
}
