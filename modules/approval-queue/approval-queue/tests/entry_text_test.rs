mod list_screen;

use list_screen::{
    assert_shows, color_at, drawn_at_size, drawn_at_width, listed, push, screen, state_with,
};
use ratatui::style::Color;
use serde_json::json;

#[test]
fn should_show_the_title_of_the_request_and_name_a_question() {
    let mut question = listed(
        "1-1",
        "agent",
        "AskUserQuestion",
        &json!({ "questions": [] }),
        None,
    );
    question.entry.title = Some("Which library\u{1b} formats dates?".to_owned());
    let (state, _) = state_with(vec![question]);
    let lines = screen(&state, 5);
    assert_shows(&lines, "│QUESTION ");
    assert_shows(&lines, "│Which library\\u{1b} formats dates? ");
    assert_shows(&lines, " QUESTION: AskUserQuestion ");
    assert!(!lines.iter().any(|line| line.contains("PERMISSION")));
}

#[test]
fn should_cut_the_title_of_a_request_without_one_to_one_line_of_144_characters() {
    let long = listed(
        "1-1",
        "agent",
        "Bash",
        &json!({ "command": format!("echo  a\n{}", "b".repeat(300)) }),
        None,
    );
    let (state, _) = state_with(vec![long]);
    let lines = drawn_at_width(&state, 5, 400).0;
    assert_shows(&lines, &format!("││Bash echo a {}... ", "b".repeat(129)));
}

#[test]
fn should_show_the_command_also_when_the_title_equals_it() {
    let mut prompt = listed(
        "1-1",
        "agent",
        "Bash",
        &json!({ "command": "echo hi\nrm -r x", "description": "other" }),
        None,
    );
    prompt.entry.title = Some("echo hi\\nrm -r x".to_owned());
    let (state, _) = state_with(vec![prompt]);
    let lines = drawn_at_width(&state, 5, 80).0;
    assert_shows(&lines, "│command:");
    assert_shows(&lines, "│  rm -r x");
    assert_shows(&lines, "│description: other");
}

#[test]
fn should_cut_a_title_of_characters_of_many_bytes_by_characters() {
    let long = listed(
        "1-1",
        "agent",
        "Bash",
        &json!({ "command": "é".repeat(300) }),
        None,
    );
    let (state, _) = state_with(vec![long]);
    let lines = drawn_at_width(&state, 5, 400).0;
    assert_shows(&lines, &format!("││Bash {}... ", "é".repeat(136)));
}

#[test]
fn should_show_the_control_and_direction_characters_of_each_field_as_escapes() {
    let evil = "x\u{1b}[2J\u{202e}\u{9b}y";
    let mut prompt = listed(
        "1-1",
        evil,
        evil,
        &json!({ evil: evil, "list": [evil], "object": { evil: evil }, "command": evil }),
        Some(evil),
    );
    prompt.entry.host = evil.to_owned();
    prompt.entry.session = evil.to_owned();
    prompt.entry.folder = format!("/home/{evil}");
    prompt.entry.mode = evil.to_owned();
    let shown = "x\\u{1b}[2J\\u{202e}\\u{9b}y";
    let lines = drawn_at_width(&state_with(vec![prompt.clone()]).0, 5, 400).0;
    for part in [
        format!("│{shown}  {shown}  {shown}  x\\u{{1b}}[ "),
        format!(" PERMISSION: {shown} "),
        format!("││user {shown}   host {shown}   mode {shown} "),
        format!("││session {shown} "),
        format!("││folder /home/{shown} "),
        format!("││reason: {shown} "),
        format!("││command: {shown} "),
        format!("││{shown}: {shown} "),
    ] {
        assert_shows(&lines, &part);
    }
    for title in [None, Some(evil.to_owned())] {
        prompt.entry.title = title;
        let (state, _) = state_with(vec![prompt.clone()]);
        for width in [60, 110, 400] {
            let lines = drawn_at_width(&state, 5, width).0;
            assert!(lines.iter().all(|line| {
                !line
                    .chars()
                    .any(|character| character.is_control() || character == '\u{202e}')
            }));
        }
    }
}

