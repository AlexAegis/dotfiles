use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyEventState, KeyModifiers};

use crate::key::Key;

#[must_use]
pub fn key_of(event: KeyEvent) -> Option<Key> {
    if matches!(
        event.code,
        KeyCode::Modifier(_) | KeyCode::CapsLock | KeyCode::NumLock | KeyCode::ScrollLock
    ) {
        return None;
    }
    let modifiers = event.modifiers.difference(KeyModifiers::SHIFT);
    if modifiers == KeyModifiers::CONTROL && event.code == KeyCode::Char('c') {
        return Some(Key::Interrupt);
    }
    if !modifiers.is_empty() {
        return Some(Key::Other(name(event.code, modifiers)));
    }
    Some(match event.code {
        KeyCode::Up => Key::Up,
        KeyCode::Down => Key::Down,
        KeyCode::Left => Key::Left,
        KeyCode::Right => Key::Right,
        KeyCode::Tab => Key::Tab,
        KeyCode::BackTab => Key::BackTab,
        KeyCode::PageUp => Key::PageUp,
        KeyCode::PageDown => Key::PageDown,
        KeyCode::Enter => Key::Enter,
        KeyCode::Esc => Key::Escape,
        KeyCode::Backspace => Key::Backspace,
        KeyCode::Char(character) if event.state.contains(KeyEventState::CAPS_LOCK) => {
            Key::Character(with_caps_lock(character))
        }
        KeyCode::Char(character) => Key::Character(character),
        code => Key::Other(name(code, modifiers)),
    })
}

#[must_use]
pub fn released_key_of(event: KeyEvent) -> Option<Key> {
    key_of(KeyEvent {
        modifiers: KeyModifiers::NONE,
        ..event
    })
}

fn with_caps_lock(character: char) -> char {
    let mut swapped = if character.is_lowercase() {
        character.to_uppercase().collect::<Vec<char>>()
    } else {
        character.to_lowercase().collect()
    };
    match (swapped.pop(), swapped.is_empty()) {
        (Some(single), true) => single,
        _ => character,
    }
}

/// The name of a key for a notice: its modifiers, then its code.
fn name(code: KeyCode, modifiers: KeyModifiers) -> String {
    let modifiers: String = [
        (KeyModifiers::CONTROL, "Ctrl+"),
        (KeyModifiers::ALT, "Alt+"),
        (KeyModifiers::SUPER, "Super+"),
        (KeyModifiers::HYPER, "Hyper+"),
        (KeyModifiers::META, "Meta+"),
    ]
    .into_iter()
    .filter(|(modifier, _)| modifiers.contains(*modifier))
    .map(|(_, text)| text)
    .collect();
    let code = match code {
        KeyCode::Char(' ') => "space".to_owned(),
        KeyCode::Char(character) => character.to_string(),
        KeyCode::F(number) => format!("F{number}"),
        code => format!("{code:?}"),
    };
    format!("{modifiers}{code}")
}
