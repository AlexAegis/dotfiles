use super::*;
use rune::TouchPhase::{self, Cancelled, Ended, Started};
use rune_core::input_scope::time;

#[test]
fn should_refuse_a_first_click_without_native_transitions() {
    for stamped in [false, true] {
        let (mut rt, controls) = connected(open());
        let (x, y) = rt.find(APPROVE).unwrap();
        {
            let _down = stamped.then(time::arrived_now);
            rt.pointer_down(x, y);
        }
        {
            let _up = stamped.then(time::arrived_now);
            rt.pointer_up(x, y);
        }
        rt.frame(FRAME);
        none(&controls);
        assert!(texts(&rt).contains(&"Click not taken: press again".into()));
        fresh(&mut rt, &controls);
    }
}

#[test]
fn should_require_distinct_increasing_native_timestamps() {
    let end = Instant::now();
    let start = end.checked_sub(Duration::from_millis(10)).unwrap();
    for (down, up) in [
        (None, None),
        (None, Some(end)),
        (Some(start), None),
        (Some(start), Some(start)),
        (Some(end), Some(start)),
    ] {
        for split in [false, true] {
            let (mut rt, controls) = connected(open());
            let at = rt.find(APPROVE).unwrap();
            {
                let _down = time::scope(down);
                route(&mut rt, Primary, true, at);
            }
            if split {
                rt.frame(FRAME);
            }
            {
                let _up = time::scope(up);
                route(&mut rt, Primary, false, at);
            }
            rt.frame(FRAME);
            none(&controls);
            assert!(texts(&rt).contains(&"Click not taken: press again".into()));
            fresh(&mut rt, &controls);
        }
    }
}

fn touch(rt: &mut Runtime<Client>, phase: TouchPhase, (x, y): (f32, f32)) {
    let _input = time::arrived_now();
    transition(
        rt,
        &WindowEvent::Touch {
            id: 8,
            phase,
            x,
            y,
            physical_x: x.into(),
            physical_y: y.into(),
        },
    );
    rt.touch(8, phase, x, y, rt.clock());
}

#[test]
fn should_accept_a_fresh_tap_and_ignore_a_cancelled_touch() {
    for step in [FRAME, TIMER] {
        let (mut rt, controls) = connected(open());
        let at = rt.find(APPROVE).unwrap();
        touch(&mut rt, Started, at);
        touch(&mut rt, Cancelled, at);
        rt.frame(FRAME);
        none(&controls);
        timer(&mut rt);
        touch(&mut rt, Started, at);
        touch(&mut rt, Ended, at);
        rt.frame(step);
        let target = &rt.state.board.newest().unwrap().prompt().unwrap().target;
        decision(&controls, &Decision::ApproveOnce, target);
    }
}

#[test]
fn should_cancel_a_tap_when_another_button_went_down_before_lift() {
    for split in [false, true] {
        let (mut rt, controls) = connected(open());
        let at = rt.find(APPROVE).unwrap();
        touch(&mut rt, Started, at);
        if split {
            rt.frame(FRAME);
        }
        button(&mut rt, Secondary, true, at);
        button(&mut rt, Secondary, false, at);
        touch(&mut rt, Ended, at);
        rt.frame(FRAME);
        none(&controls);
        fresh(&mut rt, &controls);
    }
}

#[test]
fn should_cancel_a_mouse_press_when_a_touch_starts() {
    for finish_touch_first in [true, false] {
        let (mut rt, controls) = connected(open());
        let at = rt.find(APPROVE).unwrap();
        button(&mut rt, Primary, true, at);
        rt.frame(FRAME);
        touch(&mut rt, Started, at);
        if finish_touch_first {
            touch(&mut rt, Ended, at);
        }
        button(&mut rt, Primary, false, at);
        if !finish_touch_first {
            touch(&mut rt, Ended, at);
        }
        rt.frame(FRAME);
        none(&controls);
        assert!(
            !texts(&rt).contains(&"Click not taken: press again".into()),
            "{finish_touch_first}"
        );
        fresh(&mut rt, &controls);
    }
}

#[test]
fn should_cancel_an_active_touch_on_focus_loss() {
    for deliver_end in [true, false] {
        let (mut rt, controls) = connected(open());
        focus(&mut rt, true);
        let at = rt.find(APPROVE).unwrap();
        touch(&mut rt, Started, at);
        rt.frame(FRAME);
        focus(&mut rt, false);
        focus(&mut rt, true);
        if deliver_end {
            touch(&mut rt, Ended, at);
        }
        rt.frame(FRAME);
        none(&controls);
        fresh(&mut rt, &controls);
    }
}

