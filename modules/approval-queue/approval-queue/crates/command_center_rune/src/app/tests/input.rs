use super::*;
use crate::test_window::Controls;
use command_center_api::{Command, CommandResult, Decision, Outcome, Target};

mod availability;
mod drafts;
mod physical;
pub(super) mod pointer;
mod shutdown;

fn open() -> Snapshot {
    let mut snapshot = sample();
    snapshot.prompts[0].details.actions = snapshot.prompts[2].details.actions;
    snapshot
}

fn deliver(controls: &Controls, update: Update) {
    controls.release.send(Some(update)).unwrap();
    controls.waits.recv_timeout(LIMIT).unwrap();
}

fn show(controls: &Controls, snapshot: Snapshot) {
    deliver(
        controls,
        Update {
            snapshot: Some(snapshot),
            ..Update::default()
        },
    );
}

fn connected(snapshot: Snapshot) -> (Runtime<Client>, Controls) {
    connect_with(snapshot, |app| app)
}

fn connect_with(
    snapshot: Snapshot,
    configure: impl FnOnce(App<Client>) -> App<Client>,
) -> (Runtime<Client>, Controls) {
    let (window, controls) = paused(vec![]);
    let mut rt =
        configure(app(Connection::Starting(window))).headless_runtime(SIZE, Env::new(true, 1.0));
    rt.frame(FRAME);
    controls.waits.recv_timeout(LIMIT).unwrap();
    show(&controls, snapshot);
    rt.frame(FRAME);
    rt.frame(FRAME);
    (rt, controls)
}

fn event(key: Key) -> KeyEvent {
    KeyEvent {
        key,
        mods: rune::Mods::NONE,
    }
}

fn letter(key: &str) -> Key {
    Key::Text(key.into())
}

fn decision(controls: &Controls, expected: &Decision, issued: &Target) {
    let command = controls
        .submitted
        .try_recv()
        .expect("expected one decision");
    let Command::Decide {
        target,
        decision,
        message,
    } = command
    else {
        panic!("unexpected {command:?}")
    };
    assert!(issued.same_issue(&target));
    assert_eq!(&decision, expected);
    assert_eq!(message, None);
    none(controls);
}

fn none(controls: &Controls) {
    assert_eq!(controls.submitted.try_iter().collect::<Vec<_>>(), []);
}

fn refused_key(rt: &mut Runtime<Client>, controls: &Controls, key: Key) {
    let press = event(key);
    rt.key(press.clone());
    rt.frame(FRAME);
    assert!(rt.state.board.gestures.unarmed());
    none(controls);
    rt.key_up(press);
    rt.frame(FRAME);
    none(controls);
}

#[test]
fn should_cancel_a_held_answer_on_paste_outside_an_editor() {
    let (mut rt, controls) = connected(open());
    rt.key(event(letter("a")));
    rt.frame(FRAME);
    assert!(!rt.state.board.gestures.unarmed());
    rt.paste("d");
    rt.frame(FRAME);
    assert!(rt.state.board.gestures.unarmed());
    rt.key_up(event(letter("a")));
    rt.frame(FRAME);
    none(&controls);
    tap(&mut rt, letter("a"));
    let target = &rt.state.board.newest().unwrap().prompt().unwrap().target;
    decision(&controls, &Decision::ApproveOnce, target);
}

#[test]
fn should_restart_quiet_time_on_paste_outside_an_editor() {
    for key in ["s", "S", "u", "q"] {
        let (mut rt, controls) = connected(open());
        rt.frame(1.1);
        rt.paste("q");
        rt.frame(FRAME);
        rt.frame(0.9);
        tap(&mut rt, letter(key));
        none(&controls);
        assert_eq!(rt.take_shell_request(), None);
        assert!(texts(&rt).contains(&"Wait one second without typing".into()));
        rt.frame(1.1);
        tap(&mut rt, letter(key));
        let command = controls.submitted.try_recv().ok();
        match key {
            "s" => assert_eq!(command, Some(Command::Mute(Duration::from_mins(10)))),
            "S" => assert_eq!(command, Some(Command::Mute(Duration::from_hours(1)))),
            "u" => assert_eq!(command, Some(Command::Unmute)),
            _ => {
                assert_eq!(command, None);
                assert_eq!(rt.take_shell_request(), Some(rune::Shell::Quit));
            }
        }
        none(&controls);
    }
}

