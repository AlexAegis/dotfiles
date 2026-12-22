use super::*;

fn request(rt: &mut Runtime<Client>) -> u64 {
    let mut paste = event(Key::Command('v'));
    paste.mods.ctrl = true;
    paste.mods.cmd = true;
    rt.key(paste.clone());
    rt.key_up(paste);
    rt.frame(FRAME);
    assert!(rt.has_pending_paste());
    let requests = rt.take_paste_requests();
    assert_eq!(requests.len(), 1);
    requests[0].id
}

fn finish(rt: &mut Runtime<Client>, id: u64) {
    assert!(rt.has_pending_paste());
    reply(rt, id);
}

fn reply(rt: &mut Runtime<Client>, id: u64) {
    assert!(rt.complete_paste(id, Some(rune::ClipboardContent::new("x"))));
    rt.frame(FRAME);
    assert!(!rt.has_pending_paste());
}

fn overlap(rt: &mut Runtime<Client>, first_up: PointerButton, at: (f32, f32)) {
    button(rt, Primary, true, at);
    button(rt, Secondary, true, at);
    button(rt, first_up, false, at);
    let last = if first_up == Primary {
        Secondary
    } else {
        Primary
    };
    button(rt, last, false, at);
}

#[test]
fn should_cancel_an_overlap_while_a_paste_is_pending() {
    for step in [FRAME, TIMER] {
        for first_up in [None, Some(Primary), Some(Secondary)] {
            let (mut rt, controls) = connected(open());
            let id = request(&mut rt);
            timer(&mut rt);
            let at = rt.find(APPROVE).unwrap();
            if let Some(first) = first_up {
                overlap(&mut rt, first, at);
            } else {
                button(&mut rt, Primary, true, at);
                button(&mut rt, Primary, true, at);
                button(&mut rt, Primary, false, at);
            }
            rt.frame(step);
            none(&controls);
            assert!(texts(&rt).contains(&"Click not taken: press again".into()));
            fresh(&mut rt, &controls);
            finish(&mut rt, id);
            none(&controls);
        }
    }
}

#[test]
fn should_take_both_valid_clicks_around_an_overlap_before_a_paste_reply() {
    for step in [FRAME, TIMER] {
        for first in [Primary, Secondary] {
            let mut snapshot = open();
            snapshot.muted_until = None;
            let target = snapshot.prompts[0].target.clone();
            let (mut rt, controls) = connected(snapshot);
            let id = request(&mut rt);
            timer(&mut rt);
            primary(&mut rt, "Mute 10 min");
            let at = rt.find("Decline").unwrap();
            overlap(&mut rt, first, at);
            primary(&mut rt, APPROVE);
            rt.frame(step);
            assert_eq!(
                controls.submitted.try_recv(),
                Ok(Command::Mute(Duration::from_mins(10)))
            );
            decision(&controls, &Decision::ApproveOnce, &target);
            finish(&mut rt, id);
            none(&controls);
        }
    }
}

#[test]
fn should_require_a_missing_release_while_a_paste_is_pending() {
    for missing in [Primary, Secondary] {
        let (mut rt, controls) = connected(open());
        focus(&mut rt, true);
        let at = rt.find(APPROVE).unwrap();
        button(&mut rt, missing, true, at);
        focus(&mut rt, false);
        focus(&mut rt, true);
        rt.frame(FRAME);
        let hint = format!("Release {missing:?} or click it here to resume");
        assert!(texts(&rt).contains(&hint));
        let id = request(&mut rt);
        primary(&mut rt, APPROVE);
        rt.frame(FRAME);
        none(&controls);
        if missing == Secondary {
            assert!(texts(&rt).contains(&hint));
            button(&mut rt, missing, false, at);
            rt.frame(FRAME);
        }
        assert!(rt.state.buttons.instructions().is_none());
        assert!(!texts(&rt).contains(&hint));
        fresh(&mut rt, &controls);
        finish(&mut rt, id);
        none(&controls);
    }
}

#[test]
fn should_keep_a_fresh_press_when_a_paste_completes_before_release() {
    for late in [false, true] {
        let (mut rt, controls) = connected(open());
        let id = request(&mut rt);
        let at = rt.find(APPROVE).unwrap();
        button(&mut rt, Primary, true, at);
        rt.frame(FRAME);
        if late {
            rt.frame(0.6);
            assert!(!rt.has_pending_paste());
        }
        reply(&mut rt, id);
        none(&controls);
        button(&mut rt, Primary, false, at);
        rt.frame(FRAME);
        let target = &rt.state.board.newest().unwrap().prompt().unwrap().target;
        decision(&controls, &Decision::ApproveOnce, target);
    }
}

#[test]
fn should_cancel_an_armed_press_across_a_clipboard_timeout() {
    for closed in [false, true] {
        let (mut rt, controls) = connected(if closed { sample() } else { open() });
        let id = request(&mut rt);
        let at = rt.find(APPROVE).unwrap();
        button(&mut rt, Primary, true, at);
        rt.frame(FRAME);
        button(&mut rt, Secondary, true, at);
        button(&mut rt, Secondary, false, at);
        rt.frame(0.6);
        assert!(!rt.has_pending_paste());
        reply(&mut rt, id);
        button(&mut rt, Primary, false, at);
        rt.frame(FRAME);
        none(&controls);
        if closed {
            assert!(rt.state.board.gestures.shake.is_some());
            assert!(texts(&rt).contains(&"Action unavailable".into()));
            show(&controls, open());
            rt.frame(FRAME);
        } else {
            assert!(texts(&rt).contains(&"Click not taken: press again".into()));
        }
        fresh(&mut rt, &controls);
    }
}