#[test]
fn should_mark_the_window_stale_when_focus_loss_leaves_a_missing_release() {
    let (mut rt, controls) = connected(open());
    focus(&mut rt, false);
    rt.frame(FRAME);
    assert!(!rt.stale());
    focus(&mut rt, false);
    assert!(!rt.stale());
    button(&mut rt, Secondary, true, OUTSIDE);
    rt.frame(FRAME);
    assert!(!rt.stale());
    focus(&mut rt, false);
    assert!(rt.stale());
    rt.frame(FRAME);
    let hint = "Release Secondary or click it here to resume";
    assert!(texts(&rt).contains(&hint.into()));
    button(&mut rt, Secondary, false, OUTSIDE);
    rt.frame(FRAME);
    assert!(!texts(&rt).contains(&hint.into()));
    fresh(&mut rt, &controls);
}

#[test]
fn should_cancel_a_primary_press_on_an_untracked_release() {
    let (mut rt, controls) = connected(open());
    let at = rt.find(APPROVE).unwrap();
    button(&mut rt, Primary, true, at);
    rt.frame(FRAME);
    button(&mut rt, Secondary, false, at);
    button(&mut rt, Primary, false, at);
    rt.frame(FRAME);
    none(&controls);
    assert!(texts(&rt).contains(&"Click not taken: press again".into()));
    fresh(&mut rt, &controls);
}

#[test]
fn should_show_recovery_instructions_when_a_mouse_release_is_dropped_during_touch() {
    for held in [Primary, Secondary] {
        let (mut rt, controls) = connected(open());
        let at = rt.find(APPROVE).unwrap();
        button(&mut rt, held, true, OUTSIDE);
        rt.frame(FRAME);
        touch(&mut rt, Started, at);
        touch(&mut rt, Ended, at);
        rt.frame(FRAME);
        none(&controls);
        let hint = format!("Release {held:?} or click it here to resume");
        assert!(texts(&rt).contains(&hint), "{held:?}");
        if held == Secondary {
            primary(&mut rt, APPROVE);
            rt.frame(FRAME);
            none(&controls);
            assert!(texts(&rt).contains(&hint));
        }
        button(&mut rt, held, true, OUTSIDE);
        button(&mut rt, held, false, OUTSIDE);
        rt.frame(FRAME);
        none(&controls);
        assert_eq!(rt.state.buttons.instructions(), None, "{held:?}");
        assert!(!texts(&rt).contains(&hint), "{held:?}");
        assert!(
            !texts(&rt).contains(&"Click not taken: press again".into()),
            "{held:?}"
        );
        fresh(&mut rt, &controls);
    }
}

#[test]
fn should_not_leave_stale_status_when_clicking_a_closed_button_while_recovering() {
    let (mut rt, controls) = connected(sample());
    focus(&mut rt, true);
    button(&mut rt, Secondary, true, OUTSIDE);
    focus(&mut rt, false);
    focus(&mut rt, true);
    rt.frame(FRAME);
    let hint = "Release Secondary or click it here to resume";
    assert!(texts(&rt).contains(&hint.into()));
    primary(&mut rt, APPROVE);
    rt.frame(FRAME);
    assert!(rt.state.board.gestures.shake.is_none());
    button(&mut rt, Secondary, false, OUTSIDE);
    rt.frame(FRAME);
    assert!(!texts(&rt).contains(&hint.into()));
    assert!(!texts(&rt).contains(&"Action unavailable".into()));
    show(&controls, open());
    rt.frame(FRAME);
    fresh(&mut rt, &controls);
}

#[test]
fn should_not_leave_stale_status_after_same_frame_touch_tap_and_recovery() {
    let (mut rt, controls) = connected(open());
    focus(&mut rt, true);
    button(&mut rt, Secondary, true, OUTSIDE);
    focus(&mut rt, false);
    focus(&mut rt, true);
    rt.frame(FRAME);
    let at = rt.find(APPROVE).unwrap();
    touch(&mut rt, Started, at);
    touch(&mut rt, Ended, at);
    button(&mut rt, Secondary, true, OUTSIDE);
    button(&mut rt, Secondary, false, OUTSIDE);
    rt.frame(FRAME);
    none(&controls);
    assert_eq!(rt.state.buttons.instructions(), None);
    assert!(!texts(&rt).contains(&"Click not taken: press again".into()));
    fresh(&mut rt, &controls);
}

