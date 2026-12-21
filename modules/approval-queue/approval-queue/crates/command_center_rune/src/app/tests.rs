use super::scenes::{NOW, SCENES, sample};
use super::*;
use crate::test_window::{LIMIT, paused};
use command_center_api::{
    FieldValue, Snapshot, Update,
    display_text::visible_line,
    review::{GivenVerdict, JudgeState, Judgment, Verdict},
};
use rune::{
    Env, Key, KeyEvent, QuitCleanupStatus, QuitReason, QuitResponse, Runtime, rune_json::Value,
};
use std::time::Instant;

mod prompt_tests;
mod queue_tests;

const FRAME: f64 = 1.0 / 60.0;

fn runtime() -> Runtime<Client> {
    app(Connection::Offline).headless_runtime(SIZE, Env::new(true, 1.0))
}

#[test]
fn should_connect_only_the_first_interactive_window() {
    let never_open = || -> io::Result<Window> { panic!("unexpected subscription") };
    let previews = cfg!(all(feature = "devtools", debug_assertions));
    for (headless, arguments) in [
        (previews, vec!["--snap", "test.png"]),
        (true, vec!["--tree", "test.json"]),
        (false, vec!["--scene", "safe"]),
        (false, vec!["--size", "320x200", "--scene=review"]),
        (false, vec!["--list-scenes"]),
    ] {
        let connection = connect(
            headless,
            arguments.into_iter().map(OsString::from),
            || panic!("unexpected instance check"),
            never_open,
        );
        if previews {
            assert!(matches!(connection, Ok(Some(Connection::Offline))));
        } else {
            assert!(matches!(connection, Err(e) if e.kind() == io::ErrorKind::InvalidInput));
        }
    }
    assert!(matches!(
        connect(false, std::iter::empty(), || false, never_open),
        Ok(None)
    ));
    let (window, _controls) = paused(Vec::new());
    assert!(matches!(
        connect(
            false,
            std::iter::empty(),
            || true,
            || io::Result::Ok(window)
        ),
        Ok(Some(Connection::Starting(_)))
    ));
    assert!(matches!(
        connect(false, std::iter::empty(), || true, || Err(io::Error::other("offline"))),
        Err(e) if e.to_string() == "offline"
    ));
}

#[test]
fn should_wake_when_approval_opens_during_a_decline_countdown() {
    let mut snapshot = sample();
    let actions = &mut snapshot.prompts[0].details.actions;
    actions.approve_from = Some(11_300);
    actions.deadline = Some(command_center_api::review::DeclineDeadline {
        fill_from: 1300,
        at: 13_800,
    });
    let mut board = Board::default();
    board.poll(
        0.0,
        0,
        11_000,
        Some(Update {
            snapshot: Some(snapshot),
            ..Update::default()
        }),
    );
    assert_eq!(board.next_wake(), Some(Duration::from_millis(300)));
    assert!(board.poll(0.3, 1, 11_300, None));
    assert!(board.newest().unwrap().can_approve());
    assert!(!board.drawn().unwrap().can_approve());
    assert_eq!(board.next_wake(), Some(Duration::from_millis(500)));
}

#[test]
fn should_wake_for_the_earliest_mute_countdown_or_age_change() {
    let mut snapshot = sample();
    snapshot.muted_until = Some(std::time::UNIX_EPOCH + Duration::from_millis(NOW + 1500));
    snapshot.prompts[0].details.actions.approve_from = Some(NOW + 2750);
    let mut board = Board::default();
    board.poll(
        0.0,
        0,
        NOW + 1400,
        Some(Update {
            snapshot: Some(snapshot),
            ..Update::default()
        }),
    );
    assert_eq!(board.next_wake(), Some(Duration::from_millis(100)));
    assert!(board.poll(0.1, 1, NOW + 1500, None));
    assert_eq!(board.next_wake(), Some(Duration::from_millis(250)));
    assert!(board.poll(0.35, 2, NOW + 1750, None));
    assert_eq!(board.next_wake(), Some(Duration::from_millis(250)));
}

#[test]
fn should_defer_identical_replacements_and_time_based_approval() {
    let mut board = Board::default();
    let update = || {
        let mut snapshot = sample();
        snapshot.prompts[0].details.actions.approve_from = Some(NOW + 6000);
        Some(Update {
            snapshot: Some(snapshot),
            ..Update::default()
        })
    };
    board.poll(0.0, 0, NOW, update());
    board.poll(1.0, 1, NOW, update());
    let old = &board.drawn().unwrap().snapshot.prompts[0].target;
    let new = &board.newest().unwrap().snapshot.prompts[0].target;
    assert_eq!(old, new);
    assert!(!old.same_issue(new));
    board.poll(2.0, 2, NOW + 6000, None);
    assert!(board.newest().unwrap().can_approve());
    assert!(!board.drawn().unwrap().can_approve());
    board.poll(3.0, 2, NOW + 6000, None);
    assert!(!board.drawn().unwrap().can_approve());
    board.poll(4.0, 3, NOW + 6000, None);
    assert!(board.drawn().unwrap().can_approve());
}

