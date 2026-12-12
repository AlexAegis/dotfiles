/// The text with `&`, `<` and `>` escaped, for a reader that takes markup,
/// such as a notification server with `body-markup`.
#[must_use]
pub fn escape_markup(text: &str) -> String {
    let mut markup = String::with_capacity(text.len());
    for character in text.chars() {
        match entity(character) {
            Some(entity) => markup.push_str(entity),
            None => markup.push(character),
        }
    }
    markup
}

/// The text as markup that shows exactly the text. A known tag at the start
/// makes `Text.AutoText` of Qt Quick show it as styled text
/// (`Qt::mightBeRichText`), also when it has no other markup. A space at the
/// start or after a space or a line break, and each line break, keep their
/// place. A tab shows as one space: no entity keeps it.
#[must_use]
pub fn rich_text(text: &str) -> String {
    let mut markup = String::from("<span>");
    let mut is_after_space = true;
    for character in text.chars() {
        match (entity(character), character) {
            (Some(entity), _) => markup.push_str(entity),
            (None, ' ') if is_after_space => markup.push_str("&nbsp;"),
            (None, '\n') => markup.push_str("<br>"),
            (None, other) => markup.push(other),
        }
        is_after_space = matches!(character, ' ' | '\n');
    }
    markup.push_str("</span>");
    markup
}

const fn entity(character: char) -> Option<&'static str> {
    match character {
        '&' => Some("&amp;"),
        '<' => Some("&lt;"),
        '>' => Some("&gt;"),
        _ => None,
    }
}