#[test]
fn should_not_repeat_the_input_text_that_is_the_title() {
    let mut prompt = listed(
        "1-1",
        "agent",
        "Bash",
        &json!({ "command": "ls", "description": "List the files" }),
        None,
    );
    prompt.entry.title = Some("List the files".to_owned());
    let (state, _) = state_with(vec![prompt]);
    let lines = screen(&state, 5);
    assert_shows(&lines, "││List the files ");
    assert_shows(&lines, "command: ls");
    assert!(!lines.iter().any(|line| line.contains("description")));
}

#[test]
fn should_not_repeat_antigravity_tool_summary_that_is_the_title() {
    let mut prompt = listed(
        "1-1",
        "agent",
        "run_command",
        &json!({ "CommandLine": "ls", "toolSummary": "List files" }),
        None,
    );
    prompt.entry.host = "antigravity".to_owned();
    prompt.entry.title = Some("List files".to_owned());
    let (state, _) = state_with(vec![prompt]);
    let lines = screen(&state, 5);
    assert_shows(&lines, "││List files ");
    assert_shows(&lines, "CommandLine: ls");
    assert!(!lines.iter().any(|line| line.contains("toolSummary")));
}

#[test]
fn should_show_a_command_of_many_lines_line_by_line() {
    let script = listed(
        "1-1",
        "agent",
        "Bash",
        &json!({ "command": "echo a\necho b" }),
        None,
    );
    let (state, _) = state_with(vec![script]);
    let lines = drawn_at_width(&state, 5, 80).0;
    assert_shows(&lines, "│Bash echo a echo b ");
    let command = lines
        .iter()
        .position(|line| line.contains("│command:"))
        .unwrap();
    assert_eq!(lines[command].trim_end_matches('│').trim_end(), "│command:");
    assert_shows(&lines[command + 1..=command + 1], "│  echo a");
    assert_shows(&lines[command + 2..=command + 2], "│  echo b");
}

#[test]
fn should_show_control_characters_of_a_request_as_escapes() {
    let clear = listed(
        "1-1",
        "agent\u{1b}[31m",
        "Bash",
        &json!({ "command": "printf '\u{1b}[2J'", "\u{202e}key": "\u{7}" }),
        Some("because\u{1b}[0m"),
    );
    let (state, _) = state_with(vec![clear]);
    let lines = screen(&state, 5);
    for part in [
        "user agent\\u{1b}[31m",
        "command: printf '\\u{1b}[2J'",
        "\\u{202e}key: \\u{7}",
        "reason: because\\u{1b}[0m",
    ] {
        assert_shows(&lines, part);
    }
    assert!(lines.iter().all(|line| {
        !line
            .chars()
            .any(|character| character.is_control() || character == '\u{202e}')
    }));
}

#[test]
fn should_show_an_input_without_a_command_or_a_file_as_json() {
    let search = listed(
        "1-1",
        "agent",
        "WebSearch",
        &json!({ "query": "pont" }),
        None,
    );
    let (state, _) = state_with(vec![search]);
    assert_shows(&screen(&state, 5), "{\"query\":\"pont\"}");
}

#[test]
fn should_mark_a_prompt_that_the_terminal_has_not_shown_yet() {
    let mut prompt = push();
    let line = "The terminal waits for the queue before showing this prompt.";
    assert!(
        !drawn_at_width(&state_with(vec![prompt.clone()]).0, 5, 80)
            .0
            .iter()
            .any(|shown| shown.contains(line))
    );
    prompt.entry.list_only = true;
    assert_shows(&drawn_at_width(&state_with(vec![prompt]).0, 5, 80).0, line);
}

