use approval_queue::{key::Key, terminal_key::key_of};
use ratatui::crossterm::event::{
    KeyCode, KeyEvent, KeyEventKind, KeyEventState, KeyModifiers, ModifierKeyCode,
};

#[test]
fn should_name_each_key_of_the_list() {
    for (code, key) in [
        (KeyCode::Up, Key::Up),
        (KeyCode::Down, Key::Down),
        (KeyCode::Left, Key::Left),
        (KeyCode::Right, Key::Right),
        (KeyCode::Tab, Key::Tab),
        (KeyCode::BackTab, Key::BackTab),
        (KeyCode::PageUp, Key::PageUp),
        (KeyCode::PageDown, Key::PageDown),
        (KeyCode::Enter, Key::Enter),
        (KeyCode::Esc, Key::Escape),
        (KeyCode::Backspace, Key::Backspace),
        (KeyCode::Char('a'), Key::Character('a')),
    ] {
        assert_eq!(key_of(KeyEvent::new(code, KeyModifiers::NONE)), Some(key));
    }
    assert_eq!(
        key_of(KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT)),
        Some(Key::BackTab)
    );
    assert_eq!(
        key_of(KeyEvent::new(KeyCode::Insert, KeyModifiers::NONE)),
        Some(Key::Other("Insert".to_owned()))
    );
}

#[test]
fn should_take_a_key_with_ctrl_or_alt_as_no_plain_key() {
    for (modifiers, prefix) in [
        (KeyModifiers::CONTROL, "Ctrl+"),
        (KeyModifiers::ALT, "Alt+"),
        (KeyModifiers::SUPER, "Super+"),
        (KeyModifiers::CONTROL | KeyModifiers::SHIFT, "Ctrl+"),
        (KeyModifiers::CONTROL | KeyModifiers::ALT, "Ctrl+Alt+"),
    ] {
        for (code, name) in [
            (KeyCode::Char('a'), "a"),
            (KeyCode::Char('d'), "d"),
            (KeyCode::Char(' '), "space"),
            (KeyCode::Enter, "Enter"),
            (KeyCode::F(5), "F5"),
        ] {
            assert_eq!(
                key_of(KeyEvent::new(code, modifiers)),
                Some(Key::Other(format!("{prefix}{name}")))
            );
        }
    }
}

#[test]
fn should_keep_the_character_of_a_key_with_shift() {
    assert_eq!(
        key_of(KeyEvent::new(KeyCode::Char('A'), KeyModifiers::SHIFT)),
        Some(Key::Character('A'))
    );
}

#[test]
fn should_take_ctrl_c_as_the_interrupt_key() {
    assert_eq!(
        key_of(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)),
        Some(Key::Interrupt)
    );
    assert_eq!(
        key_of(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::ALT)),
        Some(Key::Other("Alt+c".to_owned()))
    );
}

#[test]
fn should_name_the_key_of_a_repeat_and_of_a_release() {
    for kind in [KeyEventKind::Repeat, KeyEventKind::Release] {
        assert_eq!(
            key_of(KeyEvent::new_with_kind(
                KeyCode::Char('a'),
                KeyModifiers::NONE,
                kind
            )),
            Some(Key::Character('a'))
        );
    }
}

#[test]
fn should_take_no_key_from_a_modifier_or_lock_key_alone() {
    for code in [
        KeyCode::Modifier(ModifierKeyCode::LeftShift),
        KeyCode::Modifier(ModifierKeyCode::RightControl),
        KeyCode::CapsLock,
        KeyCode::NumLock,
        KeyCode::ScrollLock,
    ] {
        for kind in [KeyEventKind::Press, KeyEventKind::Release] {
            let event = KeyEvent::new_with_kind(code, KeyModifiers::SHIFT, kind);
            assert_eq!(key_of(event), None, "{code:?} {kind:?}");
        }
    }
}

#[test]
fn should_swap_the_case_of_a_letter_while_caps_lock_is_on() {
    let with_caps_lock = |character| {
        let mut event = KeyEvent::new(KeyCode::Char(character), KeyModifiers::NONE);
        event.state = KeyEventState::CAPS_LOCK;
        key_of(event)
    };
    assert_eq!(with_caps_lock('s'), Some(Key::Character('S')));
    assert_eq!(with_caps_lock('S'), Some(Key::Character('s')));
    assert_eq!(with_caps_lock('é'), Some(Key::Character('É')));
    assert_eq!(with_caps_lock('1'), Some(Key::Character('1')));
    assert_eq!(with_caps_lock('ß'), Some(Key::Character('ß')));
}
