use super::api_text;
use crate::theme::{BODY, HEADING, Ink, LABEL, REVIEW, bright};
use command_center_api::question::Question;
use rune::{El, col, row, text};

pub fn view(question: &Question, ink: &Ink) -> El {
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
        body = body.child(
            row()
                .gap(12.0)
                .w_full()
                .padding(10.0)
                .fill(ink.surface)
                .radius(6.0)
                .child(
                    text((index + 1).to_string())
                        .font(HEADING)
                        .color(bright(REVIEW)),
                )
                .child(option),
        );
    }
    body
}