#[test]
fn should_color_the_command_of_a_bash_call_as_a_shell_script() {
    let one_line = listed(
        "1-2",
        "agent",
        "Bash",
        &json!({ "command": "echo 'a'" }),
        None,
    );
    let (state, _) = state_with(vec![one_line]);
    assert_shows(&drawn_at_width(&state, 5, 80).0, "│command: echo 'a'");
    assert_eq!(color_at(&state, "'a'"), Color::Green);
    let script = listed(
        "1-1",
        "agent",
        "Bash",
        &json!({ "command": "if true; then\n  echo 'yes' # note\nfi", "note": "if true" }),
        None,
    );
    let (state, _) = state_with(vec![script]);
    assert_eq!(color_at(&state, "if true; then"), Color::Blue);
    assert_eq!(color_at(&state, "yes"), Color::Green);
    assert_eq!(color_at(&state, "note: if true"), Color::Reset);
}

#[test]
fn should_color_the_content_of_a_write_call_by_the_language_of_its_file() {
    let input = |path: &str| json!({ "file_path": path, "content": "fn main() {}\n// done" });
    let rust = listed("1-1", "agent", "Write", &input("/a/main.rs"), None);
    let (state, _) = state_with(vec![rust]);
    assert_shows(&drawn_at_width(&state, 5, 80).0, "│content:");
    assert_eq!(color_at(&state, "fn main"), Color::Blue);
    let text = listed("1-2", "agent", "Write", &input("/a/main"), None);
    let (state, _) = state_with(vec![text]);
    assert_eq!(color_at(&state, "fn main"), Color::Reset);
    let command = listed(
        "1-3",
        "agent",
        "Write",
        &json!({ "file_path": "/a/b.rs", "command": "fn main() {}" }),
        None,
    );
    let (state, _) = state_with(vec![command]);
    assert_eq!(color_at(&state, "fn main"), Color::Reset);
}

#[test]
fn should_show_both_texts_of_an_edit_call_as_one_diff() {
    let edit = listed(
        "1-1",
        "agent",
        "Edit",
        &json!({
            "file_path": "/a/main.rs",
            "old_string": "one\ntwo",
            "new_string": "one\n2",
            "replace_all": false,
        }),
        None,
    );
    let (state, _) = state_with(vec![edit]);
    let lines = drawn_at_size(&state, 80, 30);
    for part in [
        "│file_path: /a/main.rs",
        "│change:",
        "│   one",
        "│  -two",
        "│  +2",
        "│replace_all: false",
    ] {
        assert_shows(&lines, part);
    }
    assert!(!lines.iter().any(|line| line.contains("_string")));
    assert_eq!(color_at(&state, "-two"), Color::Red);
    assert_eq!(color_at(&state, "+2"), Color::Green);
}

#[test]
fn should_show_an_edit_call_with_one_text_as_it_is() {
    let edit = listed(
        "1-1",
        "agent",
        "Edit",
        &json!({ "file_path": "/a/main.rs", "new_string": "one", "old_string": 7 }),
        None,
    );
    let (state, _) = state_with(vec![edit]);
    let lines = drawn_at_width(&state, 5, 80).0;
    assert_shows(&lines, "│new_string: one");
    assert_shows(&lines, "│old_string: 7");
    assert!(!lines.iter().any(|line| line.contains("change:")));
}

#[test]
fn should_show_both_texts_of_an_edit_call_as_they_are_when_the_input_names_a_change() {
    let edit = listed(
        "1-1",
        "agent",
        "Edit",
        &json!({ "change": "-a\n+b", "old_string": "x", "new_string": "y" }),
        None,
    );
    let (state, _) = state_with(vec![edit]);
    let lines = drawn_at_size(&state, 80, 30);
    for part in [
        "│change:",
        "│  -a",
        "│  +b",
        "│old_string: x",
        "│new_string: y",
    ] {
        assert_shows(&lines, part);
    }
    assert_eq!(color_at(&state, "-a"), Color::Reset);
}
