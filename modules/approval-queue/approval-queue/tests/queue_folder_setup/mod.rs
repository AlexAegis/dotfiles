#![allow(
    dead_code,
    reason = "each test file of the queue folder uses a part of the helpers"
)]

use std::{fs, os::unix::fs::PermissionsExt, path::Path};

use approval_queue::{entry::Entry, queue_folder::QueueFolder};
use serde_json::{Map, json};
use tempfile::TempDir;

pub fn entry(tool: &str) -> Entry {
    let mut input = Map::new();
    input.insert("command".to_owned(), json!("ls"));
    Entry {
        received: 1_795_000_000,
        user: "agent".to_owned(),
        user_is_verified: false,
        host: "claude-code".to_owned(),
        session: "0a1b".to_owned(),
        folder: "/home/agent/git/pont".to_owned(),
        mode: "auto".to_owned(),
        tool: tool.to_owned(),
        title: None,
        title_pending: false,
        answer_format: approval_queue::request::AnswerFormat::Joined,
        input,
        reason: None,
        list_only: false,
        judge: None,
    }
}

pub fn queue() -> (TempDir, QueueFolder) {
    let runtime_folder = TempDir::new().unwrap();
    let queue = QueueFolder::in_runtime_folder(runtime_folder.path());
    queue.create().unwrap();
    (runtime_folder, queue)
}

pub fn entries(runtime_folder: &TempDir) -> std::path::PathBuf {
    runtime_folder.path().join("approval-queue/entries")
}

pub fn answers(runtime_folder: &TempDir) -> std::path::PathBuf {
    runtime_folder.path().join("approval-queue/answers")
}

pub fn lists(runtime_folder: &TempDir) -> std::path::PathBuf {
    runtime_folder.path().join("approval-queue/lists")
}

pub fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

pub fn names(folder: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(folder)
        .unwrap()
        .map(|item| item.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}
