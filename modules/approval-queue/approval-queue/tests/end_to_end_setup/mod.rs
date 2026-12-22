#![allow(
    dead_code,
    reason = "each end-to-end test file uses a part of the helpers"
)]

use std::{
    io::{BufRead, BufReader, Write},
    os::{fd::OwnedFd, unix::net::UnixStream},
    path::Path,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use serde_json::json;

pub const USER: &str = "tester";
pub const LINE_WAIT: Duration = Duration::from_secs(30);

pub struct ServedHook {
    pub client: UnixStream,
    pub reader: BufReader<UnixStream>,
    pub service: Child,
    pub connected: Instant,
}

impl ServedHook {
    pub fn connect(runtime_folder: &Path) -> Self {
        let connected = Instant::now();
        let (client, server) = UnixStream::pair().unwrap();
        let service = Command::new(env!("CARGO_BIN_EXE_approval-queue-serve"))
            .env("XDG_RUNTIME_DIR", runtime_folder)
            .env("USER", USER)
            .stdin(Stdio::from(OwnedFd::from(server)))
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        client.set_read_timeout(Some(LINE_WAIT)).unwrap();
        Self {
            reader: BufReader::new(client.try_clone().unwrap()),
            client,
            service,
            connected,
        }
    }

    pub fn send(&mut self, line: &str) {
        self.client
            .write_all(format!("{line}\n").as_bytes())
            .unwrap();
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
            Ok(count) if count > 0 => Some(line.trim_end().to_owned()),
            _ => None,
        }
    }

    pub fn leave(mut self) {
        let _ = self.client.shutdown(std::net::Shutdown::Both);
        self.service.wait().unwrap();
    }
}

pub fn permission_request() -> String {
    json!({
        "version": 1,
        "host": "claude-code",
        "user": USER,
        "session": "0a1b",
        "folder": "/project/example",
        "mode": "default",
        "tool": "Bash",
        "input": { "command": "git worktree remove /project/worktrees/x" },
        "reason": "Removal of a worktree",
        "list_only": false,
    })
    .to_string()
}
