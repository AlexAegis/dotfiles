use crate::{
    Item, Page,
    theme::{DANGER, HEADING, Ink, bright},
};
use rune::{El, row, text};

pub fn view(page: &Page, item: Item<'_>, ink: &Ink) -> El {
    let mut actions = row()
        .w_full()
        .center_y()
        .gap(10.0)
        .padding(12.0)
        .border_sides([1.0, 0.0, 0.0, 0.0], ink.line);
    let labels: &[&str] = match item {
        Item::Notification(_) => &["Dismiss"],
        Item::Prompt(p) if p.details.questions.is_some() => &["Send answers", "Decline"],
        Item::Prompt(_) => {
            if let Some((action, millis)) = page.countdown() {
                actions = actions.child(
                    text(format!("{action}: in {} s", millis.div_ceil(1000)))
                        .font(HEADING)
                        .color(if action == "Decline" {
                            bright(DANGER)
                        } else {
                            ink.dim
                        }),
                );
            }
            &["Approve once", "Decline"]
        }
    };
    for &label in labels {
        actions = actions.child(
            text(label)
                .key(label)
                .role("button")
                .label(label)
                .disabled(true)
                .font(HEADING)
                .color(ink.dim)
                .fill(ink.surface)
                .radius(6.0)
                .padding(10.0),
        );
    }
    actions
}