#[test]
fn should_require_a_draw_after_revealing_a_hidden_replacement() {
    for immediate in [false, true] {
        let initial = open();
        let old = initial.prompts[0].target.clone();
        let (mut rt, controls) = connected(initial);
        rt.set_live_visible(false);
        let replacement = open();
        let target = replacement.prompts[0].target.clone();
        show(&controls, replacement);
        rt.frame(FRAME);
        rt.frame(FRAME);
        let selected = |page: &crate::Page| page.prompt().unwrap().target.clone();
        assert!(selected(rt.state.board.drawn().unwrap()).same_issue(&old));
        assert!(selected(rt.state.board.newest().unwrap()).same_issue(&target));
        rt.set_live_visible(true);
        if immediate {
            rt.key(event(letter("a")));
        }
        rt.frame(FRAME);
        assert!(selected(rt.state.board.drawn().unwrap()).same_issue(&old));
        if immediate {
            assert!(rt.state.board.gestures.unarmed());
            rt.key_up(event(letter("a")));
        }
        rt.frame(FRAME);
        none(&controls);
        assert!(selected(rt.state.board.drawn().unwrap()).same_issue(&target));
        tap(&mut rt, letter("a"));
        decision(&controls, &Decision::ApproveOnce, &target);
    }
}

#[test]
fn should_keep_follow_up_keys_on_the_drawn_issue_across_two_wakes() {
    thread_local! {
        static PRESSES: std::cell::RefCell<Vec<(Key, Target, Target, bool)>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    fn selected(page: Option<&crate::Page>) -> &Target {
        &page.unwrap().prompt().unwrap().target
    }
    fn check(client: &Client, drawn: &Target, newest: &Target) {
        assert!(drawn.same_issue(selected(client.board.drawn())));
        assert!(newest.same_issue(selected(client.board.newest())));
    }
    for wakes in [0, 2] {
        let initial = open();
        let old = initial.prompts[0].target.clone();
        let replacement = open();
        let target = replacement.prompts[0].target.clone();
        let (mut rt, controls) = connect_with(initial, |app| {
            app.on_key_capture(|client, key, tx| {
                let taken = client.key_down(key, tx);
                let board = &client.board;
                PRESSES.with_borrow_mut(|log| {
                    log.push((
                        key.key.clone(),
                        selected(board.drawn()).clone(),
                        selected(board.newest()).clone(),
                        board.gestures.unarmed(),
                    ));
                });
                if key.key == letter("d") {
                    tx.send_key(event(letter("a")));
                }
                taken
            })
        });
        check(&rt.state, &old, &old);
        if wakes == 2 {
            let first = open();
            let middle = first.prompts[0].target.clone();
            show(&controls, first);
            rt.cancel_timer_frame();
            assert_eq!(rt.resting_wake(), Some(true));
            rt.resting_wake_frame(true);
            check(&rt.state, &old, &middle);
            show(&controls, replacement);
            rt.cancel_timer_frame();
            assert_eq!(rt.resting_wake(), None);
            check(&rt.state, &old, &middle);
        } else {
            show(&controls, replacement);
        }
        rt.key(event(letter("d")));
        rt.frame(FRAME);
        let presses = PRESSES.take();
        assert_eq!(presses.len(), 2);
        for ((key, drawn, newest, unarmed), expected) in presses.into_iter().zip(["d", "a"]) {
            assert_eq!(key, letter(expected));
            assert!(unarmed && old.same_issue(&drawn) && target.same_issue(&newest));
        }
        check(&rt.state, &old, &target);
        assert!(rt.state.board.gestures.unarmed());
        none(&controls);
        assert!(texts(&rt).contains(&"Queue changed: press again".into()));
        for key in ["a", "d"] {
            rt.key_up(event(letter(key)));
        }
        rt.frame(FRAME);
        none(&controls);
        check(&rt.state, &target, &target);
        tap(&mut rt, letter("a"));
        decision(&controls, &Decision::ApproveOnce, &target);
        assert_eq!(PRESSES.take().len(), 1);
    }
}

#[test]
fn should_require_a_draw_after_each_local_view_change() {
    for (first, second) in [
        (letter("j"), letter("a")),
        (Key::Right, Key::Enter),
        (letter("1"), Key::Enter),
        (letter("j"), letter("1")),
    ] {
        let mut snapshot = open();
        if second == letter("a") {
            snapshot.prompts.remove(1);
        }
        let index = usize::from(first != Key::Right);
        let target = snapshot.prompts[index].target.clone();
        let expected = if first == Key::Right {
            Decision::Decline
        } else if second == letter("a") {
            Decision::ApproveOnce
        } else {
            Decision::Respond(vec![command_center_api::Selection {
                choices: vec![0],
                typed: None,
            }])
        };
        let (mut rt, controls) = connected(snapshot);
        if first == letter("1") {
            tap(&mut rt, letter("j"));
        }
        rt.key(event(first));
        rt.key(event(second.clone()));
        rt.frame(FRAME);
        assert!(rt.state.board.gestures.unarmed());
        assert!(texts(&rt).contains(&"View changed: press again".into()));
        rt.key_up(event(second.clone()));
        rt.frame(FRAME);
        none(&controls);
        if second == letter("1") {
            assert!(rt.state.board.newest().unwrap().answers().is_none());
            tap(&mut rt, letter("1"));
            tap(&mut rt, Key::Enter);
        } else {
            tap(&mut rt, second);
        }
        decision(&controls, &expected, &target);
    }
}

#[test]
fn should_ignore_modified_answer_keys_and_cancel_a_modified_release() {
    for (key, release) in [
        (letter("a"), letter("a")),
        (letter("a"), Key::Command('a')),
        (letter("a"), Key::Command('A')),
        (letter("d"), Key::Command('D')),
        (letter("d"), letter("D")),
        (letter("d"), letter("d")),
        (Key::Enter, Key::Enter),
    ] {
        let snapshot = open();
        let target = snapshot.prompts[0].target.clone();
        let (mut rt, controls) = connected(snapshot);
        let mut modified = event(key.clone());
        modified.mods.alt = true;
        rt.key(modified.clone());
        rt.frame(FRAME);
        assert!(rt.state.board.gestures.unarmed());
        rt.key_up(modified.clone());
        rt.frame(FRAME);
        none(&controls);
        rt.key(event(key.clone()));
        modified.key = release;
        rt.key_up(modified);
        rt.frame(FRAME);
        assert!(rt.state.board.gestures.unarmed());
        none(&controls);
        tap(&mut rt, key.clone());
        let expected = if key == letter("d") {
            Decision::Decline
        } else {
            Decision::ApproveOnce
        };
        decision(&controls, &expected, &target);
    }
}

#[test]
fn should_submit_only_on_release_and_wait_for_a_result_before_another_answer() {
    let snapshot = open();
    let target = snapshot.prompts[0].target.clone();
    let (mut rt, controls) = connected(snapshot);
    rt.key(event(letter("a")));
    rt.frame(FRAME);
    none(&controls);
    assert!(!texts(&rt).contains(&"Sending...".into()));
    rt.key_up(event(letter("a")));
    rt.frame(FRAME);
    assert!(texts(&rt).contains(&"Sending...".into()));
    decision(&controls, &Decision::ApproveOnce, &target);
    refused_key(&mut rt, &controls, letter("d"));
    assert!(texts(&rt).contains(&"The prompt has its answer".into()));
    deliver(&controls, availability::failure(Outcome::Indeterminate));
    rt.frame(FRAME);
    assert!(texts(&rt).contains(&"Command outcome unknown".into()));
    click(&mut rt, "Decline");
    decision(&controls, &Decision::Decline, &target);
}

#[test]
fn should_require_a_drawn_issue_even_if_the_replacement_looks_identical() {
    for resting in [false, true] {
        let (mut rt, controls) = connected(open());
        let replacement = open();
        let target = replacement.prompts[0].target.clone();
        show(&controls, replacement);
        if resting {
            rt.cancel_timer_frame();
            assert_eq!(rt.resting_wake(), Some(true));
            rt.resting_wake_frame(true);
        }
        refused_key(&mut rt, &controls, letter("a"));
        assert!(texts(&rt).contains(&"Queue changed: press again".into()));
        tap(&mut rt, letter("a"));
        decision(&controls, &Decision::ApproveOnce, &target);
    }
}

#[test]
fn should_reject_a_decision_after_reverting_the_selection_or_focus_in_one_frame() {
    for changes in [[letter("j"), letter("k")], [Key::Right, Key::Left]] {
        let snapshot = open();
        let target = snapshot.prompts[0].target.clone();
        let (mut rt, controls) = connect_with(snapshot, |app| {
            app.on_key_capture(|client, key, tx| {
                let taken = client.key_down(key, tx);
                assert!(client.board.gestures.unarmed());
                taken
            })
        });
        for key in changes {
            rt.key(event(key));
        }
        rt.key(event(letter("a")));
        rt.key_up(event(letter("a")));
        rt.frame(FRAME);
        none(&controls);
        assert!(texts(&rt).contains(&"View changed: press again".into()));
        click(&mut rt, "Approve once");
        decision(&controls, &Decision::ApproveOnce, &target);
    }
}

#[test]
fn should_cancel_a_held_key_in_focus_event_order() {
    for separate in [false, true] {
        let snapshot = open();
        let target = snapshot.prompts[0].target.clone();
        let (mut rt, controls) = connected(snapshot);
        rt.window_focus(true);
        rt.key(event(letter("d")));
        if separate {
            rt.frame(FRAME);
        }
        rt.window_focus(false);
        rt.window_focus(true);
        rt.key_up(event(letter("d")));
        rt.frame(FRAME);
        none(&controls);
        tap(&mut rt, letter("d"));
        decision(&controls, &Decision::Decline, &target);
    }
}
