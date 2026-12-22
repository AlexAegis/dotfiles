use super::{actions, api_text};
use crate::theme::SMALL;
use crate::{
    Client, Page,
    gestures::Control,
    theme::{BODY, HEADING, Ink, LABEL, REVIEW, bright, tint},
};
use command_center_api::question::Question;
use rune::{El, col, row, text};

fn heading(question: &Question, page: &Page, ink: &Ink) -> El {
    let answers = page.answers();
    let mut body = col()
        .w_full()
        .gap(8.0)
        .child(
            api_text::line(&question.header, LABEL, bright(REVIEW))
                .w_full()
                .wrap_anywhere(),
        )
        .child(
            api_text::line(&question.question, HEADING, ink.text)
                .w_full()
                .wrap_anywhere(),
        );
    if question.multi_select {
        body = body.child(text("Multiple choices allowed").font(BODY).color(ink.dim));
    }
    if let Some(questions) = page.prompt().and_then(|p| p.details.questions.as_ref())
        && questions.len() > 1
    {
        body = body.child(
            text(format!(
                "Question {} of {}",
                answers.map_or(1, |a| a.index + 1),
                questions.len()
            ))
            .font(SMALL)
            .color(ink.dim),
        );
    }
    body
}

pub fn view(
    question: &Question,
    page: &Page,
    client: &Client,
    ink: &Ink,
    viewport: [f32; 4],
) -> El {
    let answers = page.answers();
    let current = answers.and_then(|a| a.current());
    let mut body = heading(question, page, ink);
    for (index, choice) in question.options.iter().enumerate() {
        let option = col()
            .grow(1.0)
            .min_w(0.0)
            .child(
                api_text::line(&choice.label, HEADING, ink.text)
                    .w_full()
                    .wrap_anywhere(),
            )
            .child(
                api_text::line(&choice.description, BODY, ink.dim)
                    .w_full()
                    .wrap_anywhere(),
            );
        let picked = current.is_some_and(|s| s.choices.contains(&index));
        body = body.child(actions::bind(
            row()
                .key(format!("option/{index}"))
                .role(if question.multi_select {
                    "checkbox"
                } else {
                    "radio"
                })
                .checked(picked)
                .label(command_center_api::display_text::visible_line(
                    &choice.label,
                ))
                .gap(12.0)
                .w_full()
                .padding(10.0)
                .fill(if picked { tint(REVIEW) } else { ink.surface })
                .hover_fill(tint(REVIEW))
                .radius(6.0)
                .child(
                    text((index + 1).to_string())
                        .font(HEADING)
                        .color(bright(REVIEW)),
                )
                .child(option)
                .child(
                    text(if picked { "Selected" } else { "" })
                        .font(HEADING)
                        .color(bright(REVIEW)),
                ),
            client,
            Control::Option(index),
            Some(viewport),
        ));
    }
    if let Some(typed) = current.and_then(|selection| selection.typed.as_deref()) {
        body = body.child(
            api_text::line(typed, BODY, ink.text)
                .w_full()
                .wrap_anywhere(),
        );
    }
    body = body.child(actions::small(
        client,
        Control::Type,
        "Type answer",
        ink,
        Some(viewport),
    ));
    if answers.is_some_and(|a| a.index > 0) {
        body = body.child(actions::small(
            client,
            Control::Back,
            "Back",
            ink,
            Some(viewport),
        ));
    }
    body
}
