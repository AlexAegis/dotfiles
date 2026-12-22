use super::*;
use crate::gestures::Control;

pub(super) fn failure(outcome: Outcome) -> Update {
    Update {
        results: vec![CommandResult {
            sequence: 1,
            outcome,
        }],
        ..Update::default()
    }
}

pub(super) fn reopen(
    rt: &mut Runtime<Client>,
    controls: &Controls,
    outcome: Outcome,
    hidden: bool,
) {
    assert!(texts(rt).contains(&"Sending...".into()));
    assert_eq!(rt.state.board.gestures.pending(), [1]);
    if !hidden {
        rt.settle_all();
        rt.frame(0.0);
    }
    deliver(controls, failure(outcome));
    if hidden {
        rt.set_live_visible(false);
        rt.frame(FRAME);
        rt.set_live_visible(true);
    } else {
        rt.cancel_timer_frame();
        assert_eq!(rt.resting_wake(), Some(true));
        rt.resting_wake_frame(true);
    }
    assert_eq!(rt.state.board.gestures.pending(), Vec::<u64>::new());
    assert!(rt.state.board.enabled(Control::Approve));
}

#[test]
fn should_wait_for_a_draw_after_a_refusal_on_a_wake_or_while_hidden() {
    for hidden in [false, true] {
        for outcome in [Outcome::Refused("Try later".into()), Outcome::Indeterminate] {
            let snapshot = open();
            let target = snapshot.prompts[0].target.clone();
            let (mut rt, controls) = connected(snapshot);
            tap(&mut rt, letter("d"));
            decision(&controls, &Decision::Decline, &target);
            reopen(&mut rt, &controls, outcome, hidden);
            refused_key(&mut rt, &controls, letter("a"));
            tap(&mut rt, letter("a"));
            decision(&controls, &Decision::ApproveOnce, &target);
        }
    }
}

#[test]
fn should_refuse_a_follow_up_key_when_the_decline_fails_in_the_submission_frame() {
    thread_local! {
        static DELIVERY: std::cell::RefCell<Option<(Controls, Update)>> = const { std::cell::RefCell::new(None) };
        static SUBMITTED_AT: std::cell::Cell<Option<Duration>> = const { std::cell::Cell::new(None) };
    }
    for outcome in [Outcome::Refused("Try later".into()), Outcome::Indeterminate] {
        let snapshot = open();
        let target = snapshot.prompts[0].target.clone();
        let (mut rt, controls) = connect_with(snapshot, |app| {
            app.on_key_up_capture(|client, key, tx| {
                let taken = client.key_up(key, tx);
                if key.key == letter("d") {
                    assert_eq!(client.board.gestures.pending(), [1]);
                    SUBMITTED_AT.set(Some(client.board.clock));
                    DELIVERY.with_borrow_mut(|slot| {
                        let (controls, update) = slot.as_mut().unwrap();
                        deliver(controls, std::mem::take(update));
                    });
                    tx.send_key(event(letter("a")));
                }
                taken
            })
            .on_key_capture(|client, key, tx| {
                let taken = client.key_down(key, tx);
                if key.key == letter("a")
                    && let Some(clock) = SUBMITTED_AT.take()
                {
                    assert_eq!(client.board.clock, clock);
                    assert!(client.board.enabled(Control::Approve));
                    assert!(client.board.gestures.unarmed());
                }
                taken
            })
        });
        DELIVERY.set(Some((controls, failure(outcome))));
        tap(&mut rt, letter("d"));
        let (controls, _) = DELIVERY.take().unwrap();
        decision(&controls, &Decision::Decline, &target);
        assert_eq!(SUBMITTED_AT.get(), None);
        assert!(rt.state.board.gestures.status.is_some());
        rt.key_up(event(letter("a")));
        rt.frame(FRAME);
        none(&controls);
        tap(&mut rt, letter("a"));
        decision(&controls, &Decision::ApproveOnce, &target);
    }
}

#[test]
fn should_require_a_draw_after_revealing_the_same_issue() {
    let snapshot = open();
    let target = snapshot.prompts[0].target.clone();
    let (mut rt, controls) = connected(snapshot);
    rt.set_live_visible(false);
    rt.frame(FRAME);
    rt.set_live_visible(true);
    refused_key(&mut rt, &controls, letter("a"));
    tap(&mut rt, letter("a"));
    decision(&controls, &Decision::ApproveOnce, &target);
}

