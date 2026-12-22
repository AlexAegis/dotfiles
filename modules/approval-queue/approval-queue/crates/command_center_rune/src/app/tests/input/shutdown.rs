use super::*;
use rune::Shell;
use std::{cell::RefCell, sync::mpsc, thread};

fn interrupt() -> KeyEvent {
    let mut key = event(Key::Command('c'));
    key.mods.ctrl = true;
    key.mods.cmd = true;
    key
}

fn refusal() -> Update {
    availability::failure(Outcome::Refused("Prompt changed".into()))
}

fn reports(rt: &mut Runtime<Client>) -> mpsc::Receiver<String> {
    let Connection::Connected(feed) = &mut rt.state.connection else {
        panic!()
    };
    let (send, lines) = mpsc::channel();
    feed.set_reporter(Box::new(move |line| send.send(line.into()).unwrap()));
    lines
}

fn start_cleanup(rt: &mut Runtime<Client>) {
    assert_eq!(rt.request_quit(QuitReason::User), QuitResponse::Quit);
    assert!(rt.state.board.gestures.closing());
    assert_eq!(rt.quit_cleanup_status(), QuitCleanupStatus::Waiting);
}

fn complete(rt: &mut Runtime<Client>, controls: &Controls, last: Option<Update>) {
    controls.release.send(last).unwrap();
    assert_eq!(
        controls.timeouts.recv_timeout(LIMIT).unwrap(),
        Duration::from_secs(2)
    );
    let deadline = Instant::now() + LIMIT;
    while rt.quit_cleanup_status() == QuitCleanupStatus::Waiting {
        assert!(Instant::now() < deadline);
        thread::yield_now();
        rt.poll_headless_quit_cleanup();
    }
    assert_eq!(rt.quit_cleanup_status(), QuitCleanupStatus::Completed);
    assert!(rt.window_closed());
}

#[test]
fn should_ignore_ctrl_shift_c_and_quit_on_ctrl_c() {
    for editing in [false, true] {
        let (mut rt, controls) = connected(open());
        if editing {
            tap(&mut rt, letter("m"));
            tap(&mut rt, letter("x"));
        }
        let mut copy = interrupt();
        copy.mods.shift = true;
        rt.key(copy.clone());
        rt.key_up(copy);
        rt.frame(FRAME);
        assert!(!rt.state.board.gestures.closing());
        assert_eq!(rt.take_shell_request(), None);
        if editing {
            assert!(rt.state.editor.focused);
            assert_eq!(rt.state.editor.text, "x");
        }
        rt.key(interrupt());
        rt.frame(FRAME);
        assert!(rt.state.board.gestures.closing());
        assert_eq!(rt.take_shell_request(), Some(Shell::Quit));
        none(&controls);
    }
}

#[test]
fn should_stop_accepting_commands_at_the_quit_key_in_dispatch_order() {
    for submitted in [false, true] {
        let snapshot = open();
        let target = snapshot.prompts[0].target.clone();
        let (mut rt, controls) = connect_with(snapshot, |app| {
            app.on_key_capture(|client, key, tx| {
                let taken = client.key_down(key, tx);
                if key.key == letter("d") {
                    assert!(client.board.gestures.closing());
                    assert!(client.board.gestures.unarmed());
                }
                taken
            })
        });
        let lines = reports(&mut rt);
        if submitted {
            rt.key(event(letter("a")));
            rt.frame(FRAME);
            none(&controls);
            rt.key_up(event(letter("a")));
        }
        rt.key(interrupt());
        rt.key(event(letter("d")));
        rt.key_up(event(letter("d")));
        rt.frame(FRAME);
        assert_eq!(rt.take_shell_request(), Some(Shell::Quit));
        assert!(rt.state.board.gestures.closing());
        assert!(rt.state.board.gestures.unarmed());
        if submitted {
            decision(&controls, &Decision::ApproveOnce, &target);
            assert_eq!(rt.state.board.gestures.pending(), [1]);
        }
        none(&controls);
        start_cleanup(&mut rt);
        complete(&mut rt, &controls, None);
        let expected = if submitted {
            vec!["Command outcome unknown"]
        } else {
            vec![]
        };
        assert_eq!(lines.try_iter().collect::<Vec<_>>(), expected);
    }
}

