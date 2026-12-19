mod queue_folder_setup;

use std::{
    fs::{self, File},
    path::{Path, PathBuf},
    process,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use approval_queue::{
    alert_settings::{AlertSettings, SettingsFile},
    answer::Answer,
    session_state::SessionReport,
};
use queue_folder_setup::{answers, entry, queue};
use serde_json::json;
use tempfile::TempDir;

const SESSION: &str = "0a1b2c3d-0000-4000-8000-000000000001";
const ENDED_PROCESS_ID: u32 = 4_194_305;
const RUNNING_PROCESS_ID: u32 = 4_194_306;
const LOCKING_PROCESS_ID: u32 = 4_194_307;

fn stale_temporary_of(path: &Path) -> PathBuf {
    let name = path.file_name().unwrap().to_str().unwrap();
    let stale = path.with_file_name(format!(".{name}.{}.tmp", process::id()));
    fs::write(&stale, "stale").unwrap();
    stale
}

struct OtherTemporaries {
    ended: PathBuf,
    kept: Vec<PathBuf>,
    _lock: File,
}

impl OtherTemporaries {
    fn of(path: &Path) -> Self {
        let name = path.file_name().unwrap().to_str().unwrap();
        let file = |other_name: String, is_old: bool| {
            let other = path.with_file_name(other_name);
            fs::write(&other, "left").unwrap();
            if is_old {
                File::options()
                    .write(true)
                    .open(&other)
                    .unwrap()
                    .set_modified(SystemTime::now() - Duration::from_secs(61))
                    .unwrap();
            }
            other
        };
        let locked = file(format!(".{name}.{LOCKING_PROCESS_ID}.tmp"), true);
        let lock = File::open(&locked).unwrap();
        lock.lock().unwrap();
        Self {
            ended: file(format!(".{name}.{ENDED_PROCESS_ID}.tmp"), true),
            kept: vec![
                file(format!(".{name}.{RUNNING_PROCESS_ID}.tmp"), false),
                locked,
                file(format!(".{name}.old.{ENDED_PROCESS_ID}.tmp"), true),
                file(format!(".{name}..tmp"), true),
                file(format!(".other.{ENDED_PROCESS_ID}.tmp"), true),
            ],
            _lock: lock,
        }
    }

    fn assert_only_the_ended_one_is_gone(&self) {
        assert!(!self.ended.exists());
        for kept in &self.kept {
            assert!(kept.exists(), "{}", kept.display());
        }
    }
}

#[test]
fn should_remove_the_old_temporary_settings_file_of_an_ended_process_and_keep_the_others() {
    let folder = TempDir::new().unwrap();
    let path = folder.path().join("settings.json");
    let others = OtherTemporaries::of(&path);
    let settings = AlertSettings {
        high_alert: true,
        ..AlertSettings::default()
    };
    settings.store(&path).unwrap();
    assert_eq!(AlertSettings::load(&path), settings);
    others.assert_only_the_ended_one_is_gone();
}

#[test]
fn should_remove_the_old_temporary_mute_file_of_an_ended_process_and_keep_the_others() {
    let (runtime_folder, queue) = queue();
    let others = OtherTemporaries::of(
        &runtime_folder
            .path()
            .join("approval-queue/pings-muted-until"),
    );
    let until = UNIX_EPOCH + Duration::from_secs(1_795_000_600);
    queue.mute_pings_until(until).unwrap();
    assert_eq!(queue.pings_muted_until(), Some(until));
    others.assert_only_the_ended_one_is_gone();
}

#[test]
fn should_remove_the_old_temporary_answer_file_of_an_ended_process_and_keep_the_others() {
    let (runtime_folder, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    let others =
        OtherTemporaries::of(&answers(&runtime_folder).join(format!("{}.json", waiting.id())));
    queue.answer(waiting.id(), &Answer::ALLOW).unwrap();
    assert_eq!(queue.answer_for(waiting.id()).unwrap(), Some(Answer::ALLOW));
    others.assert_only_the_ended_one_is_gone();
}

#[test]
fn should_mute_the_pings_over_a_stale_temporary_file_of_the_own_process() {
    let (runtime_folder, queue) = queue();
    let mute = runtime_folder
        .path()
        .join("approval-queue/pings-muted-until");
    let stale = stale_temporary_of(&mute);
    let until = UNIX_EPOCH + Duration::from_secs(1_795_000_600);
    queue.mute_pings_until(until).unwrap();
    assert_eq!(queue.pings_muted_until(), Some(until));
    assert!(!stale.exists());
}

#[test]
fn should_store_a_title_over_a_stale_temporary_file_of_the_own_process() {
    let (runtime_folder, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    let titles = runtime_folder.path().join("approval-queue/titles");
    let stale = stale_temporary_of(&titles.join(waiting.id()));
    queue.set_title(waiting.id(), "Push one commit").unwrap();
    let listed = queue.waiting().unwrap();
    assert_eq!(listed[0].entry.title.as_deref(), Some("Push one commit"));
    assert!(!stale.exists());
}

#[test]
fn should_store_an_answer_over_a_stale_temporary_file_of_the_own_process() {
    let (runtime_folder, queue) = queue();
    let waiting = queue.add(&entry("Bash")).unwrap();
    let answer_file = answers(&runtime_folder).join(format!("{}.json", waiting.id()));
    let stale = stale_temporary_of(&answer_file);
    queue.answer(waiting.id(), &Answer::ALLOW).unwrap();
    assert_eq!(queue.answer_for(waiting.id()).unwrap(), Some(Answer::ALLOW));
    assert!(!stale.exists());
}

#[test]
fn should_store_a_session_state_over_a_stale_temporary_file_of_the_own_process() {
    let (runtime_folder, queue) = queue();
    let sessions = runtime_folder.path().join("approval-queue/sessions");
    let stale = stale_temporary_of(&sessions.join(format!("{SESSION}.json")));
    let report = json!({
        "version": 1,
        "kind": "session",
        "host": "claude-code",
        "user": "agent",
        "session": SESSION,
        "folder": "/home/agent/git/pont",
        "pid": process::id(),
        "state": "active",
        "sent_at": 1000,
    });
    let report = SessionReport::parse(&report.to_string()).unwrap();
    assert!(
        queue
            .report_session(&report, 1000, false)
            .unwrap()
            .is_some()
    );
    let listed: Vec<String> = queue
        .sessions()
        .unwrap()
        .into_iter()
        .map(|listed| listed.session)
        .collect();
    assert_eq!(listed, [SESSION]);
    assert!(!stale.exists());
}
