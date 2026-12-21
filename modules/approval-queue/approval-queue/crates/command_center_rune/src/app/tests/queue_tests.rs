use super::*;
use command_center_api::{Target, session::Activity};

fn replace(rt: &mut Runtime<Client>, snapshot: Snapshot) {
    rt.update(|client, _| {
        client.board.poll(
            1.0,
            rune::commit_generation(),
            NOW,
            Some(Update {
                snapshot: Some(snapshot),
                ..Update::default()
            }),
        );
    });
    rt.frame(FRAME);
}

fn settle(rt: &mut Runtime<Client>) {
    for _ in 0..60 {
        if !rt.frame(FRAME) && rt.wake_deadline().is_none() {
            break;
        }
    }
}

fn rect(rt: &Runtime<Client>, key: &str) -> [f32; 4] {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some(key))
        .unwrap()
        .rect
}

#[test]
fn should_reveal_the_next_selection_only_when_the_selected_entry_leaves() {
    for with_notification in [false, true] {
        let mut snapshot = sample();
        let prompt = snapshot.prompts.remove(0);
        snapshot.prompts = (1_u64..=16)
            .map(|id| {
                let mut row = prompt.clone();
                row.target = Target::new(id.to_string(), id.to_le_bytes().to_vec());
                row.details.received_millis += id;
                row
            })
            .collect();
        if !with_notification {
            snapshot.notifications.clear();
        }
        let mut rt = display(snapshot.clone());
        rt.wheel(120.0, 174.0, -3600.0);
        settle(&mut rt);
        let offset = rt.scroll_offset_f64("requests").unwrap().1;
        assert!(offset > 300.0);
        snapshot.prompts[0].details.title = Some("New title".into());
        replace(&mut rt, snapshot.clone());
        settle(&mut rt);
        assert!((rt.scroll_offset_f64("requests").unwrap().1 - offset).abs() < 1.0);
        let last = if with_notification {
            snapshot.notifications.clear();
            "notice/build"
        } else {
            snapshot.prompts.pop();
            "prompt/16"
        };
        click(&mut rt, last);
        assert_eq!(
            rt.state.board.newest().unwrap().selection.as_deref(),
            Some(last)
        );
        replace(&mut rt, snapshot);
        settle(&mut rt);
        assert_eq!(
            rt.state.board.newest().unwrap().selection.as_deref(),
            Some("prompt/1")
        );
        let [_, top, _, height] = rect(&rt, "requests");
        let [_, y, _, h] = rect(&rt, "prompt/1");
        assert!(
            y >= top - 1.0 && y + h <= top + height + 1.0,
            "{y} at {top}"
        );
    }
}

#[test]
fn should_reset_the_detail_scroll_only_for_a_new_incident() {
    let mut snapshot = sample();
    snapshot.prompts.clear();
    snapshot.notifications[0].notification.content.body = Some("Message detail. ".repeat(480));
    let mut rt = display(snapshot.clone());
    let title_y = |rt: &Runtime<Client>| {
        rt.elements()
            .into_iter()
            .find(|e| e.text.as_deref() == Some("Preview ready") && e.rect[0] > 348.0)
            .unwrap()
            .rect[1]
    };
    let original = title_y(&rt);
    rt.wheel(650.0, 300.0, -540.0);
    settle(&mut rt);
    assert!(title_y(&rt) < 0.0);
    snapshot.notifications[0]
        .notification
        .content
        .body
        .as_mut()
        .unwrap()
        .push('!');
    replace(&mut rt, snapshot.clone());
    assert!(title_y(&rt) < 0.0);
    snapshot.notifications[0].notification.incident_sent_at += 1;
    replace(&mut rt, snapshot);
    assert!((title_y(&rt) - original).abs() < 1.0);
}

