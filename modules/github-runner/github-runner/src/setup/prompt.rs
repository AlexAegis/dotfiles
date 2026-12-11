use std::{
    io::{self, Write},
    os::fd::AsFd,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    io::Errno,
};

const MAX_LINE_BYTES: usize = 4096;
const POLL_TICK: Timespec = Timespec {
    tv_sec: 0,
    tv_nsec: 100_000_000,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PromptAnswer {
    Line(String),
    Eof,
    Interrupted,
}

pub trait Console {
    fn say(&mut self, text: &str);
    fn ask(&mut self, prompt: &str) -> PromptAnswer;
}

enum LineRead {
    Line(String),
    TooLong,
    Eof,
    Interrupted,
}

pub struct TerminalConsole<F = io::Stdin> {
    input: F,
    buffer: Vec<u8>,
    eof: bool,
    discarding: bool,
    abort: Arc<AtomicBool>,
}

impl TerminalConsole {
    #[must_use]
    pub fn new(abort: Arc<AtomicBool>) -> Self {
        Self::with_input(io::stdin(), abort)
    }
}

impl<F: AsFd> TerminalConsole<F> {
    #[must_use]
    pub fn with_input(input: F, abort: Arc<AtomicBool>) -> Self {
        Self {
            input,
            buffer: Vec::new(),
            eof: false,
            discarding: false,
            abort,
        }
    }

    fn take_line(&mut self) -> Option<LineRead> {
        let newline = self.buffer.iter().position(|byte| *byte == b'\n')?;
        let line: Vec<u8> = self.buffer.drain(..=newline).collect();
        if std::mem::take(&mut self.discarding) {
            return Some(LineRead::TooLong);
        }
        Some(LineRead::Line(decode_line(&line)))
    }

    fn read_line(&mut self) -> LineRead {
        loop {
            if let Some(read) = self.take_line() {
                return read;
            }
            if self.eof {
                let rest = std::mem::take(&mut self.buffer);
                if std::mem::take(&mut self.discarding) {
                    return LineRead::TooLong;
                }
                if rest.is_empty() {
                    return LineRead::Eof;
                }
                return LineRead::Line(decode_line(&rest));
            }
            if self.buffer.len() >= MAX_LINE_BYTES {
                self.buffer.clear();
                self.discarding = true;
            }
            if self.abort.load(Ordering::Acquire) {
                return LineRead::Interrupted;
            }
            let fd = self.input.as_fd();
            let mut fds = [PollFd::new(&fd, PollFlags::IN)];
            match poll(&mut fds, Some(&POLL_TICK)) {
                Ok(0) | Err(Errno::INTR) => continue,
                Ok(_) => {}
                Err(_) => {
                    self.eof = true;
                    continue;
                }
            }
            let mut chunk = [0u8; 1024];
            let room = MAX_LINE_BYTES - self.buffer.len();
            let limit = room.min(chunk.len());
            match rustix::io::read(fd, &mut chunk[..limit]) {
                Ok(0) => self.eof = true,
                Ok(read) => self.buffer.extend_from_slice(&chunk[..read]),
                Err(Errno::INTR | Errno::AGAIN) => {}
                Err(_) => self.eof = true,
            }
        }
    }
}

fn decode_line(raw: &[u8]) -> String {
    String::from_utf8_lossy(raw)
        .trim_end_matches(['\n', '\r'])
        .to_owned()
}

impl<F: AsFd> Console for TerminalConsole<F> {
    fn say(&mut self, text: &str) {
        println!("{text}");
    }

    fn ask(&mut self, prompt: &str) -> PromptAnswer {
        loop {
            print!("{prompt}");
            let _ = io::stdout().flush();
            let answer = match self.read_line() {
                LineRead::Line(line) => return PromptAnswer::Line(line),
                LineRead::TooLong => {
                    println!("  The answer has {MAX_LINE_BYTES} bytes or more.");
                    continue;
                }
                LineRead::Eof => PromptAnswer::Eof,
                LineRead::Interrupted => PromptAnswer::Interrupted,
            };
            println!();
            return answer;
        }
    }
}
