use super::*;
use command_center_api::ReadStatus;

#[test]
fn should_limit_the_tool_and_host_in_queue_rows_and_accessibility_names() {
    let escape = "\\u{1b}";
    for (length, escapes, tool, host) in [
        (144, 24, "a".repeat(144), escape.repeat(24)),
        (
            145,
            25,
            format!("{}...", "a".repeat(141)),
            format!("{}...", escape.repeat(23)),
        ),
    ] {
        let mut snapshot = sample();
        snapshot.prompts[0].details.tool = "a".repeat(length);
        snapshot.notifications[0].notification.content.host = "\x1b".repeat(escapes);
        let rt = display(snapshot);
        let tree = rt.accessibility_json();
        for (key, preview) in [("prompt/1", tool), ("notice/build", host)] {
            let name = control(&tree, key).unwrap()["name"].as_str().unwrap();
            assert!(name.contains(&format!(", {preview} build-do,")), "{name}");
            assert!(
                rt.elements()
                    .iter()
                    .any(|e| { e.rect[0] < 348.0 && e.text.as_ref() == Some(&preview) }),
                "{preview}"
            );
        }
    }
}

#[test]
fn should_show_pending_titles_list_only_degraded_reads_and_mute_time() {
    for [pending, list_only, degraded, muted] in [
        [false; 4],
        [true, false, false, false],
        [false, true, false, false],
        [false, false, true, false],
        [false, false, false, true],
        [true; 4],
    ] {
        let mut snapshot = sample();
        let details = &mut snapshot.prompts[0].details;
        details.title = None;
        details.title_pending = pending;
        details.list_only = list_only;
        if degraded {
            details.read_status = ReadStatus::Degraded;
        }
        if muted {
            snapshot.muted_until =
                Some(std::time::UNIX_EPOCH + Duration::from_millis(NOW + 61_000));
        }
        let visible = texts(&display(snapshot));
        for (label, expected) in [
            ("Title pending", pending),
            ("List only", list_only),
            ("Cannot read the latest judgment", degraded),
            ("Mute: 2 min", muted),
        ] {
            assert_eq!(
                visible.iter().any(|text| text == label),
                expected,
                "{label}"
            );
        }
    }
}

#[test]
fn should_wrap_long_folder_paths_and_keep_origins_inside_the_lists() {
    for width in [320.0, 560.0, 800.0] {
        let mut snapshot = sample();
        let path = format!("/{}", "x".repeat(500));
        snapshot.prompts[0].details.folder.clone_from(&path);
        snapshot.sessions[2].state.folder.clone_from(&path);
        let mut rt =
            app(Connection::Offline).headless_runtime((width, 1200.0), Env::new(true, 1.0));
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
        let elements = rt.elements();
        let folder = elements
            .iter()
            .find(|e| e.text.as_ref() == Some(&path))
            .unwrap();
        assert!(
            !folder.text_cut
                && folder.visible[2] >= folder.rect[2] - 1.0
                && folder.rect[0] + folder.rect[2] <= width,
            "{width}: {:?} {:?} cut={}",
            folder.rect,
            folder.visible,
            folder.text_cut
        );
        let lists = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("lists"))
            .unwrap()
            .rect;
        let origins = elements.iter().filter(|e| {
            e.text
                .as_deref()
                .is_some_and(|s| s.starts_with("developer / xxxx"))
                && e.rect[1] < lists[1] + lists[3]
                && e.rect[0] < lists[0] + lists[2]
        });
        let mut count = 0;
        for origin in origins {
            assert!(
                origin.rect[2] > 0.0 && origin.rect[0] + origin.rect[2] <= lists[0] + lists[2],
                "{width}: {:?}",
                origin.rect
            );
            count += 1;
        }
        assert_eq!(count, 2, "{width}");
    }
}
