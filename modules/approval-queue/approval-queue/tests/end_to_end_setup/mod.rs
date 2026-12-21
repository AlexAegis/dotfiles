#![allow(
    dead_code,
    reason = "each end-to-end test file uses a part of the helpers"
)]

use std::{
    fs::{File, OpenOptions},
    io::{BufRead, BufReader, Read, Write},
    os::{fd::OwnedFd, unix::net::UnixStream},
    path::Path,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use rustix::{
    pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt},
    termios::{Winsize, tcsetwinsize},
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

pub struct ListInTerminal {
    pub list: Child,
    master: File,
    output: Arc<Mutex<Vec<u8>>>,
}

impl ListInTerminal {
    pub fn open(runtime_folder: &Path) -> Self {
        let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
        grantpt(&master).unwrap();
        unlockpt(&master).unwrap();
        let name = ptsname(&master, Vec::new()).unwrap();
        let terminal = OpenOptions::new()
            .read(true)
            .write(true)
            .open(name.to_str().unwrap())
            .unwrap();
        tcsetwinsize(
            &terminal,
            Winsize {
                ws_row: 30,
                ws_col: 110,
                ws_xpixel: 0,
                ws_ypixel: 0,
            },
        )
        .unwrap();
        let list = Command::new("setsid")
            .arg(env!("CARGO_BIN_EXE_aegis_command_center"))
            .env("XDG_RUNTIME_DIR", runtime_folder)
            .env("TERM", "xterm-256color")
            .env_remove("NO_COLOR")
            .stdin(terminal.try_clone().unwrap())
            .stdout(terminal.try_clone().unwrap())
            .stderr(terminal)
            .spawn()
            .unwrap();
        let master = File::from(master);
        let output = Arc::new(Mutex::new(Vec::new()));
        let mut reader = master.try_clone().unwrap();
        let shared = Arc::clone(&output);
        thread::spawn(move || {
            let mut chunk = [0; 4096];
            while let Ok(count) = reader.read(&mut chunk) {
                if count == 0 {
                    break;
                }
                shared.lock().unwrap().extend_from_slice(&chunk[..count]);
            }
        });
        Self {
            list,
            master,
            output,
        }
    }

    pub fn wait_for_text(&mut self, text: &str) {
        let deadline = Instant::now() + LINE_WAIT;
        for columns in [111, 110].into_iter().cycle() {
            let from = self.output.lock().unwrap().len();
            tcsetwinsize(
                &self.master,
                Winsize {
                    ws_row: 30,
                    ws_col: columns,
                    ws_xpixel: 0,
                    ws_ypixel: 0,
                },
            )
            .unwrap();
            thread::sleep(Duration::from_millis(400));
            let output = self.output.lock().unwrap();
            if String::from_utf8_lossy(&output[from..]).contains(text) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "{text:?} not drawn in time; last output: {:?}",
                String::from_utf8_lossy(&output[from..])
            );
        }
    }

    pub fn press(&mut self, keys: &str) {
        self.master.write_all(keys.as_bytes()).unwrap();
    }

    pub fn writer(&self) -> File {
        self.master.try_clone().unwrap()
    }

    pub fn wait_for_output(&self, text: &str) {
        let deadline = Instant::now() + LINE_WAIT;
        while !self.output().contains(text) {
            assert!(Instant::now() < deadline, "{text:?} not written in time");
            thread::sleep(Duration::from_millis(20));
        }
    }

    pub fn output(&self) -> String {
        String::from_utf8_lossy(&self.output.lock().unwrap()).into_owned()
    }

    pub fn wait_for_exit(&mut self) {
        let deadline = Instant::now() + LINE_WAIT;
        while self.list.try_wait().unwrap().is_none() {
            assert!(Instant::now() < deadline, "list did not quit in time");
            thread::sleep(Duration::from_millis(20));
        }
    }

    pub fn close(mut self) {
        let _ = self.list.kill();
        let _ = self.list.wait();
    }
}
