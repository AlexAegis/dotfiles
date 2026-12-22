use super::*;
use rune::{
    Mods, PointerButton,
    PointerButton::{Primary, Secondary},
    WindowEvent,
    a11y::Action,
};

const APPROVE: &str = "Approve once";
const OUTSIDE: (f32, f32) = (2.0, 2.0);
const TIMER: f64 = 0.1;

mod paste;
mod timestamps;
mod visibility;

fn transition(rt: &mut Runtime<Client>, event: &WindowEvent) {
    rt.update_if(|client, tx| {
        let changed = window_event(client, event, tx);
        assert!(!changed || !event.is_consumable());
        changed
    });
}

fn focus(rt: &mut Runtime<Client>, focused: bool) {
    transition(rt, &WindowEvent::Focused(focused));
    rt.window_focus(focused);
}

fn button(rt: &mut Runtime<Client>, button: PointerButton, pressed: bool, (x, y): (f32, f32)) {
    let _input = rune_core::input_scope::time::arrived_now();
    route(rt, button, pressed, (x, y));
}

fn route(rt: &mut Runtime<Client>, button: PointerButton, pressed: bool, (x, y): (f32, f32)) {
    transition(
        rt,
        &WindowEvent::PointerButton {
            button,
            pressed,
            position: Some((x, y)),
            mods: Mods::NONE,
        },
    );
    match (button, pressed) {
        (Primary, true) => rt.pointer_down(x, y),
        (Primary, false) => rt.pointer_up(x, y),
        (Secondary, true) => rt.secondary_down(x, y),
        (Secondary, false) => rt.secondary_up(x, y),
        _ => unreachable!(),
    }
}

pub(in crate::app::tests) fn primary(rt: &mut Runtime<Client>, name: &str) {
    let position = rt.find(name).unwrap();
    button(rt, Primary, true, position);
    button(rt, Primary, false, position);
}

fn outside(rt: &mut Runtime<Client>) {
    rt.pointer_move(OUTSIDE.0, OUTSIDE.1);
    button(rt, Primary, false, OUTSIDE);
}

fn timer(rt: &mut Runtime<Client>) {
    rt.update(|_, tx| tx.wake_after(Duration::from_millis(50)));
    rt.frame(FRAME);
    assert!(rt.wake_deadline().is_some());
}

fn fresh(rt: &mut Runtime<Client>, controls: &Controls) {
    let target = rt
        .state
        .board
        .newest()
        .unwrap()
        .prompt()
        .unwrap()
        .target
        .clone();
    primary(rt, APPROVE);
    rt.frame(FRAME);
    decision(controls, &Decision::ApproveOnce, &target);
}

#[test]
fn should_take_only_the_first_complete_click_across_a_due_timer() {
    for next in ["none", "outside", "held", "Decline", APPROVE] {
        let snapshot = open();
        let target = snapshot.prompts[0].target.clone();
        let (mut rt, controls) = connected(snapshot);
        timer(&mut rt);
        let at = rt.find(APPROVE).unwrap();
        primary(&mut rt, APPROVE);
        match next {
            "none" => {}
            "outside" => {
                let other = rt.find("Decline").unwrap();
                button(&mut rt, Primary, true, other);
                outside(&mut rt);
            }
            "held" => button(&mut rt, Primary, true, at),
            key => primary(&mut rt, key),
        }
        rt.frame(TIMER);
        decision(&controls, &Decision::ApproveOnce, &target);
        if next == "held" {
            outside(&mut rt);
            rt.frame(FRAME);
            none(&controls);
        }
    }
}

#[test]
fn should_cancel_a_press_when_the_control_moves_leaves_or_changes_target() {
    for change in ["moved", "gone", "revision", "outside", "timer"] {
        let (mut rt, controls) = connected(open());
        let at = rt.find(APPROVE).unwrap();
        button(&mut rt, Primary, true, at);
        rt.frame(FRAME);
        none(&controls);
        match change {
            "moved" => rt.set_viewport((1000.0, 520.0), 1.0),
            "gone" => show(&controls, Snapshot::default()),
            "outside" => outside(&mut rt),
            _ => show(&controls, open()),
        }
        rt.frame(FRAME);
        if change == "timer" {
            timer(&mut rt);
        }
        if change != "outside" {
            button(&mut rt, Primary, false, at);
        }
        if change == "timer" {
            button(&mut rt, Primary, true, at);
            outside(&mut rt);
        }
        rt.frame(TIMER);
        none(&controls);
        if change == "gone" {
            show(&controls, open());
            rt.frame(FRAME);
        }
        fresh(&mut rt, &controls);
    }
}

