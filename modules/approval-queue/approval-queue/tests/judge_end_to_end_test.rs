mod end_to_end_setup;

use std::{
    thread,
    time::{Duration, Instant},
};

use approval_queue::queue_folder::QueueFolder;
use end_to_end_setup::{ListInTerminal, ServedHook, permission_request};
use serde_json::{Value, json};
use tempfile::TempDir;

const BURST: usize = 8;
const HOOK_ACCEPT_WAIT: Duration = Duration::from_secs(3);

fn quantile(sorted: &[Duration], part: usize, of: usize) -> Duration {
    sorted[(sorted.len() - 1) * part / of]
}

#[test]
fn should_accept_each_judge_of_a_burst_and_give_go_to_two_service_processes() {
    let runtime_folder = TempDir::new().unwrap();
    let mut hooks: Vec<ServedHook> = thread::scope(|scope| {
        let starts: Vec<_> = (0..BURST)
            .map(|_| {
                scope.spawn(|| {
                    let mut hook = ServedHook::connect(runtime_folder.path());
                    hook.send(&permission_request());
                    hook.send(r#"{"judge":"started"}"#);
                    assert_eq!(hook.line(), r#"{"judge":"accepted"}"#);
                    let accepted_after = hook.connected.elapsed();
                    (hook, accepted_after)
                })
            })
            .collect();
        let mut accepted_after = Vec::new();
        let hooks = starts
            .into_iter()
            .map(|start| {
                let (hook, after) = start.join().unwrap();
                accepted_after.push(after);
                hook
            })
            .collect();
        accepted_after.sort();
        let measured = format!(
            "connect to accepted, {BURST} hooks at once, load {}: min {:?}, median {:?}, max {:?}, all {accepted_after:?}",
            load_average(),
            accepted_after[0],
            quantile(&accepted_after, 1, 2),
            accepted_after[BURST - 1],
        );
        eprintln!("{measured}");
        assert!(
            accepted_after[BURST - 1] < HOOK_ACCEPT_WAIT,
            "{measured}: not within the {HOOK_ACCEPT_WAIT:?} of the hook"
        );
        hooks
    });
    let mut gone = 0;
    let deadline = Instant::now() + Duration::from_secs(5);
    for hook in &mut hooks {
        let left = deadline.saturating_duration_since(Instant::now());
        if let Some(line) = hook.line_within(left.max(Duration::from_millis(100))) {
            assert_eq!(line, r#"{"judge":"go"}"#);
            gone += 1;
        }
    }
    assert_eq!(gone, 2);
    let queue = QueueFolder::in_runtime_folder(runtime_folder.path());
    assert_eq!(queue.waiting().unwrap().len(), BURST);
    for hook in hooks {
        hook.leave();
    }
    assert_eq!(queue.waiting().unwrap().len(), 0);
}

#[test]
fn should_show_the_review_and_the_verdict_in_the_list_and_send_the_decline_of_the_owner() {
    let runtime_folder = TempDir::new().unwrap();
    let queue = QueueFolder::in_runtime_folder(runtime_folder.path());
    queue.create().unwrap();
    let mut list = ListInTerminal::open(runtime_folder.path());
    let opened = Instant::now();
    while !queue.has_open_list().unwrap() {
        assert!(opened.elapsed() < Duration::from_secs(30), "no list opened");
        thread::sleep(Duration::from_millis(20));
    }
    let mut hook = ServedHook::connect(runtime_folder.path());
    hook.send(&permission_request());
    hook.send(r#"{"judge":"started"}"#);
    assert_eq!(hook.line(), r#"{"judge":"accepted"}"#);
    assert_eq!(hook.line(), r#"{"judge":"go"}"#);
    list.wait_for_text("review");
    hook.send(
        r#"{"judge":"verdict","verdict":"dangerous","reason":"Foreign-worktree","summary":"Removes"}"#,
    );
    list.wait_for_text(" dangerous ");
    list.wait_for_text("Foreign-worktree");
    thread::sleep(Duration::from_millis(1500));
    list.press("d");
    assert_eq!(hook.line(), r#"{"behavior":"deny"}"#);
    hook.leave();
    list.close();
}

#[test]
fn should_report_a_one_time_approval_to_two_independent_windows() {
    let runtime = TempDir::new().unwrap();
    let queue = QueueFolder::in_runtime_folder(runtime.path());
    queue.create().unwrap();
    let mut hook = ServedHook::connect(runtime.path());
    hook.send(
        &json!({
            "version":1, "host":"opencode", "user":end_to_end_setup::USER, "session":"s1",
            "folder":"/project", "mode":"safe-once", "tool":"OpenCode: shell (sandbox)",
            "input":{
                "action":"aegis_hook_ask", "resources":["pwd"], "arguments":{"command":"pwd"},
                "execution":{"mode":"sandbox", "cwd":"/project"}
            },
            "reason":"Check-folder", "list_only":false
        })
        .to_string(),
    );
    hook.send(r#"{"judge":"started"}"#);
    assert_eq!(hook.line(), r#"{"judge":"accepted"}"#);
    let go: Value = serde_json::from_str(&hook.line()).unwrap();
    assert_eq!(go["manual_decline"], true);
    let mut first = ListInTerminal::open(runtime.path());
    let mut second = ListInTerminal::open(runtime.path());
    for window in [&mut first, &mut second] {
        window.wait_for_text("Check-folder");
    }
    hook.send(
        &json!({
            "judge":"verdict", "verdict":"safe", "reason":"Read only", "summary":"Print folder",
            "safe_approval":go["safe_approval"].as_str().unwrap()
        })
        .to_string(),
    );
    assert_eq!(hook.line(), r#"{"judge":"approved"}"#);
    hook.leave();
    for window in [&mut first, &mut second] {
        window.wait_for_text("APPROVED");
        window.wait_for_text("waits");
    }
    first.close();
    assert!(queue.has_open_list().unwrap());
    second.press("q");
    second.wait_for_exit();
    assert!(!queue.has_open_list().unwrap());
}

fn load_average() -> String {
    std::fs::read_to_string("/proc/loadavg").map_or(String::new(), |text| {
        text.split_whitespace()
            .take(3)
            .collect::<Vec<_>>()
            .join(" ")
    })
}
