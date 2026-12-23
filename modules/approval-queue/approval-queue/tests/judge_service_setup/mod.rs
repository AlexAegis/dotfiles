#![allow(
    dead_code,
    reason = "each test file of the judge in the service uses a part of the helpers"
)]

use std::{
    io::{BufRead, BufReader, ErrorKind, Write},
    os::unix::net::UnixStream,
    process,
    sync::atomic::{AtomicU64, Ordering},
    thread::{self, Scope, ScopedJoinHandle},
    time::{Duration, Instant},
};

use anyhow::Result;
use approval_queue::{
    clock_reading::ClockReading,
    entry::Entry,
    listed_entry::ListedEntry,
    outcome::Outcome,
    queue_folder::QueueFolder,
    service::{Sender, Served, Service},
};
use serde_json::{Value, json};
use tempfile::TempDir;

pub const START: u64 = 1_795_000_000_000;
pub const LINE_WAIT: Duration = Duration::from_secs(10);

pub const STARTED: &str = r#"{"judge":"started"}"#;
pub const ACCEPTED: &str = r#"{"judge":"accepted"}"#;
pub const GO: &str = r#"{"judge":"go"}"#;
pub const SKIP: &str = r#"{"judge":"skip"}"#;
pub const AUTO_ANSWER: &str = r#"{"judge":"auto_answer"}"#;
pub const TITLE_CALL_WANTED: &str = r#"{"title_call":"wanted"}"#;

pub struct Queue {
    pub runtime_folder: TempDir,
    pub folder: QueueFolder,
    pub clock: AtomicU64,
}

impl Queue {
    pub fn new() -> Self {
        let runtime_folder = TempDir::new().unwrap();
        let queue = QueueFolder::in_runtime_folder(runtime_folder.path());
        queue.create().unwrap();
        Self {
            runtime_folder,
            folder: queue,
            clock: AtomicU64::new(START),
        }
    }

    pub fn advance_to(&self, after_start: u64) {
        self.clock.store(START + after_start, Ordering::SeqCst);
    }

    pub fn waiting(&self) -> Vec<ListedEntry> {
        self.folder.waiting().unwrap()
    }

    pub fn wait_for_entries(&self, count: usize) -> Vec<ListedEntry> {
        let deadline = Instant::now() + LINE_WAIT;
        loop {
            let listed = self.waiting();
            if listed.len() >= count || Instant::now() > deadline {
                return listed;
            }
            thread::sleep(Duration::from_millis(2));
        }
    }

    pub fn wait_until(&self, mut is_true: impl FnMut(&Self) -> bool) {
        let deadline = Instant::now() + LINE_WAIT;
        while !is_true(self) {
            assert!(Instant::now() < deadline, "condition not met in time");
            thread::sleep(Duration::from_millis(2));
        }
    }

    pub fn serve<'scope>(
        &'scope self,
        scope: &'scope Scope<'scope, '_>,
        request: &Value,
        no_list_grace: Duration,
    ) -> Hook<'scope> {
        self.serve_with(scope, request, no_list_grace, |_| {})
    }

    pub fn serve_with<'scope>(
        &'scope self,
        scope: &'scope Scope<'scope, '_>,
        request: &Value,
        no_list_grace: Duration,
        at_clock_read: impl Fn(u64) + Send + 'scope,
    ) -> Hook<'scope> {
        self.serve_with_limits(
            scope,
            request,
            no_list_grace,
            at_clock_read,
            Duration::from_millis(5),
            Duration::from_secs(60),
        )
    }

    pub fn serve_with_limits<'scope>(
        &'scope self,
        scope: &'scope Scope<'scope, '_>,
        request: &Value,
        no_list_grace: Duration,
        at_clock_read: impl Fn(u64) + Send + 'scope,
        poll_interval: Duration,
        longest_wait: Duration,
    ) -> Hook<'scope> {
        let (client, mut server) = UnixStream::pair().unwrap();
        let serving = scope.spawn(move || {
            let service = Service {
                queue: &self.folder,
                own_user: "alex",
                own_uid: 1000,
                poll_interval,
                longest_wait,
                no_list_grace,
            };
            let clock = || {
                let wall_millis = self.clock.load(Ordering::SeqCst);
                at_clock_read(wall_millis);
                ClockReading {
                    wall_millis,
                    steady_millis: wall_millis - START,
                }
            };
            let result = service.serve_at(
                &mut server,
                Sender {
                    uid: 1001,
                    pid: process::id(),
                },
                &clock,
            );
            drop(server);
            result.map(|served| match served {
                Served::Prompt(entry, outcome) => (*entry, outcome),
                Served::Session(..) | Served::Notification(..) => panic!("served a report"),
            })
        });
        client.set_read_timeout(Some(LINE_WAIT)).unwrap();
        let mut hook = Hook {
            reader: BufReader::new(client.try_clone().unwrap()),
            client,
            serving: Some(serving),
        };
        hook.send(&request.to_string());
        hook
    }
}

pub struct Hook<'scope> {
    client: UnixStream,
    reader: BufReader<UnixStream>,
    serving: Option<ScopedJoinHandle<'scope, Result<(Entry, Outcome)>>>,
}

impl Hook<'_> {
    pub fn send(&mut self, line: &str) {
        self.client
            .write_all(format!("{line}\n").as_bytes())
            .unwrap();
    }

    pub fn send_bytes(&mut self, bytes: &[u8]) {
        self.client.write_all(bytes).unwrap();
    }

    pub fn line(&mut self) -> String {
        let mut line = String::new();
        self.reader.read_line(&mut line).unwrap();
        line.trim_end().to_owned()
    }

    pub fn line_within(&mut self, time: Duration) -> Option<String> {
        self.client.set_read_timeout(Some(time)).unwrap();
        let mut line = String::new();
        let read = self.reader.read_line(&mut line);
        self.client.set_read_timeout(Some(LINE_WAIT)).unwrap();
        match read {
            Err(error) if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                None
            }
            Ok(0) => None,
            Ok(_) => Some(line.trim_end().to_owned()),
            other => panic!("no line: {other:?}"),
        }
    }

    pub fn no_line_for(&mut self, time: Duration) {
        if let Some(line) = self.line_within(time) {
            panic!("line {line:?} came");
        }
    }

    pub fn stop_reading(&self) {
        self.client.shutdown(std::net::Shutdown::Read).unwrap();
    }

    pub fn close(&mut self) {
        let _ = self.client.shutdown(std::net::Shutdown::Both);
    }

    pub fn outcome(&mut self) -> Outcome {
        self.served().unwrap().1
    }

    pub fn served(&mut self) -> Result<(Entry, Outcome)> {
        self.serving.take().unwrap().join().unwrap()
    }
}

pub fn request(tool: &str, mode: &str, list_only: bool) -> Value {
    json!({
        "version": 1,
        "host": "claude-code",
        "user": "agent",
        "session": "0a1b",
        "folder": "/home/agent/git/pont",
        "mode": mode,
        "tool": tool,
        "input": { "command": "rm -rf /home/agent/.local/state/worktrees/x" },
        "reason": "Removal outside a free folder",
        "list_only": list_only,
    })
}

pub fn permission() -> Value {
    request("Bash", "default", false)
}

pub fn verdict(verdict: &str) -> String {
    json!({
        "judge": "verdict",
        "verdict": verdict,
        "reason": "Not its worktree",
        "summary": "Removes the worktree of another session",
    })
    .to_string()
}

pub const JUDGE_DECLINE: &str =
    r#"{"behavior":"deny","message":"The judge declined: Not its worktree"}"#;
