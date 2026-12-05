/// A key press of the list, without the terminal library.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Key {
    Up,
    Down,
    Left,
    Right,
    Tab,
    BackTab,
    PageUp,
    PageDown,
    Enter,
    Escape,
    Backspace,
    /// Ctrl-C.
    Interrupt,
    Character(char),
    Other(String),
}

impl Key {
    /// True when the release of `released` ends a press of this key. A letter
    /// matches in either case, because Shift can come or go while it is down.
    pub(crate) fn is_released_by(&self, released: &Key) -> bool {
        match (self, released) {
            (Self::Character(pressed), Self::Character(released)) => {
                pressed.to_lowercase().eq(released.to_lowercase())
            }
            _ => self == released,
        }
    }
}