#[test]
fn should_reject_overlaps_and_repeated_downs_in_native_event_order() {
    for step in [FRAME, TIMER] {
        for overlap in [Primary, Secondary] {
            let (mut rt, controls) = connected(open());
            timer(&mut rt);
            let at = rt.find(APPROVE).unwrap();
            button(&mut rt, Primary, true, at);
            button(&mut rt, overlap, true, at);
            if overlap == Secondary {
                button(&mut rt, Secondary, false, at);
            }
            button(&mut rt, Primary, false, at);
            rt.frame(step);
            none(&controls);
            fresh(&mut rt, &controls);
        }
    }
}

#[test]
fn should_refuse_a_click_that_did_not_start_a_gesture() {
    for closed in [false, true] {
        for prior in [false, true] {
            let (mut rt, controls) = connected(if closed { sample() } else { open() });
            let at = rt.find(APPROVE).unwrap();
            if prior {
                button(&mut rt, Primary, true, at);
                button(&mut rt, Secondary, true, at);
                outside(&mut rt);
            } else {
                button(&mut rt, Secondary, true, OUTSIDE);
            }
            primary(&mut rt, APPROVE);
            rt.frame(FRAME);
            none(&controls);
            if closed {
                assert!(rt.state.board.gestures.shake.is_some());
                show(&controls, open());
            } else {
                assert!(texts(&rt).contains(&"Click not taken: press again".into()));
            }
            button(&mut rt, Secondary, false, at);
            rt.frame(FRAME);
            fresh(&mut rt, &controls);
        }
    }
}

#[test]
fn should_require_the_missing_release_after_regaining_focus() {
    for missing in [Primary, Secondary] {
        for mode in ["queued", "timer", "revision", "selection", "release"] {
            let (mut rt, controls) = connected(open());
            focus(&mut rt, true);
            timer(&mut rt);
            let at = rt.find(APPROVE).unwrap();
            button(&mut rt, Primary, true, at);
            if missing == Secondary {
                button(&mut rt, Secondary, true, at);
                outside(&mut rt);
            }
            focus(&mut rt, false);
            focus(&mut rt, true);
            let hint = format!("Release {missing:?} or click it here to resume");
            if mode != "queued" {
                rt.frame(TIMER);
                assert!(texts(&rt).contains(&hint), "{mode} {missing:?}");
            }
            if mode == "revision" {
                show(&controls, open());
                rt.frame(FRAME);
            } else if mode == "selection" {
                tap(&mut rt, letter("j"));
                tap(&mut rt, letter("k"));
            }
            if missing == Secondary {
                for _ in 0..2 {
                    primary(&mut rt, APPROVE);
                    if mode != "queued" {
                        rt.frame(FRAME);
                        assert!(texts(&rt).contains(&hint));
                        none(&controls);
                    }
                }
            }
            if mode != "release" {
                button(&mut rt, missing, true, at);
            }
            button(&mut rt, missing, false, at);
            rt.frame(TIMER);
            none(&controls);
            assert_eq!(rt.state.buttons.instructions(), None, "{mode} {missing:?}");
            assert!(!texts(&rt).contains(&hint), "{mode} {missing:?}");
            assert!(
                !texts(&rt).contains(&"Click not taken: press again".into()),
                "{mode} {missing:?}"
            );
            fresh(&mut rt, &controls);
        }
    }
}

#[test]
fn should_reject_a_click_after_a_local_change_even_if_reverted() {
    for change in ["selection", "outside", "reverted"] {
        let mut snapshot = open();
        snapshot.prompts.remove(1);
        let index = usize::from(change == "selection");
        let target = snapshot.prompts[index].target.clone();
        let (mut rt, controls) = connected(snapshot);
        if change == "selection" {
            rt.key(event(letter("j")));
        } else {
            if change == "outside" {
                let at = rt.find(APPROVE).unwrap();
                button(&mut rt, Primary, true, at);
                outside(&mut rt);
            }
            rt.key(event(Key::Right));
            if change == "reverted" {
                rt.key(event(Key::Left));
            }
        }
        primary(&mut rt, APPROVE);
        rt.frame(FRAME);
        none(&controls);
        assert!(
            texts(&rt).contains(&"View changed: press again".into()),
            "{change}"
        );
        primary(&mut rt, APPROVE);
        rt.frame(FRAME);
        decision(&controls, &Decision::ApproveOnce, &target);
    }
}