#[test]
fn should_restart_quiet_time_when_a_decision_reopens_while_hidden() {
    let snapshot = open();
    let target = snapshot.prompts[0].target.clone();
    let (mut rt, controls) = connected(snapshot);
    tap(&mut rt, letter("d"));
    decision(&controls, &Decision::Decline, &target);
    rt.set_live_visible(false);
    rt.frame(1.1);
    deliver(&controls, failure(Outcome::Indeterminate));
    rt.frame(FRAME);
    assert!(rt.state.board.enabled(Control::Approve));
    rt.set_live_visible(true);
    rt.frame(FRAME);
    tap(&mut rt, letter("s"));
    none(&controls);
    assert!(texts(&rt).contains(&"Wait one second without typing".into()));
    rt.frame(1.1);
    tap(&mut rt, letter("s"));
    assert!(matches!(
        controls.submitted.try_recv(),
        Ok(Command::Mute(duration)) if duration == Duration::from_mins(10)
    ));
    none(&controls);
}

#[test]
fn should_wait_for_a_frame_showing_a_reopened_action() {
    for notification in [false, true] {
        for outcome in [Outcome::Refused("Try later".into()), Outcome::Indeterminate] {
            let mut snapshot = open();
            let target = snapshot.prompts[0].target.clone();
            let key = if notification {
                snapshot.prompts.clear();
                letter("d")
            } else {
                letter("a")
            };
            let (mut rt, controls) = connected(snapshot);
            tap(&mut rt, letter("d"));
            let first = controls.submitted.try_recv().unwrap();
            assert!(texts(&rt).contains(&"Sending...".into()));
            deliver(&controls, failure(outcome));
            refused_key(&mut rt, &controls, key.clone());
            assert!(!texts(&rt).contains(&"Sending...".into()));
            tap(&mut rt, key);
            if notification {
                assert!(matches!(first, Command::Dismiss { .. }));
                assert_eq!(controls.submitted.try_recv().unwrap(), first);
                none(&controls);
            } else {
                decision(&controls, &Decision::ApproveOnce, &target);
            }
        }
    }
}

#[test]
fn should_not_resume_with_a_snapshot_received_before_an_interruption() {
    let (mut rt, controls) = connected(open());
    show(&controls, open());
    deliver(
        &controls,
        Update {
            interrupted: true,
            ..Update::default()
        },
    );
    rt.frame(FRAME);
    rt.frame(FRAME);
    refused_key(&mut rt, &controls, letter("a"));
    assert!(texts(&rt).contains(&"Queue unavailable".into()));
    let next = open();
    let target = next.prompts[0].target.clone();
    show(&controls, next);
    rt.frame(FRAME);
    tap(&mut rt, letter("a"));
    decision(&controls, &Decision::ApproveOnce, &target);
}

#[test]
fn should_wait_for_a_fresh_snapshot_after_an_interrupted_command() {
    let initial = open();
    let target = initial.prompts[0].target.clone();
    let (mut rt, controls) = connected(initial);
    tap(&mut rt, letter("a"));
    decision(&controls, &Decision::ApproveOnce, &target);
    deliver(
        &controls,
        Update {
            interrupted: true,
            ..failure(Outcome::Indeterminate)
        },
    );
    rt.frame(FRAME);
    assert!(texts(&rt).contains(&"Command outcome unknown".into()));
    refused_key(&mut rt, &controls, letter("d"));
    assert!(texts(&rt).contains(&"Queue unavailable".into()));
    let next = open();
    let target = next.prompts[0].target.clone();
    show(&controls, next);
    rt.frame(FRAME);
    none(&controls);
    tap(&mut rt, letter("d"));
    decision(&controls, &Decision::Decline, &target);
}

