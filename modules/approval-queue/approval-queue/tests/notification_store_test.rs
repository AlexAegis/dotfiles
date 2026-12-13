use std::{
    fs,
    os::unix::fs::MetadataExt,
    process,
    time::{Duration, SystemTime},
};

use approval_queue::{
    notification::{
        NotificationAction, NotificationContent, NotificationOutcome, NotificationReport,
        ReportedLifetime,
    },
    queue_folder::{MAX_ACTIVE_NOTIFICATIONS, MAX_TOMBSTONES, QueueFolder},
};
use serde_json::json;
use tempfile::TempDir;

const NO_PROCESS: u32 = u32::MAX;

fn queue() -> (TempDir, QueueFolder) {
    let runtime_folder = TempDir::new().unwrap();
    let queue = QueueFolder::in_runtime_folder(runtime_folder.path());
    queue.create().unwrap();
    (runtime_folder, queue)
}

fn active_report(user: &str, id: &str, pid: Option<u32>, sent_at: u64) -> NotificationReport {
    let mut line = json!({
        "version": 1,
        "kind": "notification",
        "state": "active",
        "id": id,
        "host": "antigravity",
        "user": user,
        "sent_at": sent_at,
        "title": format!("Title {id}"),
    });
    if let Some(pid) = pid {
        line["pid"] = json!(pid);
    }
    NotificationReport::parse(&line.to_string()).unwrap()
}

fn dismissed_report(user: &str, id: &str, pid: Option<u32>, sent_at: u64) -> NotificationReport {
    let mut line = json!({
        "version": 1,
        "kind": "notification",
        "state": "dismissed",
        "id": id,
        "user": user,
        "sent_at": sent_at,
    });
    if let Some(pid) = pid {
        line["pid"] = json!(pid);
    }
    NotificationReport::parse(&line.to_string()).unwrap()
}

#[test]
fn should_isolate_verified_owner_and_other_user_notification_keys() {
    let (_dir, queue) = queue();
    let pid = Some(process::id());
    queue
        .report_notification(
            &active_report("alex", "same", pid, 1_000_000),
            1_000_000,
            true,
        )
        .unwrap();
    queue
        .report_notification(
            &active_report("agent", "same", pid, 1_000_001),
            1_000_001,
            false,
        )
        .unwrap();
    let listed = queue.notifications(1001).unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].key, "own.same");
    assert_eq!(listed[1].key, "other.agent.same");
    queue
        .report_notification(
            &dismissed_report("agent", "same", pid, 1_000_002),
            1_000_002,
            false,
        )
        .unwrap();
    let left = queue.notifications(1002).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].key, "own.same");
}

#[test]
fn should_refuse_invalid_direct_report_keys_and_future_sent_at_in_every_state() {
    let (dir, queue) = queue();
    let folder = dir.path().join("approval-queue/notifications");
    for (user, id) in [("alex", "a.b"), ("BadUser", "ok")] {
        let invalid = NotificationReport {
            user: user.to_owned(),
            id: id.to_owned(),
            sent_at: 1_000_000,
            action: NotificationAction::Active {
                content: NotificationContent {
                    host: "h".to_owned(),
                    title: "t".to_owned(),
                    body: None,
                    session: None,
                    folder: None,
                },
                lifetime: ReportedLifetime::TtlSecs(60),
            },
        };
        assert!(
            queue
                .report_notification(&invalid, 1_000_000, true)
                .is_err()
        );
    }
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);

    let pid = Some(process::id());
    let future = active_report("alex", "n1", pid, 1_005_001);
    assert_eq!(
        queue
            .report_notification(&future, 1_000_000, true)
            .unwrap_err()
            .to_string(),
        "Report field sent_at is after the time of the service"
    );
    queue
        .report_notification(
            &active_report("alex", "n1", pid, 1_000_000),
            1_000_000,
            true,
        )
        .unwrap();
    assert!(queue.report_notification(&future, 1_000_000, true).is_err());
    assert!(
        queue
            .dismiss_notification("own.n1", 1_000_000, 1000)
            .unwrap()
    );
    assert!(queue.report_notification(&future, 1_000_000, true).is_err());
    queue
        .report_notification(
            &dismissed_report("alex", "n1", pid, 1_000_001),
            1_000_001,
            true,
        )
        .unwrap();
    assert!(queue.report_notification(&future, 1_000_001, true).is_err());
}

#[test]
fn should_enforce_active_cap_separately_from_local_dismissals_and_buckets() {
    let (_dir, queue) = queue();
    let pid = Some(process::id());
    for i in 0..MAX_ACTIVE_NOTIFICATIONS {
        queue
            .report_notification(
                &active_report("agent", &format!("a{i}"), pid, 1_000_000),
                1_000_000,
                false,
            )
            .unwrap();
    }
    assert_eq!(
        queue
            .report_notification(
                &active_report("other", "overflow", pid, 1_000_000),
                1_000_000,
                false
            )
            .unwrap_err()
            .to_string(),
        "User has 64 active notifications"
    );
    queue
        .report_notification(
            &active_report("agent", "a0", pid, 1_000_001),
            1_000_001,
            false,
        )
        .unwrap();
    queue
        .report_notification(
            &active_report("alex", "own0", pid, 1_000_000),
            1_000_000,
            true,
        )
        .unwrap();

    for i in 0..MAX_ACTIVE_NOTIFICATIONS {
        assert!(
            queue
                .dismiss_notification(&format!("other.agent.a{i}"), 1_000_000, 1001)
                .unwrap()
        );
    }
    queue
        .report_notification(
            &active_report("agent", "a64", pid, 1_001_000),
            1_001_000,
            false,
        )
        .unwrap();
    assert_eq!(queue.notifications(1002).unwrap().len(), 2);
}