#[test]
fn should_report_a_pending_refusal_once_and_ignore_input_during_external_quit() {
    let snapshot = open();
    let target = snapshot.prompts[0].target.clone();
    let (mut rt, controls) = connected(snapshot);
    let lines = reports(&mut rt);
    tap(&mut rt, letter("a"));
    decision(&controls, &Decision::ApproveOnce, &target);
    click(&mut rt, "prompt/3");
    rt.frame(FRAME);
    assert!(rt.state.board.drawn().unwrap().can_approve());
    start_cleanup(&mut rt);
    rt.key(event(letter("a")));
    rt.frame(FRAME);
    assert!(rt.state.board.gestures.unarmed());
    rt.key_up(event(letter("a")));
    click(&mut rt, "Approve once");
    click(&mut rt, "Mute 10 min");
    assert_eq!(rt.quit_cleanup_status(), QuitCleanupStatus::Waiting);
    none(&controls);
    complete(&mut rt, &controls, Some(refusal()));
    assert_eq!(lines.try_iter().collect::<Vec<_>>(), ["Prompt changed"]);
}

#[test]
fn should_report_results_delivered_after_the_quit_key_before_cleanup() {
    thread_local! {
        static DURING_KEY: RefCell<Option<Controls>> = const { RefCell::new(None) };
    }
    for during_key in [true, false] {
        let (mut rt, mut controls) = connect_with(open(), |app| {
            app.on_key_capture(|client, key, tx| {
                if key.key == letter("x") {
                    assert!(client.board.gestures.closing());
                    DURING_KEY.with_borrow(|slot| deliver(slot.as_ref().unwrap(), refusal()));
                }
                client.key_down(key, tx)
            })
        });
        let lines = reports(&mut rt);
        tap(&mut rt, letter("a"));
        rt.frame(1.1);
        rt.key(event(letter("q")));
        if during_key {
            DURING_KEY.set(Some(controls));
            rt.key(event(letter("x")));
            rt.frame(FRAME);
            controls = DURING_KEY.take().unwrap();
        } else {
            rt.frame(FRAME);
            deliver(&controls, refusal());
            rt.frame(FRAME);
        }
        assert_eq!(rt.take_shell_request(), Some(Shell::Quit));
        assert_eq!(rt.state.board.gestures.pending(), [1]);
        assert!(!texts(&rt).contains(&"Prompt changed".into()));
        start_cleanup(&mut rt);
        complete(&mut rt, &controls, None);
        assert_eq!(lines.try_iter().collect::<Vec<_>>(), ["Prompt changed"]);
    }
}

#[test]
fn should_exclude_results_taken_before_quit() {
    let (mut rt, controls) = connected(open());
    let lines = reports(&mut rt);
    tap(&mut rt, letter("a"));
    deliver(&controls, refusal());
    rt.frame(FRAME);
    assert!(texts(&rt).contains(&"Prompt changed".into()));
    start_cleanup(&mut rt);
    complete(&mut rt, &controls, None);
    assert_eq!(
        lines.recv_timeout(LIMIT),
        Err(mpsc::RecvTimeoutError::Disconnected)
    );
}

