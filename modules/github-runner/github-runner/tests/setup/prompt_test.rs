use std::{
    io::{PipeReader, Write, pipe},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::Duration,
};

use github_runner::setup::prompt::{Console, PromptAnswer, TerminalConsole};

fn console_with_input(bytes: &[u8]) -> TerminalConsole<PipeReader> {
    let (reader, mut writer) = pipe().unwrap();
    writer.write_all(bytes).unwrap();
    drop(writer);
    TerminalConsole::with_input(reader, Arc::new(AtomicBool::new(false)))
}

fn line(text: &str) -> PromptAnswer {
    PromptAnswer::Line(text.to_owned())
}

#[test]
fn should_answer_one_prompt_per_line_of_a_pasted_block() {
    let mut console = console_with_input(b"8\r\n/keys/b.pem\n\nlast");
    let answers: Vec<PromptAnswer> = (0..5).map(|_| console.ask("> ")).collect();
    assert_eq!(
        answers,
        [
            line("8"),
            line("/keys/b.pem"),
            line(""),
            line("last"),
            PromptAnswer::Eof
        ]
    );
}

#[test]
fn should_ask_again_after_a_line_longer_than_the_limit() {
    let mut input = vec![b'x'; 5000];
    input.extend_from_slice(b"\nn\n");
    let mut console = console_with_input(&input);
    assert_eq!(console.ask("> "), line("n"));
    assert_eq!(console.ask("> "), PromptAnswer::Eof);
}

#[test]
fn should_accept_4095_bytes_and_drop_4096_bytes() {
    let mut input = vec![b'a'; 4095];
    input.push(b'\n');
    input.extend(vec![b'b'; 4096]);
    input.push(b'\n');
    let mut console = console_with_input(&input);
    assert_eq!(console.ask("> "), line(&"a".repeat(4095)));
    assert_eq!(console.ask("> "), PromptAnswer::Eof);
}

#[test]
fn should_drop_an_overlong_last_line_without_a_newline() {
    let mut console = console_with_input(&[b'y'; 9000]);
    assert_eq!(console.ask("> "), PromptAnswer::Eof);
}

#[test]
fn should_report_an_interrupt_while_waiting_for_input() {
    let (reader, writer) = pipe().unwrap();
    let abort = Arc::new(AtomicBool::new(false));
    let mut console = TerminalConsole::with_input(reader, Arc::clone(&abort));
    abort.store(true, Ordering::Release);
    let (done, finished) = mpsc::channel::<()>();
    let closer = thread::spawn(move || {
        let _ = finished.recv_timeout(Duration::from_secs(2));
        drop(writer);
    });
    let answer = console.ask("> ");
    let _ = done.send(());
    closer.join().unwrap();
    assert_eq!(answer, PromptAnswer::Interrupted);
}

#[test]
fn should_replace_invalid_utf8_in_an_answer() {
    let mut console = console_with_input(b"caf\xe9\n");
    assert_eq!(console.ask("> "), line("caf\u{fffd}"));
}
