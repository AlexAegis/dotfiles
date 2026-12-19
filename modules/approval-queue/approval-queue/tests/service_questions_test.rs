mod end_to_end_setup;
mod key_taps;
mod question_setup;

use std::{fs, os::fd::OwnedFd, thread, time::Duration};

use approval_queue::{
    CommandCenter, action::Action, key::Key, list_state::ListState, listed_entry::ListedEntry,
    queue_folder::QueueFolder,
};
use end_to_end_setup::{LINE_WAIT, ServedHook, USER};
use key_taps::answer_without_release;
use question_setup::{question, type_text};
use rustix::fs::inotify::{self, CreateFlags, WatchFlags};
use rustix::io::{Errno, read};
use serde_json::{Value, json};
use tempfile::TempDir;

fn request() -> Value {
    json!({
        "version":1,"host":"opencode","user":USER,"session":"ses_1",
        "folder":"/project","mode":"default","list_only":false,"reason":null,
        "tool":"AskUserQuestion","answer_format":"arrays",
        "input":{"questions":[
            question("One?", &["a, b"], false),
            question("Several?", &["x, y", "z"], true)
        ]}
    })
}

fn watch_entries(runtime: &TempDir) -> OwnedFd {
    let watch = inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK).unwrap();
    inotify::add_watch(
        &watch,
        runtime.path().join("approval-queue/entries"),
        WatchFlags::CREATE | WatchFlags::MOVED_TO,
    )
    .unwrap();
    watch
}

fn prompt(request: &Value) -> (TempDir, QueueFolder, ServedHook, ListedEntry) {
    let runtime = TempDir::new().unwrap();
    let queue = QueueFolder::in_runtime_folder(runtime.path());
    queue.create().unwrap();
    let watch = watch_entries(&runtime);
    let mut hook = ServedHook::connect(runtime.path());
    hook.send(&request.to_string());
    loop {
        if let Some(entry) = queue.waiting().unwrap().pop() {
            assert!(read(&watch, &mut [0_u8; 512]).unwrap() > 0);
            return (runtime, queue, hook, entry);
        }
        assert!(
            hook.service.try_wait().unwrap().is_none(),
            "{}",
            hook.line()
        );
        assert!(hook.connected.elapsed() < LINE_WAIT);
        thread::yield_now();
    }
}

fn reply(mut hook: ServedHook) -> Value {
    let value = serde_json::from_str(&hook.line()).unwrap();
    hook.leave();
    value
}

fn check_cleanup(runtime: &TempDir) {
    for folder in ["entries", "answers"] {
        let path = runtime.path().join("approval-queue").join(folder);
        assert!(fs::read_dir(path).unwrap().next().is_none());
    }
}

