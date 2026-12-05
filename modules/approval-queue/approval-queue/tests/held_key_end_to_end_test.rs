mod end_to_end_setup;

use std::{
    io::Write,
    path::Path,
    thread,
    time::{Duration, Instant},
};

use approval_queue::queue_folder::QueueFolder;
use end_to_end_setup::{LINE_WAIT, ListInTerminal, ServedHook, permission_request};
use tempfile::TempDir;

const KEY_RELEASE_QUERY: &str = "\x1b[?u";
const TERMINAL_HAS_KEY_FLAGS: &str = "\x1b[?0u\x1b[?62c";
const TERMINAL_WITHOUT_KEY_FLAGS: &str = "\x1b[?62c";
const PUSHED_KEY_RELEASE_FLAGS: &str = "\x1b[>14u";
const POPPED_KEY_FLAGS: &str = "\x1b[<1u";
const GHOSTTY_ALTGR_V: &str = "\x1b[118u\x1b[118;1:3u";
const HOLD_ATTEMPTS: usize = 5;
const WRITER_GAP_LIMIT: Duration = Duration::from_millis(500);
const ANSWER_WAIT: Duration = Duration::from_secs(10);

fn answer_within(hook: &mut ServedHook, wait: Duration) -> Option<String> {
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

fn opened_list(terminal_answer: &str) -> (TempDir, ListInTerminal) {
    let runtime_folder = TempDir::new().unwrap();
    QueueFolder::in_runtime_folder(runtime_folder.path())
        .create()
        .unwrap();
    let mut list = ListInTerminal::open(runtime_folder.path());
    list.wait_for_output(KEY_RELEASE_QUERY);
    list.press(terminal_answer);
    (runtime_folder, list)
}

fn answers_to_a_held_a(terminal_answer: &str) -> Vec<String> {
    for _ in 0..HOLD_ATTEMPTS {
        if let Some(answers) = answers_to_one_hold(terminal_answer) {
            return answers;
        }
    }
    panic!("the writer of the held key stalled in each of {HOLD_ATTEMPTS} attempts");
}

fn answers_to_one_hold(terminal_answer: &str) -> Option<Vec<String>> {
    let (runtime_folder, mut list) = opened_list(terminal_answer);
    let first = not_judged(runtime_folder.path(), &mut list);
    let second = not_judged(runtime_folder.path(), &mut list);
    let mut writer = list.writer();
    let keys = thread::spawn(move || {
        let end = Instant::now() + Duration::from_secs(5);
        let mut longest_gap = Duration::ZERO;
        let mut last_write = Instant::now();
        while Instant::now() < end {
            writer.write_all(b"a").unwrap();
            longest_gap = longest_gap.max(last_write.elapsed());
            last_write = Instant::now();
            thread::sleep(Duration::from_millis(33));
        }
        longest_gap
    });
    let readers: Vec<_> = [first, second]
        .into_iter()
        .map(|mut hook| {
            thread::spawn(move || {
                let answer = answer_within(&mut hook, ANSWER_WAIT);
                hook.leave();
                answer
            })
        })
        .collect();
    let answers = readers
        .into_iter()
        .filter_map(|reader| reader.join().unwrap())
        .collect();
    let longest_gap = keys.join().unwrap();
    list.close();
    (longest_gap < WRITER_GAP_LIMIT).then_some(answers)
}

fn wait_for_count(list: &ListInTerminal, text: &str, count: usize) {
    let deadline = Instant::now() + LINE_WAIT;
    while list.output().matches(text).count() < count {
        assert!(
            Instant::now() < deadline,
            "{text:?} not written {count} times"
        );
        thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn should_answer_once_for_a_held_key_in_a_terminal_that_answers_the_flags_query_but_ignores_the_push()
 {
    let answers = answers_to_a_held_a(TERMINAL_HAS_KEY_FLAGS);
    assert_eq!(answers.len(), 1, "{answers:?}");
}

#[test]
fn should_answer_once_for_a_held_key_in_a_terminal_without_the_keyboard_protocol() {
    let answers = answers_to_a_held_a(TERMINAL_WITHOUT_KEY_FLAGS);
    assert_eq!(answers.len(), 1, "{answers:?}");
}

#[test]
fn should_pop_the_key_flags_while_the_message_is_open_so_altgr_text_arrives_as_text() {
    let (runtime_folder, mut list) = opened_list(TERMINAL_HAS_KEY_FLAGS);
    wait_for_count(&list, PUSHED_KEY_RELEASE_FLAGS, 1);
    let hook = not_judged(runtime_folder.path(), &mut list);
    list.press(GHOSTTY_ALTGR_V);
    list.wait_for_text("function");
    assert_eq!(list.output().matches(POPPED_KEY_FLAGS).count(), 0);
    list.press("\x1b[109u\x1b[109;1:3u");
    wait_for_count(&list, POPPED_KEY_FLAGS, 1);
    list.press("@é");
    list.wait_for_text("@é_");
    list.press("\r");
    wait_for_count(&list, PUSHED_KEY_RELEASE_FLAGS, 2);
    hook.leave();
    list.close();
}
