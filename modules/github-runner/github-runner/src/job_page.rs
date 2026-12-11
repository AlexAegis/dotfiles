const DISPLAY_NAME_MAX_CHARS: usize = 80;

#[derive(Clone, Copy, PartialEq, Eq)]
enum NamePiece {
    Graphic(char),
    Space,
    Other,
}

impl NamePiece {
    const fn of(character: char) -> Self {
        if character.is_ascii_graphic() {
            Self::Graphic(character)
        } else if character == ' ' {
            Self::Space
        } else {
            Self::Other
        }
    }
}

/// A job name as plain text for the status file: ASCII graphic characters and
/// single spaces, each run of other characters as one `?`, cut at 80
/// characters, without a space at either end.
#[must_use]
pub fn display_name(raw: &str) -> String {
    let mut cleaned = String::new();
    let mut previous = None;
    for piece in raw.chars().map(NamePiece::of) {
        match piece {
            NamePiece::Graphic(character) => cleaned.push(character),
            NamePiece::Space | NamePiece::Other if previous == Some(piece) => {}
            NamePiece::Space => cleaned.push(' '),
            NamePiece::Other => cleaned.push('?'),
        }
        previous = Some(piece);
    }
    let cut: String = cleaned
        .trim()
        .chars()
        .take(DISPLAY_NAME_MAX_CHARS)
        .collect();
    cut.trim_end().to_owned()
}