fn publish(runtime: &TempDir, entry: &ListedEntry, answers: &str) {
    let file = runtime
        .path()
        .join(format!("approval-queue/answers/{}.json", entry.id));
    let tmp = file.with_extension("tmp");
    fs::write(
        &tmp,
        format!(r#"{{"behavior":"allow","answers":{answers}}}"#),
    )
    .unwrap();
    fs::rename(tmp, file).unwrap();
}

#[test]
fn should_refuse_two_answers_for_the_same_question() {
    let mut line = request();
    for answers in [
        r#"{"One?":["a"],"One?":["b"],"Several?":["z"]}"#,
        r#"{"One?":"a","One\u003f":"b","Several?":"z"}"#,
    ] {
        let (runtime, _, hook, entry) = prompt(&line);
        publish(&runtime, &entry, answers);
        assert!(reply(hook)["error"].is_string());
        check_cleanup(&runtime);
        line.as_object_mut().unwrap().remove("answer_format");
    }
}

#[test]
fn should_refuse_answer_maps_without_matching_questions() {
    for tool in ["Bash", "AskUserQuestion"] {
        let mut line = request();
        line.as_object_mut().unwrap().remove("answer_format");
        line["tool"] = json!(tool);
        line["input"] = json!({});
        let (runtime, _, hook, entry) = prompt(&line);
        publish(&runtime, &entry, r#"{"One?":"yes"}"#);
        assert!(reply(hook)["error"].is_string());
        check_cleanup(&runtime);
    }
}

#[test]
fn should_preserve_commas_and_option_order_from_list_to_client() {
    let mut line = request();
    for expected in [
        json!({"One?":["a, b"],"Several?":["x, y","z","own, text"]}),
        json!({"One?":"a, b","Several?":"x, y, z, own, text"}),
    ] {
        let (runtime, queue, hook, _) = prompt(&line);
        let window = CommandCenter::new(queue).open_window().unwrap();
        let mut state = ListState::default();
        let mut time = hook.connected;
        state.apply_snapshot(window.receive(LINE_WAIT).unwrap().snapshot.unwrap(), time);
        time += Duration::from_secs(2);
        for key in ['1', '\n', '2', '1', 't'] {
            state.press(
                if key == '\n' {
                    Key::Enter
                } else {
                    Key::Character(key)
                },
                time,
            );
        }
        type_text(&mut state, "own, text", time);
        state.press(Key::Enter, time);
        time += Duration::from_secs(2);
        let Some(Action::Answer { target, answer }) =
            answer_without_release(&mut state, Key::Enter, time)
        else {
            panic!("missing list answer")
        };
        window.submit(answer.command(target)).unwrap();
        assert_eq!(
            window.close(LINE_WAIT)[0].outcome,
            command_center_api::Outcome::Recorded
        );
        assert_eq!(reply(hook), json!({"behavior":"allow","answers":expected}));
        check_cleanup(&runtime);
        line.as_object_mut().unwrap().remove("answer_format");
    }
}

#[test]
fn should_decline_without_answers() {
    let (runtime, queue, hook, _) = prompt(&request());
    let window = CommandCenter::new(queue).open_window().unwrap();
    let mut state = ListState::default();
    state.apply_snapshot(
        window.receive(LINE_WAIT).unwrap().snapshot.unwrap(),
        hook.connected,
    );
    let time = hook.connected + Duration::from_secs(2);
    state.press(Key::Character('m'), time);
    type_text(&mut state, "revise", time);
    state.press(Key::Enter, time);
    let Some(Action::Answer { target, answer }) = answer_without_release(
        &mut state,
        Key::Character('d'),
        time + Duration::from_secs(2),
    ) else {
        panic!("missing decline")
    };
    window.submit(answer.command(target)).unwrap();
    assert_eq!(
        window.close(LINE_WAIT)[0].outcome,
        command_center_api::Outcome::Recorded
    );
    assert_eq!(reply(hook), json!({"behavior":"deny","message":"revise"}));
    check_cleanup(&runtime);
}

#[test]
fn should_refuse_a_malformed_answer_file_or_a_list_of_the_wrong_version() {
    let mut line = request();
    for answers in [
        json!({"One?":"a, b","Several?":"z"}),
        json!({"One?":["a","b"],"Several?":["z"]}),
        json!({"One?":["a"],"Several?":[]}),
        json!({"One?":["a"],"Several?":["own","z"]}),
        json!({"One?":["a"],"Other?":["z"]}),
        json!({"One?":["a"],"Several?":["z","\n"]}),
        json!({"One?":["a"],"Several?":["z","x".repeat(498)]}),
        Value::Null,
        json!({"One?":["a"],"Several?":["z"]}),
    ] {
        let (runtime, _, hook, entry) = prompt(&line);
        publish(&runtime, &entry, &answers.to_string());
        assert!(reply(hook)["error"].is_string());
        check_cleanup(&runtime);
        if answers.is_null() {
            line.as_object_mut().unwrap().remove("answer_format");
        }
    }
}

fn expect_refused(line: &str) {
    let runtime = TempDir::new().unwrap();
    QueueFolder::in_runtime_folder(runtime.path())
        .create()
        .unwrap();
    let watch = watch_entries(&runtime);
    let mut hook = ServedHook::connect(runtime.path());
    hook.send(line);
    let result = hook.line_within(Duration::from_secs(2));
    hook.leave();
    let reply: Value = serde_json::from_str(&result.expect("request was not refused")).unwrap();
    assert!(reply["error"].is_string(), "{line}");
    assert_eq!(
        read(&watch, &mut [0_u8; 512]),
        Err(Errno::WOULDBLOCK),
        "{line}"
    );
    check_cleanup(&runtime);
}

#[test]
fn should_refuse_positional_requests_and_repeated_question_fields() {
    expect_refused(
        r#"[1,"opencode","tester","s","/","default","AskUserQuestion",null,{"questions":[{"question":"Q"}]},"arrays",null,false]"#,
    );
    let mut line = request();
    line["input"] = json!({"questions":[{"question":"Q","options":[{"label":"A"}]}]});
    for (field, earlier) in [
        ("questions", "[]"),
        ("question", r#""First""#),
        ("options", "[]"),
        ("label", r#""B""#),
    ] {
        let key = format!(r#""{field}":"#);
        expect_refused(
            &line
                .to_string()
                .replace(&key, &format!("{key}{earlier},{key}")),
        );
    }
}

#[test]
fn should_refuse_unsupported_requests_before_queuing() {
    for (field, value) in [
        ("answer_format", json!("csv")),
        ("answer_format", json!({"arrays":null})),
        ("answer_format", Value::Null),
        ("tool", json!("Other")),
        ("input", json!({"questions":[]})),
        ("input", json!({"questions":[["Why?", "", [], false]]})),
        (
            "input",
            json!({"questions":[{"question":"Why?", "options":[["a","about a"]]}]}),
        ),
        (
            "input",
            json!({"questions":[question("One?", &["a","a"], true)]}),
        ),
    ] {
        let mut line = request();
        line[field] = value;
        expect_refused(&line.to_string());
    }
}
