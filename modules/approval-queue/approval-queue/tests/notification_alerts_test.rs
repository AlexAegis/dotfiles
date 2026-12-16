use std::{
    fs, process,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use approval_queue::{
    alerts::Alerts, entry::Entry, notification::NotificationReport, queue_folder::QueueFolder,
};
use serde_json::{Map, json};
use tempfile::TempDir;

const NO_PROCESS: u32 = u32::MAX;

struct Fixture {
    folder: TempDir,
    queue: QueueFolder,
    alerts: Alerts,
    start: Instant,
    clock: SystemTime,
}

impl Fixture {
    fn with_settings(settings: &str) -> Self {
        let folder = TempDir::new().unwrap();
        let queue = QueueFolder::in_runtime_folder(folder.path());
        queue.create().unwrap();
        fs::write(folder.path().join("settings.json"), settings).unwrap();
        let alerts = Alerts::new(
            QueueFolder::in_runtime_folder(folder.path()),
            folder.path().join("settings.json"),
        );
        Self {
            folder,
            queue,
            alerts,
            start: Instant::now(),
            clock: UNIX_EPOCH + Duration::from_secs(1_795_000_000),
        }
    }

    fn epoch_ms(&self, offset_secs: u64) -> u64 {
        (self.clock + Duration::from_secs(offset_secs))
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs()
            * 1000
    }
}

fn entry() -> Entry {
    Entry {
        received: 1_795_000_000,
        user: "agent".to_owned(),
        user_is_verified: false,
        host: "claude-code".to_owned(),
        session: "0a1b".to_owned(),
        folder: "/home/agent/git/pont".to_owned(),
        mode: "auto".to_owned(),
        tool: "Bash".to_owned(),
        title: None,
        title_pending: false,
        answer_format: approval_queue::request::AnswerFormat::Joined,
        input: Map::new(),
        reason: None,
        list_only: false,
        judge: None,
    }
}

fn active(
    id: &str,
    pid: Option<u32>,
    ttl_secs: Option<u64>,
    sent_at: u64,
    title: &str,
) -> NotificationReport {
    let mut line = json!({
        "version": 1,
        "kind": "notification",
        "state": "active",
        "id": id,
        "host": "antigravity",
        "user": "alex",
        "sent_at": sent_at,
        "title": title,
    });
    if let Some(pid) = pid {
        line["pid"] = json!(pid);
    }
    if let Some(ttl) = ttl_secs {
        line["ttl_secs"] = json!(ttl);
    }
    NotificationReport::parse(&line.to_string()).unwrap()
}

fn dismissed(id: &str, sent_at: u64) -> NotificationReport {
    NotificationReport::parse(
        &json!({
            "version": 1,
            "kind": "notification",
            "state": "dismissed",
            "id": id,
            "user": "alex",
            "sent_at": sent_at,
        })
        .to_string(),
    )
    .unwrap()
}

#[test]
fn should_ping_on_arrival_skip_in_place_update_and_reping_on_new_incident() {
    let mut fixture = Fixture::with_settings("{}");
    let pid = Some(process::id());
    let t0 = fixture.epoch_ms(0);
    fixture
        .queue
        .report_notification(&active("n1", pid, None, t0, "First"), t0, true)
        .unwrap();

    let first = fixture
        .alerts
        .refresh(fixture.start, fixture.clock, true)
        .unwrap();
    assert_eq!(first.pinged, Some(1));
    assert_eq!(first.view.notifications, 1);
    assert!(first.view.is_flashing);
    assert!(first.view.needs_attention());

    let t1 = fixture.epoch_ms(1);
    fixture
        .queue
        .report_notification(&active("n1", pid, None, t1, "Updated"), t1, true)
        .unwrap();
    let updated = fixture
        .alerts
        .refresh(
            fixture.start + Duration::from_secs(40),
            fixture.clock + Duration::from_secs(40),
            true,
        )
        .unwrap();
    assert_eq!(updated.pinged, None);
    assert_eq!(updated.view.notifications, 1);
    assert_eq!(updated.view.icon_name(), "approval-queue-notification");

    let t2 = fixture.epoch_ms(41);
    fixture
        .queue
        .report_notification(&dismissed("n1", t2), t2, true)
        .unwrap();
    let gone = fixture
        .alerts
        .refresh(
            fixture.start + Duration::from_secs(41),
            fixture.clock + Duration::from_secs(41),
            true,
        )
        .unwrap();
    assert_eq!(gone.view.notifications, 0);
    assert_eq!(gone.view.icon_name(), "approval-queue-empty");

    let t3 = fixture.epoch_ms(42);
    fixture
        .queue
        .report_notification(&active("n1", pid, None, t3, "Second incident"), t3, true)
        .unwrap();
    let second = fixture
        .alerts
        .refresh(
            fixture.start + Duration::from_secs(42),
            fixture.clock + Duration::from_secs(42),
            true,
        )
        .unwrap();
    assert_eq!(second.pinged, Some(1));
    assert_eq!(second.view.notifications, 1);
}

#[test]
fn should_prune_expired_dead_pid_and_old_temp_files_without_open_list() {
    let mut fixture = Fixture::with_settings("{}");
    let t0 = fixture.epoch_ms(0);
    fixture
        .queue
        .report_notification(&active("ttl", None, Some(10), t0, "Short"), t0, true)
        .unwrap();
    fixture
        .queue
        .report_notification(
            &active("dead", Some(NO_PROCESS), None, t0, "Dead"),
            t0,
            true,
        )
        .unwrap();
    let folder = fixture.folder.path().join("approval-queue/notifications");
    let old_tmp = folder.join(".stale.tmp");
    fs::write(&old_tmp, "").unwrap();
    fs::File::options()
        .write(true)
        .open(&old_tmp)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(120))
        .unwrap();

    let refreshed = fixture
        .alerts
        .refresh(
            fixture.start + Duration::from_secs(15),
            fixture.clock + Duration::from_secs(15),
            true,
        )
        .unwrap();
    assert_eq!(refreshed.view.notifications, 0);
    assert!(!folder.join("own.ttl.json").exists());
    assert!(!folder.join("own.dead.json").exists());
    assert!(!old_tmp.exists());
}