#[test]
fn should_order_recovery_and_later_clicks_in_the_same_frame() {
    let (mut rt, controls) = connected(open());
    focus(&mut rt, true);
    button(&mut rt, Primary, true, OUTSIDE);
    focus(&mut rt, false);
    focus(&mut rt, true);
    rt.frame(FRAME);
    primary(&mut rt, APPROVE);
    primary(&mut rt, APPROVE);
    rt.frame(FRAME);
    let target = rt
        .state
        .board
        .newest()
        .unwrap()
        .prompt()
        .unwrap()
        .target
        .clone();
    decision(&controls, &Decision::ApproveOnce, &target);
    assert_eq!(rt.state.buttons.instructions(), None);
    assert!(!texts(&rt).contains(&"Click not taken: press again".into()));

    let (mut rt, controls) = connected(open());
    focus(&mut rt, true);
    button(&mut rt, Secondary, true, OUTSIDE);
    focus(&mut rt, false);
    focus(&mut rt, true);
    rt.frame(FRAME);
    let at = rt.find(APPROVE).unwrap();
    button(&mut rt, Secondary, true, OUTSIDE);
    button(&mut rt, Secondary, false, OUTSIDE);
    button(&mut rt, Primary, true, at);
    button(&mut rt, Secondary, true, at);
    button(&mut rt, Secondary, false, at);
    button(&mut rt, Primary, false, at);
    rt.frame(FRAME);
    none(&controls);
    assert_eq!(rt.state.buttons.instructions(), None);
    assert!(texts(&rt).contains(&"Click not taken: press again".into()));
    fresh(&mut rt, &controls);

    let (mut rt, controls) = connected(open());
    focus(&mut rt, true);
    rt.frame(FRAME);
    let target = rt
        .state
        .board
        .newest()
        .unwrap()
        .prompt()
        .unwrap()
        .target
        .clone();
    primary(&mut rt, "Decline");
    button(&mut rt, Secondary, true, OUTSIDE);
    focus(&mut rt, false);
    rt.frame(FRAME);
    decision(&controls, &Decision::Decline, &target);
}

#[test]
fn should_keep_a_click_completed_before_a_focus_change_in_the_same_frame() {
    let (mut rt, controls) = connected(open());
    focus(&mut rt, true);
    primary(&mut rt, "Decline");
    focus(&mut rt, false);
    focus(&mut rt, true);
    primary(&mut rt, APPROVE);
    rt.frame(FRAME);
    let target = &rt.state.board.newest().unwrap().prompt().unwrap().target;
    decision(&controls, &Decision::Decline, target);
}

#[test]
fn should_preserve_the_first_decision_in_a_burst_of_clicks() {
    let (mut rt, controls) = connected(open());
    primary(&mut rt, "Decline");
    for _ in 0..256 {
        primary(&mut rt, APPROVE);
    }
    rt.frame(FRAME);
    let target = &rt.state.board.newest().unwrap().prompt().unwrap().target;
    decision(&controls, &Decision::Decline, target);
}

#[test]
fn should_take_the_first_click_after_unused_releases() {
    for split in [true, false] {
        let (mut rt, controls) = connected(open());
        for _ in 0..256 {
            button(&mut rt, Primary, true, OUTSIDE);
            button(&mut rt, Primary, false, OUTSIDE);
        }
        if split {
            rt.frame(FRAME);
            none(&controls);
        }
        fresh(&mut rt, &controls);
    }
}

#[test]
fn should_reject_a_release_that_does_not_match_the_native_pair() {
    let (mut rt, controls) = connected(open());
    let (x, y) = rt.find(APPROVE).unwrap();
    button(&mut rt, Primary, true, (x, y));
    rt.frame(FRAME);
    {
        let _up = time::arrived_now();
        transition(
            &mut rt,
            &WindowEvent::PointerButton {
                button: Primary,
                pressed: false,
                position: Some((x, y)),
                mods: Mods::NONE,
            },
        );
    }
    {
        let _different = time::arrived_now();
        rt.pointer_up(x, y);
    }
    rt.frame(FRAME);
    none(&controls);
    assert!(texts(&rt).contains(&"Click not taken: press again".into()));
    fresh(&mut rt, &controls);
}