fn display(snapshot: Snapshot) -> Runtime<Client> {
    let mut rt = runtime();
    rt.state.board.poll(
        0.0,
        0,
        NOW,
        Some(Update {
            snapshot: Some(snapshot),
            ..Update::default()
        }),
    );
    rt.frame(FRAME);
    rt
}

fn control<'a>(node: &'a Value, key: &str) -> Option<&'a Value> {
    if node["key"].as_str() == Some(key) {
        return Some(node);
    }
    node["children"]
        .as_array()?
        .iter()
        .find_map(|next| control(next, key))
}

fn tap(rt: &mut Runtime<Client>, key: Key) {
    let event = KeyEvent {
        key,
        mods: rune::Mods::default(),
    };
    rt.key(event.clone());
    rt.frame(FRAME);
    rt.key_up(event);
    rt.frame(FRAME);
}

fn click(rt: &mut Runtime<Client>, key: &str) {
    let (x, y) = rt.find(key).unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    rt.frame(FRAME);
}

fn texts(rt: &Runtime<Client>) -> Vec<String> {
    rt.elements()
        .into_iter()
        .filter_map(|element| element.text)
        .collect()
}

#[test]
fn should_select_by_keyboard_and_pointer_while_decisions_stay_disabled() {
    let mut rt = display(sample());
    tap(&mut rt, Key::Tab);
    tap(&mut rt, Key::Tab);
    let focused = rt.elements().into_iter().find(|element| element.focused);
    assert_eq!(focused.and_then(|e| e.key).as_deref(), Some("prompt/2"));
    tap(&mut rt, Key::Text(" ".into()));
    assert!(
        texts(&rt)
            .iter()
            .any(|text| text == "Which formats should the build produce?")
    );
    for (row, label) in [
        ("prompt/2", "Send answers"),
        ("notice/build", "Dismiss"),
        ("prompt/1", "Approve once"),
        ("prompt/3", "Decline"),
    ] {
        click(&mut rt, row);
        assert_eq!(
            rt.state.board.newest().unwrap().selection.as_deref(),
            Some(row)
        );
        let tree = rt.accessibility_json();
        let selected = control(&tree, row).unwrap();
        assert!(
            selected["states"]
                .as_array()
                .unwrap()
                .iter()
                .any(|state| state.as_str() == Some("selected")),
            "{selected}"
        );
        let action = control(&tree, label).unwrap();
        assert_eq!(action["name"].as_str(), Some(label));
        assert_eq!(action["role"].as_str(), Some("button"));
        assert!(
            action["states"]
                .as_array()
                .unwrap()
                .iter()
                .any(|state| state.as_str() == Some("disabled"))
        );
    }
}

#[test]
fn should_show_the_status_of_each_scene_without_a_subscription() {
    for required in ["approved", "declined", "manual"] {
        assert!(
            SCENES.iter().any(|(name, _)| *name == required),
            "{required}"
        );
    }
    for &(scene, initialize) in SCENES {
        let mut rt = runtime();
        initialize(&mut rt.state);
        rt.frame(FRAME);
        let expected = match scene {
            "stopped" => "Queue stopped:",
            "empty" => "No requests waiting",
            "stale" => "Stale",
            "error" => "Cannot read session reports",
            "safe" => "Safe",
            "approved" => "Approved by judge",
            "declined" => "Declined by judge",
            "manual" => "Approve: in 8 s",
            "capped" => "Safe, needs approval",
            "suspicious" => "Decline: in 3 s",
            "dangerous" => "Decline: in 11 s",
            "question" => "Multiple choices allowed",
            "edit" => "-retries = 1\n+retries = 3",
            "notification" => "The manual is ready for review.",
            "long-title" => "and package managers",
            "review" | "narrow" => "Review in progress",
            _ => panic!("missing check for scene {scene}"),
        };
        assert!(
            texts(&rt).iter().any(|text| text.contains(expected)),
            "{scene}: {expected}"
        );
        assert!(matches!(rt.state.connection, Connection::Offline));
        let page = rt.state.board.newest().unwrap();
        match scene {
            "review" | "approved" | "declined" => {
                assert_eq!(page.countdown(), None);
                assert!(!page.can_approve());
                assert!(!page.snapshot.prompts[0].details.actions.decline);
            }
            "dangerous" | "manual" => assert!(!page.can_approve()),
            "suspicious" | "safe" | "capped" => assert!(page.can_approve()),
            _ => {}
        }
    }
}

