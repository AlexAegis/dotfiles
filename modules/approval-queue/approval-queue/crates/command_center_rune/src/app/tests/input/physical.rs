use super::*;
use rune::{
    Mods, PhysicalInput, PhysicalKeyCode,
    PhysicalKeyCode::{Enter, KeyA, KeyQ, NumpadEnter},
};

fn send(rt: &mut Runtime<Client>, code: PhysicalKeyCode, key: Key, pressed: bool) {
    rt.physical_key_input(
        PhysicalInput::Key {
            key: code,
            mods: Mods::NONE,
            pressed,
            repeat: false,
            text: None,
            consumed_mods: Mods::NONE,
        },
        event(key),
        None,
    );
    rt.frame(FRAME);
}

#[test]
fn should_pass_the_space_release_to_rune_when_selecting_a_row() {
    thread_local! {
        static CAPTURED: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
    }
    let (mut rt, controls) = connect_with(open(), |app| {
        app.on_key_up_capture(|client, key, tx| {
            assert_eq!(tx.physical_key(), Some(PhysicalKeyCode::Space));
            let taken = client.key_up(key, tx);
            CAPTURED.set(Some(taken));
            taken
        })
    });
    rt.update(|_, tx| tx.focus("prompt/2", true));
    rt.frame(FRAME);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.focused && e.key.as_deref() == Some("prompt/2"))
    );
    assert_eq!(
        rt.state.board.newest().unwrap().selection.as_deref(),
        Some("prompt/1")
    );
    send(&mut rt, PhysicalKeyCode::Space, letter(" "), true);
    send(&mut rt, PhysicalKeyCode::Space, letter(" "), false);
    assert_eq!(CAPTURED.take(), Some(false));
    assert_eq!(
        rt.state.board.newest().unwrap().selection.as_deref(),
        Some("prompt/2")
    );
    none(&controls);
}

#[test]
fn should_cancel_a_held_answer_when_a_second_key_has_the_same_label() {
    for (first, second, key) in [(Enter, NumpadEnter, Key::Enter), (KeyA, KeyQ, letter("a"))] {
        let snapshot = open();
        let target = snapshot.prompts[0].target.clone();
        let (mut rt, controls) = connected(snapshot);
        send(&mut rt, first, key.clone(), true);
        assert!(!rt.state.board.gestures.unarmed());
        send(&mut rt, second, key.clone(), true);
        assert!(rt.state.board.gestures.unarmed());
        send(&mut rt, second, key.clone(), false);
        send(&mut rt, first, key.clone(), false);
        none(&controls);
        send(&mut rt, second, key.clone(), true);
        none(&controls);
        send(&mut rt, second, key, false);
        decision(&controls, &Decision::ApproveOnce, &target);
    }
}

#[test]
fn should_cancel_approval_when_keypad_enter_arrives_with_main_enter_down() {
    let snapshot = open();
    let target = snapshot.prompts[0].target.clone();
    let (mut rt, controls) = connected(snapshot);
    send(&mut rt, Enter, Key::Enter, true);
    tap(&mut rt, letter("x"));
    assert!(rt.state.board.gestures.unarmed());
    send(&mut rt, KeyA, letter("a"), true);
    assert!(!rt.state.board.gestures.unarmed());
    send(&mut rt, NumpadEnter, Key::Enter, true);
    assert!(rt.state.board.gestures.unarmed());
    send(&mut rt, KeyA, letter("a"), false);
    send(&mut rt, NumpadEnter, Key::Enter, false);
    send(&mut rt, Enter, Key::Enter, false);
    none(&controls);
    tap(&mut rt, letter("a"));
    decision(&controls, &Decision::ApproveOnce, &target);
}

#[test]
fn should_require_the_same_physical_key_and_logical_answer_on_release() {
    let snapshot = open();
    let target = snapshot.prompts[0].target.clone();
    let (mut rt, controls) = connected(snapshot);
    send(&mut rt, KeyQ, letter("a"), true);
    send(&mut rt, KeyA, letter("a"), false);
    none(&controls);
    send(&mut rt, KeyQ, letter("q"), false);
    assert!(rt.state.board.gestures.unarmed());
    none(&controls);
    send(&mut rt, KeyQ, letter("a"), true);
    send(&mut rt, KeyQ, letter("a"), false);
    decision(&controls, &Decision::ApproveOnce, &target);
}
