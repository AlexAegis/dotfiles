mod judge_service_setup;

use std::time::Duration;

use approval_queue::entry::Entry;
use command_center_api::FieldValue;
use command_center_backend::CommandCenter;
use judge_service_setup::Queue;
use serde_json::{Value, json};

const WINDOW_WAIT: Duration = Duration::from_secs(3);

fn project(tool: &str, input: &Value) -> command_center_api::PromptDetails {
    let queue = Queue::new();
    let entry = Entry {
        host: "antigravity".into(),
        user: "agent".into(),
        session: "s1".into(),
        folder: "/project".into(),
        mode: "review".into(),
        tool: tool.into(),
        input: input.as_object().unwrap().clone(),
        ..Entry::default()
    };
    let _guard = queue.folder.add(&entry).unwrap();
    let window = CommandCenter::new(queue.folder.clone())
        .open_window()
        .unwrap();
    let details = window
        .receive(WINDOW_WAIT)
        .unwrap()
        .snapshot
        .unwrap()
        .prompts
        .remove(0)
        .details;
    assert_eq!(window.close(WINDOW_WAIT), []);
    details
}

#[test]
fn should_project_antigravity_command_and_file_fields() {
    for input in [
        json!({"CommandLine": "git push origin feat", "BypassSandbox": true}),
        json!({"CommandLine": "git push origin feat", "BypassSandbox": "true"}),
        json!({
            "CommandLine": "git push origin feat",
            "BypassSandbox": false,
            "execution": {"mode": "host"}
        }),
    ] {
        let host_cmd = project("run_command", &input);
        assert_eq!(
            host_cmd.summary, "Run outside sandbox: git push origin feat",
            "{input}"
        );
        assert_eq!(host_cmd.fields[0].name, "sandbox");
        assert_eq!(
            host_cmd.fields[0].value,
            FieldValue::Text("Run outside sandbox".into())
        );
        assert_eq!(host_cmd.fields[1].name, "CommandLine");
        assert_eq!(
            host_cmd.fields[1].value,
            FieldValue::Command("git push origin feat".into())
        );
    }

    let sandbox_cmd = project(
        "run_command",
        &json!({"CommandLine": "ls", "execution": {"mode": "sandbox"}}),
    );
    assert_eq!(sandbox_cmd.summary, "ls");
    assert!(!sandbox_cmd.fields.iter().any(|f| f.name == "sandbox"));
    assert_eq!(sandbox_cmd.fields[0].name, "CommandLine");

    let write_file = project(
        "write_file",
        &json!({"Path": "/tmp/a.rs", "Content": "fn main() {}"}),
    );
    assert_eq!(write_file.summary, "/tmp/a.rs");
    assert!(write_file.fields.iter().any(|f| {
        f.name == "Content"
            && f.value
                == FieldValue::File {
                    path: "/tmp/a.rs".into(),
                    content: "fn main() {}".into(),
                }
    }));

    let write_to = project(
        "write_to_file",
        &json!({"TargetFile": "/tmp/b.ts", "CodeContent": "const x = 1;"}),
    );
    assert_eq!(write_to.summary, "/tmp/b.ts");
    assert!(write_to.fields.iter().any(|f| {
        f.name == "CodeContent"
            && f.value
                == FieldValue::File {
                    path: "/tmp/b.ts".into(),
                    content: "const x = 1;".into(),
                }
    }));

    assert_eq!(
        project("read_file", &json!({"Path": "/tmp/r.rs"})).summary,
        "/tmp/r.rs"
    );
    assert_eq!(
        project("view_file", &json!({"AbsolutePath": "/tmp/e.rs"})).summary,
        "/tmp/e.rs"
    );
}