#[test]
fn should_keep_fallback_titles_short_and_the_full_command_in_its_field() {
    for (title, command) in [
        (None, "echo ok\n".repeat(8192)),
        (Some("Run tests"), "x".repeat(65536)),
        (None, String::new()),
        (None, "echo a\necho b".into()),
    ] {
        let mut snapshot = sample();
        let d = &mut snapshot.prompts[0].details;
        d.tool = "Bash".into();
        d.title = title.map(str::to_owned);
        d.summary.clone_from(&command);
        d.fields[0].name = "command".into();
        d.fields[0].value = FieldValue::Command(command.clone());
        let start = Instant::now();
        let rt = display(snapshot);
        eprintln!(
            "queue frame for {} bytes: {:?}",
            command.len(),
            start.elapsed()
        );
        let tree = rt.accessibility_json();
        let name = control(&tree, "prompt/1").unwrap()["name"]
            .as_str()
            .unwrap();
        let [_, y, _, h] = rect(&rt, "judgment");
        assert!(y > 0.0 && y + h < SIZE.1, "judgment at {y}");
        assert!(name.contains("Bash") && name.chars().count() < 256);
        if title.is_none() {
            let heading = rt
                .elements()
                .into_iter()
                .find(|e| {
                    e.rect[0] > 348.0 && e.text.as_deref().is_some_and(|t| t.starts_with("Bash "))
                })
                .and_then(|e| e.text);
            if command.len() > 144 {
                let heading = heading.unwrap();
                assert_eq!(
                    heading.chars().count(),
                    command_center_api::MAX_TITLE_CHARACTERS
                );
                assert!(heading.ends_with("..."));
            } else if !command.is_empty() {
                assert_eq!(heading.as_deref(), Some("Bash echo a\\necho b"));
            }
        }
        if !command.is_empty() {
            assert!(texts(&rt).contains(&command));
        }
    }
}

#[test]
fn should_show_a_large_edit_after_a_short_title_and_verdict() {
    let mut snapshot = sample();
    let d = &mut snapshot.prompts[0].details;
    let before = "echo ok\n".repeat(8192);
    let after = "x".repeat(65536);
    d.title = None;
    d.tool = "Edit".into();
    d.fields[0].name = "change".into();
    d.summary = format!(
        r#"{{"old_string":"{}","new_string":"{after}"}}"#,
        before.replace('\n', "\\n")
    );
    d.fields[0].value = FieldValue::Edit {
        before,
        after: after.clone(),
    };
    let start = Instant::now();
    let rt = display(snapshot);
    eprintln!("queue frame for 128 KiB edit: {:?}", start.elapsed());
    let [_, y, _, h] = rect(&rt, "judgment");
    assert!(y > 0.0 && y + h < SIZE.1, "judgment at {y}");
    assert!(
        texts(&rt)
            .iter()
            .any(|t| t.starts_with("-echo ok\n") && t.ends_with(&after))
    );
}

#[test]
fn should_show_the_session_and_tool_in_the_visible_queue_row() {
    for width in [320.0, 400.0, SIZE.0] {
        for tool in ["OpenCode: shell (host)", "OpenCode: shell (sandbox)"] {
            let mut snapshot = sample();
            snapshot.prompts[0].details.tool = tool.into();
            let mut other = snapshot.prompts[0].clone();
            other.target = Target::new("other".into(), vec![2]);
            other.details.session = "second-queue".into();
            other.details.received_millis += 1;
            snapshot.prompts[1] = other;
            let mut rt =
                app(Connection::Offline).headless_runtime((width, SIZE.1), Env::new(true, 1.0));
            replace(&mut rt, snapshot);
            for (key, session) in [("prompt/1", "build-do"), ("prompt/other", "second-q")] {
                if key == "prompt/other" {
                    tap(&mut rt, Key::Tab);
                    tap(&mut rt, Key::Tab);
                    settle(&mut rt);
                }
                let [x, y, w, h] = rect(&rt, key);
                for label in [tool, session] {
                    let element = rt
                        .elements()
                        .into_iter()
                        .find(|e| {
                            e.rect[0] >= x
                                && e.rect[0] < x + w
                                && e.rect[1] >= y
                                && e.rect[1] < y + h
                                && e.text.as_deref().is_some_and(|s| s.contains(label))
                        })
                        .unwrap();
                    assert!(
                        !element.text_cut
                            && element.visible[2] >= element.rect[2] - 1.0
                            && element.visible[3] >= element.rect[3] - 1.0,
                        "{key} at {width}: {:?} cut={} {:?} {:?}",
                        element.text,
                        element.text_cut,
                        element.rect,
                        element.visible
                    );
                }
            }
        }
    }
}

#[test]
fn should_keep_escaped_titles_in_the_detail_and_both_queue_labels() {
    let mut snapshot = sample();
    let title = format!("{}\u{200b}", "a".repeat(137));
    snapshot.prompts[0].details.title = Some(title.clone());
    snapshot.notifications[0].notification.content.title = title.clone();
    let rt = display(snapshot);
    let expected = visible_line(&title);
    let tree = rt.accessibility_json();
    for key in ["prompt/1", "notice/build"] {
        assert!(
            control(&tree, key).unwrap()["name"]
                .as_str()
                .unwrap()
                .contains(&expected)
        );
    }
    assert!(
        rt.elements()
            .iter()
            .any(|e| { e.rect[0] > 348.0 && e.text.as_ref() == Some(&expected) && !e.text_cut })
    );
}