#[test]
fn should_evict_remote_then_local_tombstones_oldest_first_across_all_transitions() {
    let (dir, queue) = queue();
    let folder = dir.path().join("approval-queue/notifications");
    let pid = Some(process::id());

    for i in 0..2u64 {
        let now = 2_000 + i;
        queue
            .report_notification(
                &dismissed_report("alex", &format!("rem-{i:03}"), None, now * 1000),
                now * 1000,
                true,
            )
            .unwrap();
    }
    for i in 0..(MAX_TOMBSTONES - 2) {
        let now = 2_002 + u64::from(i > 0);
        let id = format!("loc-{i:03}");
        queue
            .report_notification(
                &active_report("alex", &id, pid, now * 1000),
                now * 1000,
                true,
            )
            .unwrap();
        assert!(
            queue
                .dismiss_notification(&format!("own.{id}"), now * 1000, now)
                .unwrap()
        );
    }
    assert_eq!(fs::read_dir(&folder).unwrap().count(), MAX_TOMBSTONES);

    queue
        .report_notification(
            &dismissed_report("alex", "extra-absent", None, 2_020_000),
            2_020_000,
            true,
        )
        .unwrap();
    assert!(!folder.join("own.rem-000.json").exists());

    queue
        .report_notification(
            &active_report("alex", "act-rem", pid, 2_021_000),
            2_021_000,
            true,
        )
        .unwrap();
    queue
        .report_notification(
            &dismissed_report("alex", "act-rem", pid, 2_021_001),
            2_021_001,
            true,
        )
        .unwrap();
    assert!(!folder.join("own.rem-001.json").exists());

    for extra in ["act-loc-1", "act-loc-2", "act-loc-3"] {
        queue
            .report_notification(
                &active_report("alex", extra, pid, 2_022_000),
                2_022_000,
                true,
            )
            .unwrap();
        assert!(
            queue
                .dismiss_notification(&format!("own.{extra}"), 2_022_000, 2_022)
                .unwrap()
        );
    }
    assert!(!folder.join("own.loc-000.json").exists());
    assert!(folder.join("own.loc-001.json").exists());
    assert_eq!(fs::read_dir(&folder).unwrap().count(), MAX_TOMBSTONES);
}

#[test]
fn should_enforce_local_dismiss_cas_and_keep_short_lived_dismissed_tombstone() {
    let (_dir, queue) = queue();
    let pid = Some(process::id());
    queue
        .report_notification(
            &active_report("alex", "k1", pid, 1_000_000),
            1_000_000,
            true,
        )
        .unwrap();
    queue
        .report_notification(
            &dismissed_report("alex", "k1", Some(NO_PROCESS), 1_001_000),
            1_001_000,
            true,
        )
        .unwrap();
    assert_eq!(
        queue
            .report_notification(
                &active_report("alex", "k1", pid, 1_000_500),
                1_002_000,
                true
            )
            .unwrap(),
        NotificationOutcome::Kept
    );
    assert_eq!(queue.notifications(1002).unwrap(), []);

    queue
        .report_notification(
            &active_report("alex", "k1", pid, 1_002_000),
            1_002_000,
            true,
        )
        .unwrap();
    assert_eq!(
        queue
            .dismiss_notification("own.k1", 1_000_000, 1003)
            .unwrap_err()
            .to_string(),
        "No dismissal: a newer notification replaced it"
    );
    assert_eq!(queue.notifications(1003).unwrap().len(), 1);
    assert!(
        queue
            .dismiss_notification("own.k1", 1_002_000, 1003)
            .unwrap()
    );
    assert!(
        !queue
            .dismiss_notification("own.k1", 1_002_000, 1003)
            .unwrap()
    );
    assert!(!queue.dismiss_notification("own.missing", 1, 1003).unwrap());
}

#[test]
fn should_prune_dead_corrupt_and_old_temp_files_without_unlinking_lock_inode() {
    let (dir, queue) = queue();
    let root = dir.path().join("approval-queue");
    let folder = root.join("notifications");
    let lock = root.join("notifications.lock");
    let lock_ino = fs::metadata(&lock).unwrap().ino();
    fs::File::options()
        .write(true)
        .open(&lock)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(3_600))
        .unwrap();

    queue
        .report_notification(
            &active_report("alex", "live", Some(process::id()), 1_000_000),
            1_000_000,
            true,
        )
        .unwrap();
    queue
        .report_notification(
            &active_report("alex", "dead", Some(NO_PROCESS), 1_000_000),
            1_000_000,
            true,
        )
        .unwrap();
    fs::write(folder.join("own.corrupt.json"), "{").unwrap();
    fs::write(folder.join(".fresh.tmp"), "").unwrap();
    let old_tmp = folder.join(".old.tmp");
    fs::write(&old_tmp, "").unwrap();
    fs::File::options()
        .write(true)
        .open(&old_tmp)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(120))
        .unwrap();

    assert_eq!(queue.notifications(1001).unwrap().len(), 1);
    queue.prune_notifications(1001).unwrap();
    assert_eq!(fs::metadata(&lock).unwrap().ino(), lock_ino);
    assert!(folder.join("own.live.json").exists());
    assert!(folder.join(".fresh.tmp").exists());
    assert!(!folder.join("own.dead.json").exists());
    assert!(!folder.join("own.corrupt.json").exists());
    assert!(!old_tmp.exists());

    fs::write(folder.join("own.reused.json"), "not-json").unwrap();
    queue
        .report_notification(
            &active_report("alex", "reused", Some(process::id()), 1_002_000),
            1_002_000,
            true,
        )
        .unwrap();
    assert_eq!(queue.notifications(1002).unwrap().len(), 2);
}