#[test]
fn should_project_antigravity_edit_file_and_replace_file_content() {
    let edit_single = project(
        "edit_file",
        &json!({"Path": "/tmp/a.rs", "Target": "old", "Replacement": "new"}),
    );
    assert_eq!(edit_single.summary, "/tmp/a.rs");
    assert!(edit_single.fields.iter().any(|f| {
        f.name == "change"
            && f.value
                == FieldValue::Edit {
                    before: "old".into(),
                    after: "new".into(),
                }
    }));
    assert!(!edit_single.fields.iter().any(|f| f.name == "Replacement"));

    let edit_one_item = project(
        "edit_file",
        &json!({"Path": "/tmp/a.rs", "Edits": [{"Target": "a", "Replacement": "b"}]}),
    );
    assert!(edit_one_item.fields.iter().any(|f| {
        f.name == "change"
            && f.value
                == FieldValue::Edit {
                    before: "a".into(),
                    after: "b".into(),
                }
    }));

    let edit_multi = project(
        "edit_file",
        &json!({
            "Path": "/tmp/a.rs",
            "Edits": [
                {"Target": "a", "Replacement": "b"},
                {"Target": "c", "Replacement": "d"}
            ]
        }),
    );
    assert!(edit_multi.fields.iter().any(|f| f.name == "change 1"));
    assert!(edit_multi.fields.iter().any(|f| f.name == "change 2"));

    let malformed_edits = project(
        "edit_file",
        &json!({
            "Path": "/tmp/a.rs",
            "Edits": [{"Target": "a", "Replacement": "b", "Extra": true}]
        }),
    );
    assert!(malformed_edits.fields.iter().any(|f| {
        f.name == "Edits" && matches!(&f.value, FieldValue::Structured(s) if s.contains("Extra"))
    }));

    let replace_one = project(
        "replace_file_content",
        &json!({
            "TargetFile": "/tmp/c.rs",
            "TargetContent": "before",
            "ReplacementContent": "after"
        }),
    );
    assert_eq!(replace_one.summary, "/tmp/c.rs");
    assert!(replace_one.fields.iter().any(|f| {
        f.name == "change"
            && f.value
                == FieldValue::Edit {
                    before: "before".into(),
                    after: "after".into(),
                }
    }));
}

#[test]
fn should_project_multi_replace_chunks_fallbacks_and_change_collisions() {
    let multi_replace = project(
        "multi_replace_file_content",
        &json!({
            "TargetFile": "/tmp/d.rs",
            "ReplacementChunks": [
                {"TargetContent": "x", "ReplacementContent": "y", "StartLine": 2, "EndLine": 4},
                {"TargetContent": "a", "ReplacementContent": "b", "StartLine": 5},
                {"TargetContent": "p", "ReplacementContent": "q", "EndLine": 10},
                {
                    "TargetContent": "m",
                    "ReplacementContent": "n",
                    "StartLine": 10,
                    "EndLine": 12,
                    "AllowMultiple": true
                }
            ]
        }),
    );
    assert!(multi_replace.fields.iter().any(|f| {
        f.name == "change 1 (L2-L4)"
            && f.value
                == FieldValue::Edit {
                    before: "x".into(),
                    after: "y".into(),
                }
    }));
    assert!(
        multi_replace
            .fields
            .iter()
            .any(|f| f.name == "change 2 (L5..)")
    );
    assert!(
        multi_replace
            .fields
            .iter()
            .any(|f| f.name == "change 3 (..L10)")
    );
    assert!(
        multi_replace
            .fields
            .iter()
            .any(|f| f.name == "change 4 (L10-L12, allow multiple)")
    );

    let single_chunk = project(
        "multi_replace_file_content",
        &json!({
            "TargetFile": "/tmp/d.rs",
            "ReplacementChunks": [{"TargetContent": "x", "ReplacementContent": "y"}]
        }),
    );
    assert!(single_chunk.fields.iter().any(|f| f.name == "change"));

    for bad_chunks in [
        json!([]),
        json!([{"TargetContent": "x", "ReplacementContent": "y", "Unknown": 1}]),
        json!([{"TargetContent": "x", "ReplacementContent": "y", "StartLine": "2"}]),
        json!([{"TargetContent": "x", "ReplacementContent": "y", "AllowMultiple": "yes"}]),
    ] {
        let details = project(
            "multi_replace_file_content",
            &json!({"TargetFile": "/tmp/d.rs", "ReplacementChunks": bad_chunks}),
        );
        assert!(details.fields.iter().any(|f| {
            f.name == "ReplacementChunks" && matches!(f.value, FieldValue::Structured(_))
        }));
    }

    for (tool, input, raw_key) in [
        (
            "edit_file",
            json!({"change": "keep", "Target": "a", "Replacement": "b"}),
            "Target",
        ),
        (
            "replace_file_content",
            json!({"change": "keep", "TargetContent": "a", "ReplacementContent": "b"}),
            "TargetContent",
        ),
        (
            "multi_replace_file_content",
            json!({
                "change": "keep",
                "ReplacementChunks": [{"TargetContent": "a", "ReplacementContent": "b"}]
            }),
            "ReplacementChunks",
        ),
    ] {
        let details = project(tool, &input);
        assert!(
            details
                .fields
                .iter()
                .any(|f| { f.name == "change" && f.value == FieldValue::Text("keep".into()) })
        );
        assert!(details.fields.iter().any(|f| f.name == raw_key));
    }
}
