use crate::{
    Client, Item, Page,
    buttons::Release,
    gestures::Control,
    theme::{DANGER, HEADING, Ink, NOTICE, REVIEW, SAFE, SMALL, bright, tint},
};
use command_center_api::review::{JudgeState, Verdict};
use rune::{El, PointerButton, PointerEvent, Tx, col, row, text};

pub fn bind(element: El, client: &Client, control: Control, clip: Option<[f32; 4]>) -> El {
    let inside = move |point: &PointerEvent| {
        (0.0..point.w).contains(&point.x)
            && (0.0..point.h).contains(&point.y)
            && clip.is_none_or(|[x, y, w, h]| {
                (x..x + w).contains(&point.window_x) && (y..y + h).contains(&point.window_y)
            })
    };
    let drafting = client.board.draft.is_some();
    element
        .focusable(false)
        .preserve_focus_on_press(drafting)
        .aria_disabled(!client.board.enabled(control))
        .aria_disabled_pressable(!drafting)
        .on_any_press(
            move |client: &mut Client, button: PointerButton, point: PointerEvent, tx: &mut Tx| {
                let pressed = client.board.draft.is_none()
                    && button == PointerButton::Primary
                    && inside(&point)
                    && client.buttons.observe(point.touch(), tx);
                client.board.pointer_down(control, pressed);
            },
        )
        .on_press(move |client: &mut Client, tx: &mut Tx| {
            if client.board.draft.is_some() {
                return;
            }
            let accessible = tx.press_clicks() == 0;
            if !accessible {
                match client.buttons.release(tx) {
                    Release::Accept => {}
                    Release::Recover => {
                        client.board.gestures.cancel_pointer();
                        return;
                    }
                    Release::Refuse => client.board.gestures.cancel_pointer(),
                }
            }
            let effect = client.board.activate(
                control,
                accessible,
                tx.press_point().as_ref().is_some_and(inside),
                rune::commit_generation(),
            );
            client.apply(effect, tx);
        })
}

pub fn small(
    client: &Client,
    control: Control,
    label: &'static str,
    ink: &Ink,
    clip: Option<[f32; 4]>,
) -> El {
    let pending = client
        .board
        .newest()
        .is_some_and(|p| client.board.gestures.sending(p, control));
    let element = text(if pending { "Sending..." } else { label })
        .key(label)
        .label(label)
        .role("button")
        .font(SMALL)
        .radius(5.0)
        .color(if client.board.enabled(control) {
            ink.text
        } else {
            ink.dim
        })
        .fill(ink.surface)
        .hover_fill(ink.line)
        .press_offset(0.0, 1.0)
        .px(8.0)
        .py(7.0);
    bind(element, client, control, clip)
}

pub fn view(
    client: &Client,
    page: &Page,
    item: Item<'_>,
    ink: &Ink,
    width: f32,
    reduced: bool,
) -> El {
    let mut bottom = col().w_full().border_sides([1.0, 0.0, 0.0, 0.0], ink.line);
    let mut actions = row()
        .key("actions")
        .w_full()
        .center_y()
        .gap(8.0)
        .padding(if width < 400.0 { 6.0 } else { 12.0 });
    let labels: &[(Control, &str, f32)] = match item {
        Item::Notification(_) => &[(Control::Dismiss, "Dismiss", NOTICE)],
        Item::Prompt(p) if p.details.questions.is_some() && !page.last_question() => &[
            (Control::Respond, "Next", REVIEW),
            (Control::Decline, "Decline", DANGER),
        ],
        Item::Prompt(p) if p.details.questions.is_some() => &[
            (Control::Respond, "Send answers", REVIEW),
            (Control::Decline, "Decline", DANGER),
        ],
        Item::Prompt(_) => {
            if let Some((action, millis)) = page.countdown() {
                bottom = bottom.child(
                    text(format!("{action}: in {} s", millis.div_ceil(1000)))
                        .px(12.0)
                        .font(HEADING)
                        .color(if action == "Decline" {
                            bright(DANGER)
                        } else {
                            ink.dim
                        }),
                );
            }
            &[
                (Control::Approve, "Approve once", SAFE),
                (Control::Decline, "Decline", DANGER),
            ]
        }
    };
    if page.prompt().is_some() {
        actions = actions.child(small(client, Control::Message, "Message", ink, None));
    }
    for &(control, label, hue) in labels {
        let board = &client.board;
        let open = board.enabled(control);
        let advised = match page
            .prompt()
            .and_then(|p| p.details.judge.as_ref())
            .map(|j| &j.state)
        {
            Some(JudgeState::Judged(v)) => match v.verdict {
                Verdict::Safe | Verdict::Capped => control == Control::Approve,
                Verdict::Dangerous | Verdict::Suspicious => control == Control::Decline,
            },
            _ => matches!(control, Control::Respond | Control::Dismiss),
        };
        let pending = board.gestures.sending(page, control);
        let (bg, fg) = if pending || board.gestures.held(control) || (open && advised) {
            (bright(hue), ink.window)
        } else if open {
            (tint(hue), bright(hue))
        } else {
            (ink.surface, ink.dim)
        };
        let shaking = board
            .gestures
            .shake
            .filter(|(action, _)| *action == control);
        let offset = shaking.filter(|_| !reduced).map_or(0.0, |(_, end)| {
            let t = end.saturating_sub(board.clock).as_secs_f32();
            (t * 80.0).sin() * t * 14.0
        });
        let outline = if shaking.is_some() {
            bright(DANGER)
        } else if page.focus == Some(control) {
            ink.text
        } else {
            bg
        };
        let button = row()
            .key(label)
            .role("button")
            .label(label)
            .grow(1.0)
            .min_w(0.0)
            .center()
            .h(42.0)
            .radius(6.0)
            .fill(bg)
            .border(1.5, outline)
            .press_offset(0.0, 1.0)
            .child(
                text(if pending { "Sending..." } else { label })
                    .font(HEADING)
                    .color(fg)
                    .offset(offset, 0.0),
            );
        actions = actions.child(bind(button, client, control, None));
    }
    bottom.child(actions)
}
