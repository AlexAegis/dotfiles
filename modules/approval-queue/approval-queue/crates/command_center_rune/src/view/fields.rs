use super::api_text;
use crate::theme::{Ink, LABEL, MONO};
use command_center_api::{Field, FieldValue};
use rune::{El, col};

pub fn view(field: &Field, ink: &Ink) -> El {
    let mut body = col().w_full().gap(6.0).child(
        api_text::line(&field.name, LABEL, ink.dim)
            .w_full()
            .wrap_anywhere(),
    );
    let value = match &field.value {
        FieldValue::Command(value) => api_text::code(value, "sh", ink),
        FieldValue::File { path, content } => {
            body = body.child(
                api_text::line(path, MONO, ink.text)
                    .w_full()
                    .wrap_anywhere(),
            );
            let language = path.rsplit_once('.').map_or("text", |(_, ext)| ext);
            api_text::code(content, language, ink)
        }
        FieldValue::Text(value) => api_text::code(value, "text", ink),
        FieldValue::Structured(value) => api_text::code(value, "json", ink),
        FieldValue::Edit { before, after } => api_text::edit(before, after, ink),
    };
    body.child(
        col()
            .padding(12.0)
            .radius(8.0)
            .fill(ink.surface)
            .w_full()
            .child(value),
    )
}
