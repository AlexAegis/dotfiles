use super::api_text;
use crate::{
    Page,
    theme::{CAUTION, Ink, LABEL, REVIEW, SAFE, SMALL, bright},
};
use command_center_api::{display_text::age, session::Activity};
use rune::{El, ScrollSpec, col, el, row, text};

pub fn view(page: &Page, ink: &Ink) -> El {
    let mut sessions: Vec<_> = page.snapshot.sessions.iter().collect();
    sessions.sort_by_key(|session| {
        let priority = match session.state.activity {
            Activity::Idle => 0,
            Activity::Waiting => 1,
            Activity::Active => 2,
            Activity::Open => 3,
        };
        (priority, session.state.since)
    });
    let mut list = col()
        .key("sessions")
        .grow(1.0)
        .min_h(0.0)
        .w_full()
        .border_sides([1.0, 0.0, 0.0, 0.0], ink.line)
        .scroll(ScrollSpec::default())
        .px(16.0)
        .py(10.0)
        .gap(9.0)
        .child(
            text(format!("SESSIONS  {}", sessions.len()))
                .font(LABEL)
                .color(ink.dim),
        );
    for session in sessions {
        let s = &session.state;
        let (color, radius) = match s.activity {
            Activity::Active => (bright(SAFE), 4.0),
            Activity::Waiting => (bright(REVIEW), 1.0),
            Activity::Idle => (bright(CAUTION), 4.0),
            Activity::Open => (ink.dim, 1.0),
        };
        let mut header = row()
            .w_full()
            .gap(7.0)
            .center_y()
            .child(el().size(8.0, 8.0).radius(radius).fill(color))
            .child(text(s.activity.name()).font(SMALL).color(color))
            .child(
                api_text::origin(&s.user, s.user_is_verified, &s.folder, SMALL, ink.text)
                    .grow(1.0)
                    .truncate(),
            );
        if s.activity != Activity::Open {
            let since = age((page.now_millis / 1000).saturating_sub(s.since));
            header = header.child(text(since).font(SMALL).color(ink.dim));
        }
        let mut entry = col().w_full().gap(2.0).child(header).child(
            api_text::line(&session.session, SMALL, ink.dim)
                .w_full()
                .truncate(),
        );
        if let (Activity::Waiting, [first, more @ ..]) = (s.activity, s.waits_for.as_slice()) {
            let description = if more.is_empty() {
                first.clone()
            } else {
                format!("{first} (+{})", more.len())
            };
            entry = entry.child(
                api_text::line(&description, SMALL, ink.text)
                    .w_full()
                    .truncate(),
            );
        }
        list = list.child(entry);
    }
    list
}