#[test]
fn should_keep_partial_escapes_out_of_the_fallback_heading() {
    let mut snapshot = sample();
    let d = &mut snapshot.prompts[0].details;
    d.title = None;
    d.tool = "Bash".into();
    let prefix = "a".repeat(132);
    d.summary = format!("{prefix}\u{200b}");
    let rt = display(snapshot);
    assert_eq!(
        texts(&rt)
            .iter()
            .filter(|t| t.starts_with("Bash aaa"))
            .collect::<Vec<_>>(),
        [&format!("Bash {prefix}..."); 2]
    );
}

#[test]
fn should_distinguish_similarly_titled_requests_without_selecting_them() {
    let mut snapshot = sample();
    let mut prompt = snapshot.prompts[0].clone();
    prompt.target = Target::new("other".into(), vec![2]);
    prompt.details.session = "second-queue".into();
    prompt.details.tool = "Bash".into();
    prompt.details.judge.as_mut().unwrap().state = JudgeState::NotJudged;
    snapshot.prompts.push(prompt);
    let mut notice = snapshot.notifications[0].clone();
    notice.key = "other".into();
    notice.notification.content.host = "laptop".into();
    notice.notification.content.session = Some("remote-build".into());
    snapshot.notifications.push(notice);
    let rt = display(snapshot);
    let tree = rt.accessibility_json();
    let rail = rt
        .elements()
        .into_iter()
        .filter(|e| e.rect[0] < 348.0)
        .filter_map(|e| e.text)
        .collect::<Vec<_>>()
        .join(" ");
    for (key, fields) in [
        ("prompt/1", &["Shell", "build-do", "Review in progress"][..]),
        ("prompt/other", &["Bash", "second-q", "Not reviewed"]),
        ("notice/build", &["workstation", "build-do"]),
        ("notice/other", &["laptop", "remote-b"]),
    ] {
        let name = control(&tree, key).unwrap()["name"].as_str().unwrap();
        for field in fields {
            assert!(
                name.contains(field) && rail.contains(field),
                "{field}: {name} / {rail}"
            );
        }
    }
}

#[test]
fn should_order_sessions_by_activity_then_age_and_show_pending_work() {
    let mut snapshot = sample();
    let sessions = &mut snapshot.sessions;
    sessions[1].state.waits_for = vec!["cargo\ntest".into(), "build".into()];
    let mut older = sessions[2].clone();
    older.session = "first-idle".into();
    older.state.since -= 10;
    sessions.push(older);
    let mut open = sessions[0].clone();
    open.state.activity = Activity::Open;
    open.state.since = NOW / 1000 - 17;
    open.session = "unknown".into();
    sessions.push(open);
    let lines = texts(&display(snapshot));
    let index = |text: &str| lines.iter().position(|t| t == text).unwrap();
    assert!(index("first-idle") < index("export"));
    assert!(index("export") < index("check-links"));
    assert!(index("check-links") < index("build-docs"));
    assert!(index("build-docs") < index("unknown"));
    assert!(!lines.iter().any(|t| t == "17s"));
    assert!(lines.iter().any(|t| t.contains("cargo\\ntest (+1)")));
}

#[test]
fn should_show_groups_and_standalone_sessions_with_the_same_name() {
    let mut snapshot = sample();
    let session = &mut snapshot.sessions[0];
    session.state.host = "opencode".into();
    session.state.activity_id = Some("a".repeat(32));
    let mut unverified = session.clone();
    unverified.state.user_is_verified = false;
    let mut other = session.clone();
    other.state.user = "designer".into();
    let mut standalone = session.clone();
    standalone.state.activity_id = Some("b".repeat(32));
    snapshot.sessions.extend([unverified, other, standalone]);
    let mut rt = display(snapshot.clone());
    assert_eq!(rt.duplicate_keys(), []);
    assert_eq!(texts(&rt).iter().filter(|s| *s == "build-docs").count(), 5);
    snapshot.sessions.remove(0);
    snapshot.sessions.reverse();
    replace(&mut rt, snapshot);
    assert_eq!(rt.duplicate_keys(), []);
}

#[test]
fn should_offer_ordinary_actions_for_a_legacy_request_without_a_form() {
    let mut snapshot = sample();
    snapshot.prompts.remove(0);
    let d = &mut snapshot.prompts[0].details;
    d.questions = None;
    d.tool = "AskUserQuestion".into();
    d.summary = r#"{"questions":[]}"#.into();
    let rt = display(snapshot);
    let tree = rt.accessibility_json();
    assert!(control(&tree, "Approve once").is_some());
    assert!(control(&tree, "Decline").is_some());
    assert!(control(&tree, "Send answers").is_none());
}