#[test]
fn should_take_a_fresh_click_with_or_without_window_focus() {
    for focused in [false, true] {
        let (mut rt, controls) = connected(open());
        if focused {
            focus(&mut rt, true);
        }
        assert_eq!(rt.window_focused(), focused);
        fresh(&mut rt, &controls);
    }
}

#[test]
fn should_keep_accessibility_and_keyboard_decisions_independent_of_pointer_records() {
    for mode in ["outside", "held", "key", "release"] {
        let snapshot = open();
        let target = snapshot.prompts[0].target.clone();
        let (mut rt, controls) = connected(snapshot);
        let at = rt.find(APPROVE).unwrap();
        if mode == "release" {
            rt.key(event(letter("a")));
        } else {
            button(&mut rt, Primary, true, at);
        }
        rt.frame(FRAME);
        if mode == "outside" {
            outside(&mut rt);
        }
        match mode {
            "key" => tap(&mut rt, letter("d")),
            "release" => primary(&mut rt, "Decline"),
            _ => assert!(rt.accessibility_action("Decline", Action::Click, None)),
        }
        rt.frame(FRAME);
        decision(&controls, &Decision::Decline, &target);
        match mode {
            "release" => {
                rt.key_up(event(letter("a")));
            }
            "outside" => {}
            _ => button(&mut rt, Primary, false, at),
        }
        rt.frame(FRAME);
        none(&controls);
    }
}

#[test]
fn should_refuse_an_accessibility_press_on_a_closed_or_unseen_action() {
    let (mut rt, controls) = connected(sample());
    assert!(rt.accessibility_action(APPROVE, Action::Click, None));
    rt.frame(FRAME);
    none(&controls);
    show(&controls, open());
    assert!(rt.accessibility_action(APPROVE, Action::Click, None));
    rt.frame(FRAME);
    none(&controls);
    assert!(rt.accessibility_action(APPROVE, Action::Click, None));
    rt.frame(FRAME);
    let target = &rt.state.board.newest().unwrap().prompt().unwrap().target;
    decision(&controls, &Decision::ApproveOnce, target);
}

fn check_activation(rt: &mut Runtime<Client>, controls: &Controls, names: &[&'static str]) {
    for &name in names {
        assert!(rt.find(name).is_some(), "{name}");
        rt.update(move |_, tx| tx.focus(name, true));
        rt.frame(FRAME);
        assert!(!rt.elements().iter().any(|e| e.focused), "{name}");
        tap(rt, letter(" "));
        assert!(rt.state.board.gestures.unarmed());
        none(controls);
        rt.key(event(Key::Enter));
        rt.frame(FRAME);
        assert!(rt.state.board.gestures.unarmed(), "{name}");
        rt.key_up(event(Key::Enter));
        rt.frame(FRAME);
        none(controls);
        assert!(rt.state.board.draft.is_none());
    }
}

#[test]
fn should_route_space_and_return_only_through_the_selected_action() {
    let mut snapshot = open();
    snapshot.muted_until = None;
    let target = snapshot.prompts[0].target.clone();
    let form = snapshot.prompts[1].target.clone();
    let (mut rt, controls) = connected(snapshot);
    tap(&mut rt, Key::Tab);
    tap(&mut rt, Key::Tab);
    check_activation(
        &mut rt,
        &controls,
        &[APPROVE, "Decline", "Message", "Mute 10 min", "1 hour"],
    );
    tap(&mut rt, Key::Tab);
    tap(&mut rt, Key::Enter);
    decision(&controls, &Decision::ApproveOnce, &target);

    tap(&mut rt, letter("j"));
    tap(&mut rt, letter("1"));
    tap(&mut rt, Key::Tab);
    tap(&mut rt, Key::Tab);
    check_activation(
        &mut rt,
        &controls,
        &["option/0", "option/1", "Type answer", "Send answers"],
    );
    tap(&mut rt, Key::Tab);
    tap(&mut rt, Key::Enter);
    decision(
        &controls,
        &Decision::Respond(vec![command_center_api::Selection {
            choices: vec![0],
            typed: None,
        }]),
        &form,
    );
    tap(&mut rt, letter("j"));
    tap(&mut rt, letter("j"));
    tap(&mut rt, Key::Tab);
    check_activation(&mut rt, &controls, &["Dismiss"]);
    tap(&mut rt, Key::Tab);
    tap(&mut rt, Key::Enter);
    assert!(matches!(
        controls.submitted.try_recv(),
        Ok(Command::Dismiss { .. })
    ));
    none(&controls);
}