#[test]
fn should_wait_for_a_visible_recovery_even_with_the_same_issue() {
    for coalesced in [false, true] {
        let snapshot = open();
        let target = snapshot.prompts[0].target.clone();
        let (mut rt, controls) = connected(snapshot.clone());
        deliver(
            &controls,
            Update {
                interrupted: true,
                ..Update::default()
            },
        );
        if !coalesced {
            rt.frame(FRAME);
            assert!(!rt.state.board.enabled(Control::Approve));
        }
        show(&controls, snapshot);
        refused_key(&mut rt, &controls, letter("a"));
        assert!(rt.state.board.enabled(Control::Approve));
        tap(&mut rt, letter("a"));
        decision(&controls, &Decision::ApproveOnce, &target);
    }
}

#[test]
fn should_cancel_an_approval_when_another_tracked_key_is_pressed_again() {
    for key in [Key::Enter, letter("d")] {
        let snapshot = open();
        let target = snapshot.prompts[0].target.clone();
        let (mut rt, controls) = connected(snapshot);
        rt.key(event(key.clone()));
        rt.frame(FRAME);
        tap(&mut rt, Key::Escape);
        assert!(rt.state.board.gestures.unarmed());
        rt.key(event(letter("a")));
        rt.frame(FRAME);
        assert!(!rt.state.board.gestures.unarmed());
        refused_key(&mut rt, &controls, key);
        rt.key_up(event(letter("a")));
        rt.frame(FRAME);
        none(&controls);
        tap(&mut rt, letter("a"));
        decision(&controls, &Decision::ApproveOnce, &target);
    }
}

#[test]
fn should_preserve_a_stale_snapshot_through_an_interruption_with_only_a_result() {
    let snapshot = open();
    let (mut rt, controls) = connected(snapshot.clone());
    click(&mut rt, "Mute 10 min");
    assert!(matches!(
        controls.submitted.try_recv(),
        Ok(Command::Mute(_))
    ));
    rt.key(event(letter("a")));
    rt.frame(FRAME);
    assert!(!rt.state.board.gestures.unarmed());
    deliver(
        &controls,
        Update {
            interrupted: true,
            snapshot: Some(Snapshot {
                stale: true,
                errors: vec!["Queue scan failed".into()],
                ..snapshot.clone()
            }),
            ..Update::default()
        },
    );
    deliver(
        &controls,
        Update {
            interrupted: true,
            ..failure(Outcome::Refused("Mute failed".into()))
        },
    );
    rt.frame(FRAME);
    assert!(rt.state.board.gestures.unarmed());
    for message in ["Stale", "Queue scan failed", "Mute failed"] {
        assert!(texts(&rt).contains(&message.to_owned()), "{message}");
    }
    rt.key_up(event(letter("a")));
    rt.frame(FRAME);
    refused_key(&mut rt, &controls, letter("d"));
    show(&controls, snapshot.clone());
    rt.frame(FRAME);
    tap(&mut rt, letter("d"));
    decision(&controls, &Decision::Decline, &snapshot.prompts[0].target);
}

#[test]
fn should_follow_the_primary_action_across_form_changes_without_moving_decline() {
    for focus_decline in [false, true] {
        for to_form in [true, false] {
            let mut form = open();
            form.prompts.remove(0);
            let target = form.prompts[0].target.clone();
            let mut plain = form.clone();
            plain.prompts[0].details.questions = None;
            let (initial, changed) = if to_form {
                (plain, form)
            } else {
                (form, plain)
            };
            let (mut rt, controls) = connected(initial);
            if !to_form {
                tap(&mut rt, letter("1"));
            }
            if focus_decline {
                tap(&mut rt, Key::Right);
            }
            show(&controls, changed);
            rt.frame(FRAME);
            let page = rt.state.board.newest().unwrap();
            assert_eq!(
                page.focus,
                if focus_decline {
                    Some(Control::Decline)
                } else {
                    page.primary()
                }
            );
            assert!(page.answers().is_none_or(|a| a.selections.is_empty()));
            let expected = if focus_decline {
                Decision::Decline
            } else if to_form {
                tap(&mut rt, letter("1"));
                Decision::Respond(vec![command_center_api::Selection {
                    choices: vec![0],
                    typed: None,
                }])
            } else {
                Decision::ApproveOnce
            };
            tap(&mut rt, Key::Enter);
            decision(&controls, &expected, &target);
        }
    }
}