#[test]
fn should_apply_high_alert_and_missing_tray_rules_for_notifications() {
    let mut high_tray = Fixture::with_settings(r#"{"high_alert":true}"#);
    let t0 = high_tray.epoch_ms(0);
    high_tray
        .queue
        .report_notification(
            &active("n1", Some(process::id()), None, t0, "Agy"),
            t0,
            true,
        )
        .unwrap();
    let res = high_tray
        .alerts
        .refresh(high_tray.start, high_tray.clock, true)
        .unwrap();
    assert_eq!(res.pinged, Some(1));
    assert!(!res.shows_list);

    let mut no_tray = Fixture::with_settings("{}");
    let t0 = no_tray.epoch_ms(0);
    no_tray
        .queue
        .report_notification(
            &active("n1", Some(process::id()), None, t0, "Agy"),
            t0,
            true,
        )
        .unwrap();
    let res = no_tray
        .alerts
        .refresh(no_tray.start, no_tray.clock, false)
        .unwrap();
    assert_eq!(res.pinged, Some(1));
    assert!(res.shows_list);

    let mut mixed = Fixture::with_settings(r#"{"high_alert":true}"#);
    let t0 = mixed.epoch_ms(0);
    mixed
        .queue
        .report_notification(
            &active("n1", Some(process::id()), None, t0, "Agy"),
            t0,
            true,
        )
        .unwrap();
    let _prompt = mixed.queue.add(&entry()).unwrap();
    let res = mixed
        .alerts
        .refresh(mixed.start, mixed.clock, true)
        .unwrap();
    assert_eq!(res.pinged, Some(2));
    assert!(res.shows_list);
}