#[test]
fn should_escape_api_text_in_every_panel() {
    let fixture = "\u{202e}\u{200b}\x1b\n```\n~~~\n# title\n[link](here)\nmv שלום עולם 12";
    let mut snapshot = sample();
    let d = &mut snapshot.prompts[0].details;
    d.folder = format!("folder:{fixture}");
    d.session = format!("session:{fixture}");
    d.user = format!("user:{fixture}");
    d.user_is_verified = false;
    d.fields[0].value = FieldValue::Command(fixture.into());
    d.judge = Some(Judgment {
        state: JudgeState::Judged(GivenVerdict {
            verdict: Verdict::Dangerous,
            summary: format!("judge:{fixture}"),
            reason: format!("reason:{fixture}"),
        }),
        at: NOW,
    });
    snapshot.sessions[0].session = format!("listed:{fixture}");
    snapshot.errors.push(format!("error:{fixture}"));
    snapshot.notifications[0].notification.content.body = Some(format!("body:{fixture}"));
    snapshot.notifications[0].notification.user_is_verified = false;
    snapshot.prompts[2].details.fields[0].value = FieldValue::Edit {
        before: "old".into(),
        after: fixture.into(),
    };
    let mut rt = display(snapshot);
    let lines = texts(&rt);
    let escaped = visible_line(fixture);
    for name in ["folder", "session", "listed", "judge", "reason", "error"] {
        assert!(
            lines.contains(&format!("{name}:{escaped}")),
            "missing {name}"
        );
    }
    assert!(
        lines
            .iter()
            .any(|text| text.starts_with(&format!("?user:{escaped}")))
    );
    assert!(lines.contains(&escaped.replace("\\n", "\n")));
    click(&mut rt, "notice/build");
    assert!(texts(&rt).contains(&format!("body:{escaped}")));
    assert!(texts(&rt).contains(&"Unverified user".to_owned()));
    click(&mut rt, "prompt/3");
    assert!(texts(&rt).contains(&format!("-old\n+{}", escaped.replace("\\n", "\n+"))));
}

#[test]
fn should_show_the_queue_size_in_a_narrow_window() {
    let mut rt = app(Connection::Offline).headless_runtime((560.0, 740.0), Env::new(true, 1.0));
    rt.frame(FRAME);
    assert!(texts(&rt).contains(&"Connecting to the queue".to_owned()));
    rt.update(|client, _| {
        client.board.poll(
            0.0,
            0,
            NOW,
            Some(Update {
                snapshot: Some(sample()),
                ..Update::default()
            }),
        );
    });
    rt.frame(FRAME);
    assert!(texts(&rt).contains(&"Queue: 4".to_owned()));
}

#[test]
fn should_wait_for_a_visible_frame_after_a_hidden_feed_update() {
    let (window, controls) = paused(Vec::new());
    let mut rt = app(Connection::Starting(window)).headless_runtime(SIZE, Env::new(true, 1.0));
    rt.frame(FRAME);
    controls.waits.recv_timeout(LIMIT).unwrap();
    rt.set_live_visible(false);
    controls
        .release
        .send(Some(Update {
            snapshot: Some(sample()),
            ..Update::default()
        }))
        .unwrap();
    controls.waits.recv_timeout(LIMIT).unwrap();
    rt.frame(FRAME);
    assert!(rt.state.board.newest().is_some());
    rt.frame(FRAME);
    assert!(rt.state.board.drawn().is_none());
    rt.set_live_visible(true);
    rt.frame(FRAME);
    assert!(rt.state.board.drawn().is_none());
    rt.frame(FRAME);
    assert!(rt.state.board.drawn().is_some());
    assert_eq!(rt.request_quit(QuitReason::User), QuitResponse::Quit);
    rt.frame(FRAME);
    controls.release.send(None).unwrap();
    controls.timeouts.recv_timeout(LIMIT).unwrap();
}

#[test]
fn should_display_a_feed_update_and_wait_for_the_window_to_close_on_quit() {
    let (window, controls) = paused(Vec::new());
    let mut rt = app(Connection::Starting(window)).headless_runtime(SIZE, Env::new(true, 1.0));
    rt.frame(FRAME);
    controls.waits.recv_timeout(LIMIT).unwrap();
    controls
        .release
        .send(Some(Update {
            snapshot: Some(sample()),
            ..Update::default()
        }))
        .unwrap();
    controls.waits.recv_timeout(LIMIT).unwrap();
    rt.frame(FRAME);
    assert!(texts(&rt).contains(&"Run the workspace tests".to_owned()));
    click(&mut rt, "notice/build");
    assert!(texts(&rt).contains(&"The manual is ready for review.".to_owned()));
    assert_eq!(rt.request_quit(QuitReason::User), QuitResponse::Quit);
    rt.frame(FRAME);
    assert_eq!(rt.quit_cleanup_status(), QuitCleanupStatus::Waiting);
    assert!(!rt.window_closed());
    controls.release.send(None).unwrap();
    assert_eq!(
        controls.timeouts.recv_timeout(LIMIT).unwrap(),
        Duration::from_secs(2)
    );
    let deadline = Instant::now() + LIMIT;
    while rt.quit_cleanup_status() == QuitCleanupStatus::Waiting {
        assert!(Instant::now() < deadline);
        std::thread::yield_now();
        rt.frame(0.0);
    }
    assert_eq!(rt.quit_cleanup_status(), QuitCleanupStatus::Completed);
    assert!(rt.window_closed());
}
