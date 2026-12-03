mod end_to_end_setup;

use std::{
    path::Path,
    time::{Duration, Instant},
};

use approval_queue::queue_folder::QueueFolder;
use end_to_end_setup::{ListInTerminal, ServedHook, permission_request};
use tempfile::TempDir;

const KEY_RELEASE_QUERY: &str = "\x1b[?u";
const TERMINAL_HAS_KEY_FLAGS: &str = "\x1b[?0u\x1b[?62c";
const PUSHED_KEY_RELEASE_FLAGS: &str = "\x1b[>14u";
const POPPED_KEY_FLAGS: &str = "\x1b[<1u";
const LEFT_ALTERNATE_SCREEN: &str = "\x1b[?1049l";
const SHIFT_DOWN: &str = "\x1b[57441;2u";
const SHIFT_UP: &str = "\x1b[57441;2:3u";

fn tap(code: u32) -> String {
    format!("\x1b[{code}u\x1b[{code};1:3u")
}

fn answer_line(hook: &mut ServedHook) -> String {
    loop {
        let line = hook.line();
        if line.starts_with(r#"{"behavior""#) {
            return line;
        }
    }
}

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

#[test]
fn should_take_shift_letters_as_capitals_and_answer_once_for_each_held_key() {
    let runtime_folder = TempDir::new().unwrap();
    QueueFolder::in_runtime_folder(runtime_folder.path())
        .create()
        .unwrap();
    let mut list = ListInTerminal::open(runtime_folder.path());
    list.wait_for_output(KEY_RELEASE_QUERY);
    list.press(TERMINAL_HAS_KEY_FLAGS);
    list.wait_for_output(PUSHED_KEY_RELEASE_FLAGS);
    let mut first = not_judged(runtime_folder.path(), &mut list);
    list.press(&tap(109));
    list.press(SHIFT_DOWN);
    list.press("\x1b[104:72;2u\x1b[104:72;2:3u");
    list.press(SHIFT_UP);
    list.press(&tap(105));
    list.wait_for_text("Hi_");
    list.press(&tap(13));
    list.press("\x1b[97u");
    assert_eq!(
        answer_line(&mut first),
        r#"{"behavior":"allow","message":"Hi"}"#
    );
    first.leave();
    list.wait_for_text("waits");
    let mut second = not_judged(runtime_folder.path(), &mut list);
    list.press("\x1b[97;1:2u\x1b[97;1:2u\x1b[97;1:2u");
    list.press(&tap(109));
    list.press(&tap(120));
    list.wait_for_text("x_");
    assert_eq!(
        answer_line_within(&mut second, Duration::from_millis(300)),
        None
    );
    list.press(&tap(27));
    list.press("\x1b[97;1:3u");
    list.press("\x1b[97u\x1b[97;1:3u");
    assert_eq!(
        answer_line(&mut second),
        r#"{"behavior":"allow","message":"x"}"#
    );
    second.leave();
    list.press("\x1b[99;5u");
    list.wait_for_exit();
    list.wait_for_output(LEFT_ALTERNATE_SCREEN);
    let output = list.output();
    let popped = output
        .rfind(POPPED_KEY_FLAGS)
        .expect("key flags not popped");
    let left = output.rfind(LEFT_ALTERNATE_SCREEN).unwrap();
    assert!(
        popped < left,
        "the flags of the alternate screen must go before it"
    );
}