#[test]
fn should_show_each_failure_once_despite_concurrent_input_or_a_form_change() {
    for (editing, separate_frames) in [(false, false), (true, false), (false, true)] {
        let mut snapshot = open();
        let (mut rt, controls) = connected(snapshot.clone());
        let lines = reports(&mut rt);
        tap(&mut rt, letter("d"));
        decision(&controls, &Decision::Decline, &snapshot.prompts[0].target);
        click(&mut rt, "Mute 10 min");
        assert!(matches!(
            controls.submitted.try_recv(),
            Ok(Command::Mute(_))
        ));
        if editing {
            tap(&mut rt, letter("j"));
            tap(&mut rt, letter("t"));
            snapshot.prompts[1].details.questions.as_mut().unwrap()[0]
                .options
                .swap(0, 1);
        } else {
            rt.key(event(letter("j")));
        }
        deliver(&controls, refusal());
        if separate_frames {
            rt.frame(FRAME);
            assert!(texts(&rt).contains(&"Prompt changed".into()));
        }
        deliver(
            &controls,
            Update {
                results: vec![CommandResult {
                    sequence: 2,
                    outcome: Outcome::Indeterminate,
                }],
                ..Update::default()
            },
        );
        show(&controls, snapshot);
        rt.frame(FRAME);
        assert_eq!(rt.state.board.gestures.pending(), Vec::<u64>::new());
        let messages: Vec<_> = texts(&rt)
            .into_iter()
            .filter(|s| matches!(s.as_str(), "Prompt changed" | "Command outcome unknown"))
            .collect();
        assert_eq!(messages, ["Prompt changed", "Command outcome unknown"]);
        if editing {
            assert!(texts(&rt).contains(&"Questions changed: answers cleared".into()));
        }
        tap(&mut rt, Key::Escape);
        assert!(texts(&rt).iter().all(|text| !messages.contains(text)));
        start_cleanup(&mut rt);
        complete(&mut rt, &controls, None);
        assert_eq!(lines.try_iter().count(), 0);
    }
}

#[test]
fn should_stop_waiting_for_a_blocked_reporter_at_the_deadline_or_session_end() {
    for logout in [false, true] {
        let (mut rt, controls) = connected(open());
        let Connection::Connected(feed) = &mut rt.state.connection else {
            panic!()
        };
        let (send, line) = mpsc::channel();
        let (release, resume) = mpsc::channel();
        let (done, finished) = mpsc::channel();
        feed.set_reporter(Box::new(move |message| {
            send.send((message.to_owned(), thread::current().id()))
                .unwrap();
            done.send(resume.recv_timeout(LIMIT)).unwrap();
        }));
        tap(&mut rt, letter("a"));
        let start = rt.clock();
        start_cleanup(&mut rt);
        let end = rt.headless_quit_cleanup_deadline().unwrap();
        assert!((end - start - 2.5).abs() < 1e-6);
        controls.release.send(Some(refusal())).unwrap();
        let (message, reporter) = line.recv_timeout(LIMIT).unwrap();
        assert_eq!(message, "Prompt changed");
        assert_ne!(reporter, thread::current().id());
        rt.frame(2.499);
        assert_eq!(rt.quit_cleanup_status(), QuitCleanupStatus::Waiting);
        if logout {
            assert_eq!(rt.request_quit(QuitReason::SessionEnd), QuitResponse::Quit);
            assert_eq!(rt.quit_cleanup_status(), QuitCleanupStatus::SessionEnd);
        } else {
            rt.frame(0.002);
            assert_eq!(rt.quit_cleanup_status(), QuitCleanupStatus::TimedOut);
        }
        assert!(rt.window_closed());
        release.send(()).unwrap();
        finished.recv_timeout(LIMIT).unwrap().unwrap();
    }
}

#[test]
fn should_block_submissions_but_skip_cleanup_on_session_end() {
    let (mut rt, controls) = connected(open());
    assert_eq!(rt.request_quit(QuitReason::SessionEnd), QuitResponse::Quit);
    assert!(rt.state.board.gestures.closing());
    assert!(rt.state.commands.is_none());
    assert_eq!(rt.quit_cleanup_status(), QuitCleanupStatus::Idle);
    assert!(matches!(rt.state.connection, Connection::Connected(_)));
    assert!(rt.quitted());
    none(&controls);
}
