use command_center_api::{
    ReadStatus, Snapshot, Update,
    review::{GivenVerdict, JudgeState, Judgment, Verdict},
};
use command_center_backend::{
    entry::Entry,
    listed_entry::ListedEntry,
    request::{MAX_REQUEST_BYTES, Request},
};
use command_center_rune::{Board, queue};
use rune::{Env, Runtime};
use serde_json::{Value, json};

const NOW: u64 = 1_800_000_000_000;

fn render(tool: &str, input: &Value, title: Option<&str>, width: f32) -> Runtime<Board> {
    let host = if tool.starts_with("OpenCode:") {
        "opencode"
    } else {
        "claude-code"
    };
    let line = json!({
        "version": 1, "host": host, "user": "tester", "session": "demo",
        "folder": "/project", "mode": "default", "tool": tool, "input": input,
        "title": title, "list_only": true, "reason": null,
    })
    .to_string();
    assert!(line.len() < MAX_REQUEST_BYTES);
    let mut entry = Entry::of(Request::parse(&line).unwrap(), NOW / 1000 - 5, true);
    if tool == "Bash" {
        entry.judge = Some(Judgment {
            at: NOW - 2000,
            state: JudgeState::Judged(GivenVerdict {
                verdict: Verdict::Dangerous,
                summary: "Check the command".into(),
                reason: "It can overwrite files.".into(),
            }),
        });
    }
    let prompt = ListedEntry {
        id: "1".into(),
        entry,
    }
    .prompt(ReadStatus::Published)
    .unwrap();
    let mut board = Board::default();
    board.poll(
        0.0,
        0,
        NOW,
        Some(Update {
            snapshot: Some(Snapshot {
                prompts: vec![prompt],
                ..Snapshot::default()
            }),
            ..Update::default()
        }),
    );
    let mut rt = Runtime::new(
        board,
        |board, cx| queue(board, cx.window_size().0, |s| s),
        (width, 800.0),
        Env::new(true, 1.0),
    );
    rt.frame(1.0 / 60.0);
    rt
}

fn count(rt: &Runtime<Board>, value: &str) -> usize {
    rt.elements()
        .iter()
        .filter(|e| e.text.as_deref() == Some(value))
        .count()
}

#[test]
fn should_show_the_verdict_above_the_complete_command() {
    for title in [None, Some("Run the command")] {
        let command = "x".repeat(64_000);
        let rt = render("Bash", &json!({"command": command}), title, 1240.0);
        let elements = rt.elements();
        let verdict = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("judgment"))
            .unwrap();
        assert!(verdict.visible[3] > 0.0 && verdict.visible[3] >= verdict.rect[3] - 1.0);
        assert_eq!(count(&rt, &command), 1);
        assert!(
            elements
                .iter()
                .any(|e| e.text.as_deref() == Some(&command) && e.rect[1] > verdict.rect[1])
        );
    }
    let command = "cargo test";
    let rt = render("Bash", &json!({"command": command}), Some(command), 1240.0);
    assert_eq!(count(&rt, command), 3);
}

#[test]
fn should_show_the_full_tool_even_on_a_narrow_screen() {
    let long = "ExampleTool".repeat(12);
    for (tool, width) in [
        ("OpenCode: shell (host)", 320.0),
        ("OpenCode: shell (sandbox)", 320.0),
        ("OpenCode: shell (host)", 400.0),
        ("OpenCode: shell (sandbox)", 400.0),
        (&long, 1240.0),
    ] {
        let rt = render(
            tool,
            &json!({"arguments": {"command": "cargo test"}}),
            Some("Run tests"),
            width,
        );
        let elements = rt.elements();
        let detail = elements
            .iter()
            .find(|e| e.key.as_deref() == Some("detail"))
            .unwrap();
        assert!(
            elements.iter().any(|e| {
                e.text.as_deref() == Some(tool)
                    && e.rect[0] >= detail.rect[0]
                    && e.rect[1] >= detail.rect[1]
                    && !e.text_cut
                    && e.visible[2] >= e.rect[2] - 1.0
                    && e.visible[3] > 0.0
                    && e.visible[3] >= e.rect[3] - 1.0
            }),
            "{tool} at {width}"
        );
        if tool.starts_with("OpenCode:") {
            assert_eq!(count(&rt, "cargo test"), 1);
        } else {
            assert_eq!(count(&rt, r#"{"command":"cargo test"}"#), 1);
        }
    }
}

#[test]
fn should_present_the_form_once_and_keep_other_fields() {
    let description = "d".repeat(1200);
    let questions = json!([{
        "question": "Which formats?", "header": "Build",
        "options": [{"label": "HTML", "description": description}]
    }]);
    let input = json!({"questions": questions, "project": "User manual"});
    let rt = render("AskUserQuestion", &input, None, 560.0);
    assert!(
        rt.elements()
            .iter()
            .any(|e| e.text.as_deref() == Some("Which formats?") && e.visible[3] > 0.0)
    );
    for text in ["Send answers", "User manual", &description] {
        assert_eq!(count(&rt, text), 1);
    }
    assert_eq!(count(&rt, &questions.to_string()), 0);
    let legacy = render("AskUserQuestion", &json!({"questions": []}), None, 560.0);
    for text in ["Approve once", "Decline", "[]"] {
        assert_eq!(count(&legacy, text), 1);
    }
    assert_eq!(count(&legacy, "Send answers"), 0);
}

#[test]
fn should_show_the_write_path_once_with_its_content() {
    let input = json!({"file_path": "demo.rs", "content": "fn example() {}"});
    let rt = render("Write", &input, Some("Write file"), 1240.0);
    assert_eq!(count(&rt, "demo.rs"), 1);
    assert_eq!(count(&rt, "fn example() {}"), 1);
}
