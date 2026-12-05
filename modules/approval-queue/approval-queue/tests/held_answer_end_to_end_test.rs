mod end_to_end_setup;

use std::{
    path::Path,
    thread,
    time::{Duration, Instant},
};

use approval_queue::queue_folder::QueueFolder;
use end_to_end_setup::{ListInTerminal, ServedHook, permission_request};
use tempfile::TempDir;

const KEY_RELEASE_QUERY: &str = "\x1b[?u";
const TERMINAL_HAS_KEY_FLAGS: &str = "\x1b[?0u\x1b[?62c";
const PUSHED_KEY_RELEASE_FLAGS: &str = "\x1b[>14u";
const ENTER_DOWN: &str = "\x1b[13u";
const ENTER_UP: &str = "\x1b[13;1:3u";
const FOCUS_LOST: &str = "\x1b[O";
const FOCUS_GAINED: &str = "\x1b[I";
const X_TAP: &str = "\x1b[120u\x1b[120;1:3u";
const ALLOWED: &str = r#"{"behavior":"allow"}"#;
const SUNKEN_APPROVE: &str = "\x1b[38;5;0;48;5;10m  ";
const QUEUE_CHANGED: &str = "changed:";
const KEYS_THAT_KEEP_THE_LIST_BUSY_PAST_A_FOLDER_READ: usize = 1_000;
const TWO_WAITING: &str = "2\x1b[2;21Hwaiting";
const ONE_WAITING: &str = "1\x1b[2;21Hwaiting";
const NO_ANSWER_WAIT: Duration = Duration::from_secs(1);
const FOCUS_GAP: Duration = Duration::from_millis(20);
const FOCUS_GAP_LIMIT: Duration = Duration::from_millis(40);
const FOCUS_ATTEMPTS: usize = 5;

fn answer_line_within(hook: &mut ServedHook, wait: Duration) -> Option<String> {
    let end = Instant::now() + wait;
    loop {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return None;
        }
        let line = hook.line_within(left)?;
        if line.starts_with(r#"{"behavior""#) {
            return Some(line);
        }
    }
}

fn answer_line(hook: &mut ServedHook) -> Option<String> {
    answer_line_within(hook, end_to_end_setup::LINE_WAIT)
}

fn not_judged(runtime_folder: &Path, list: &mut ListInTerminal) -> ServedHook {
    let mut hook = ServedHook::connect(runtime_folder);
    hook.send(&permission_request());
    hook.send(r#"{"judge":"started"}"#);
    assert_eq!(hook.line(), r#"{"judge":"accepted"}"#);
    assert_eq!(hook.line(), r#"{"judge":"go"}"#);
    hook.send(r#"{"judge":"failed"}"#);
    list.wait_for_text("judged");
    hook
}

fn list_with_proven_key_releases() -> (TempDir, ListInTerminal) {
    let runtime_folder = TempDir::new().unwrap();
    QueueFolder::in_runtime_folder(runtime_folder.path())
        .create()
        .unwrap();
    let mut list = ListInTerminal::open(runtime_folder.path());
    list.wait_for_output(KEY_RELEASE_QUERY);
    list.press(TERMINAL_HAS_KEY_FLAGS);
    list.wait_for_output(PUSHED_KEY_RELEASE_FLAGS);
    list.press(X_TAP);
    (runtime_folder, list)
}

#[test]
fn should_answer_the_first_prompt_once_after_enter_repeats_as_presses_like_ghostty() {
    let (runtime_folder, mut list) = list_with_proven_key_releases();
    let mut first = not_judged(runtime_folder.path(), &mut list);
    let mut second = not_judged(runtime_folder.path(), &mut list);
    list.wait_for_text(TWO_WAITING);
    list.press(&ENTER_DOWN.repeat(10));
    list.press(ENTER_UP);
    assert_eq!(answer_line(&mut first).as_deref(), Some(ALLOWED));
    first.leave();
    list.wait_for_text(ONE_WAITING);
    assert_eq!(answer_line_within(&mut second, NO_ANSWER_WAIT), None);
    second.leave();
    list.close();
}

#[test]
fn should_answer_nothing_for_the_next_prompt_when_the_prompt_of_a_held_enter_leaves() {
    let (runtime_folder, mut list) = list_with_proven_key_releases();
    let first = not_judged(runtime_folder.path(), &mut list);
    let mut second = not_judged(runtime_folder.path(), &mut list);
    list.wait_for_text(TWO_WAITING);
    list.press(&ENTER_DOWN.repeat(5));
    list.wait_for_output(SUNKEN_APPROVE);
    first.leave();
    list.wait_for_text(ONE_WAITING);
    list.press(&ENTER_DOWN.repeat(5));
    list.press(ENTER_UP);
    assert_eq!(answer_line_within(&mut second, NO_ANSWER_WAIT), None);
    list.press(ENTER_DOWN);
    list.press(ENTER_UP);
    assert_eq!(answer_line(&mut second).as_deref(), Some(ALLOWED));
    second.leave();
    list.close();
}

#[test]
fn should_refuse_an_enter_that_waits_in_the_input_while_its_prompt_leaves() {
    let (runtime_folder, mut list) = list_with_proven_key_releases();
    let first = not_judged(runtime_folder.path(), &mut list);
    let mut second = not_judged(runtime_folder.path(), &mut list);
    list.wait_for_text(TWO_WAITING);
    list.press(&format!(
        "{}{ENTER_DOWN}",
        "x".repeat(KEYS_THAT_KEEP_THE_LIST_BUSY_PAST_A_FOLDER_READ)
    ));
    first.leave();
    list.wait_for_text(QUEUE_CHANGED);
    list.press(ENTER_UP);
    assert_eq!(answer_line_within(&mut second, NO_ANSWER_WAIT), None);
    list.press(ENTER_DOWN);
    list.press(ENTER_UP);
    assert_eq!(answer_line(&mut second).as_deref(), Some(ALLOWED));
    second.leave();
    list.close();
}

#[test]
fn should_answer_nothing_when_the_focus_loss_follows_the_release_of_enter_like_ghostty() {
    for _ in 0..FOCUS_ATTEMPTS {
        let (runtime_folder, mut list) = list_with_proven_key_releases();
        let mut hook = not_judged(runtime_folder.path(), &mut list);
        list.press(ENTER_DOWN);
        list.press(ENTER_UP);
        let released = Instant::now();
        thread::sleep(FOCUS_GAP);
        list.press(FOCUS_LOST);
        if released.elapsed() > FOCUS_GAP_LIMIT {
            hook.leave();
            list.close();
            continue;
        }
        assert_eq!(answer_line_within(&mut hook, NO_ANSWER_WAIT), None);
        list.press(FOCUS_GAINED);
        list.press(ENTER_DOWN);
        list.press(ENTER_UP);
        assert_eq!(answer_line(&mut hook).as_deref(), Some(ALLOWED));
        hook.leave();
        list.close();
        return;
    }
    panic!("the gap before the focus loss exceeded {FOCUS_GAP_LIMIT:?} in each attempt");
}
