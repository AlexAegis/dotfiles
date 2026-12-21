//! Request text for display in a client.

mod line_diff;
pub use line_diff::line_diff;

pub const MAX_TITLE_CHARACTERS: usize = 144;

/// Escape control characters, line breaks and selected invisible characters
/// such as direction overrides. The result fits on one logical line.
#[must_use]
pub fn visible_line(text: &str) -> String {
    visible_chars(text.chars())
}

fn visible_chars(chars: impl Iterator<Item = char>) -> String {
    chars.fold(String::new(), |mut line, character| {
        push_visible(&mut line, character);
        line
    })
}

/// The lines of the text, each as [`visible_line`] shows it.
#[must_use]
pub fn visible_lines(text: &str) -> Vec<String> {
    text.split('\n').map(visible_line).collect()
}

fn push_visible(line: &mut String, character: char) {
    if character.is_control() {
        line.extend(character.escape_default());
    } else if is_invisible(character) {
        line.extend(character.escape_unicode());
    } else {
        line.push(character);
    }
}

/// Like [`visible_line`], limited to [`MAX_TITLE_CHARACTERS`] including
/// the trailing `...` when shortened. Keep each escape complete.
#[must_use]
pub fn visible_preview(chars: impl Iterator<Item = char>) -> String {
    let mut line = String::new();
    let mut count = 0;
    let mut prefix_bytes = 0;
    for character in chars {
        let start = line.len();
        push_visible(&mut line, character);
        count += line[start..].chars().count();
        if count > MAX_TITLE_CHARACTERS {
            line.truncate(prefix_bytes);
            line.push_str("...");
            break;
        }
        if count <= MAX_TITLE_CHARACTERS - 3 {
            prefix_bytes = line.len();
        }
    }
    line
}

/// The characters that show as nothing or as a blank, or that change how the
/// text around them shows, such as the direction overrides: every white space
/// other than the space, and the listed formatting, filler and selector
/// characters. Not every such character of Unicode: the standard library has
/// no table of them.
fn is_invisible(character: char) -> bool {
    (character.is_whitespace() && character != ' ')
        || matches!(
            character,
            '\u{ad}'
                | '\u{34f}'
                | '\u{61c}'
                | '\u{115f}'..='\u{1160}'
                | '\u{17b4}'..='\u{17b5}'
                | '\u{180b}'..='\u{180f}'
                | '\u{200b}'..='\u{200f}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{2800}'
                | '\u{3164}'
                | '\u{fe00}'..='\u{fe0f}'
                | '\u{feff}'
                | '\u{ffa0}'
                | '\u{fff9}'..='\u{fffb}'
                | '\u{1bca0}'..='\u{1bca3}'
                | '\u{1d173}'..='\u{1d17a}'
                | '\u{e0000}'..='\u{e007f}'
                | '\u{e0100}'..='\u{e01ef}'
        )
}

pub const SESSION_START: usize = 8;

/// The name of a user on one line, after `?` when the service could not
/// compare it with the sender of its line. The mark is first, so a short
/// column keeps it.
#[must_use]
pub fn user_text(name: &str, is_verified: bool) -> String {
    visible_chars(user_chars(name, is_verified))
}

fn user_chars(name: &str, is_verified: bool) -> impl Iterator<Item = char> {
    (!is_verified)
        .then_some('?')
        .into_iter()
        .chain(name.chars())
}

#[must_use]
pub fn folder_name(folder: &str) -> String {
    visible_line(basename(folder))
}

fn basename(folder: &str) -> &str {
    folder
        .trim_end_matches('/')
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(folder)
}

/// A [`visible_preview`] of the user and, when present, the folder name.
#[must_use]
pub fn origin_label(user: &str, verified: bool, folder: &str) -> String {
    let separator = if folder.is_empty() { "" } else { " / " };
    visible_preview(
        user_chars(user, verified)
            .chain(separator.chars())
            .chain(basename(folder).chars()),
    )
}

#[must_use]
pub fn age(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds}s"),
        60..3600 => format!("{}m", seconds / 60),
        3600..86_400 => format!("{}h", seconds / 3600),
        _ => format!("{}d", seconds / 86_400),
    }
}
