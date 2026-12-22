use std::{collections::HashSet, fs, os::unix::fs::PermissionsExt, time::SystemTime};

use super::Feed;
use crate::{
    entry::Entry,
    judge_lines::{GivenVerdict, Verdict},
    judge_state::{JudgeState, Judgment},
    queue_folder::QueueFolder,
};

fn approve(queue: &QueueFolder, id: &str) {
    queue
        .set_judgment(
            id,
            &Judgment {
                state: JudgeState::ApprovedByJudge(GivenVerdict {
                    verdict: Verdict::Safe,
                    reason: String::new(),
                    summary: String::new(),
                }),
                at: 1,
            },
        )
        .unwrap();
}

#[test]
fn should_remember_only_live_and_retained_approvals_after_a_complete_scan() {
    let runtime = tempfile::tempdir().unwrap();
    let queue = QueueFolder::in_runtime_folder(runtime.path());
    queue.create().unwrap();
    let mut feed = Feed::default();
    let now = SystemTime::now();
    let live = queue.add(&Entry::default()).unwrap();
    let mut retained = queue.add(&Entry::default()).unwrap();
    let retained_id = retained.id().to_owned();
    approve(&queue, live.id());
    approve(&queue, &retained_id);
    retained.keep_judgment();
    drop(retained);
    let initial = feed.refresh(&queue, now, false);
    assert_eq!(initial.notices, [live.id(), &retained_id]);

    let root = runtime.path().join("approval-queue");
    let judgments = root.join("judgments");
    fs::remove_file(judgments.join(live.id())).unwrap();
    let original = fs::read(judgments.join(&retained_id)).unwrap();
    fs::write(judgments.join(&retained_id), b"{").unwrap();
    for _ in 0..64 {
        let waiting = queue.add(&Entry::default()).unwrap();
        approve(&queue, waiting.id());
        assert_eq!(feed.refresh(&queue, now, false).notices, [waiting.id()]);
    }
    assert_eq!(
        feed.refresh(&queue, now, false).notices,
        Vec::<String>::new()
    );
    let remaining = HashSet::from([live.id().to_owned(), retained_id.clone()]);
    assert_eq!(feed.approvals, remaining);

    fs::remove_file(judgments.join(&retained_id)).unwrap();
    for folder in ["entries", "judgments"] {
        fs::rename(root.join(folder), root.join("paused")).unwrap();
        let failed = feed.refresh(&queue, now, false);
        let snapshot = failed.snapshot.unwrap();
        assert_ne!(snapshot.errors, Vec::<String>::new());
        assert_eq!(snapshot.stale, folder == "entries");
        assert_eq!(failed.interrupted, snapshot.stale);
        assert_eq!(failed.notices, Vec::<String>::new());
        assert_eq!(feed.approvals, remaining);
        fs::rename(root.join("paused"), root.join(folder)).unwrap();
        fs::write(judgments.join(&retained_id), &original).unwrap();
        assert_eq!(
            feed.refresh(&queue, now, false).notices,
            Vec::<String>::new()
        );
    }
    approve(&queue, live.id());
    assert_eq!(
        feed.refresh(&queue, now, true).notices,
        Vec::<String>::new()
    );
    drop(live);
    fs::remove_file(judgments.join(&retained_id)).unwrap();
    assert_eq!(
        feed.refresh(&queue, now, false).notices,
        Vec::<String>::new()
    );
    assert!(feed.approvals.is_empty());
}

#[test]
fn should_report_leftover_cleanup_error_and_clear_it_once_readable() {
    let runtime = tempfile::tempdir().unwrap();
    let queue = QueueFolder::in_runtime_folder(runtime.path());
    queue.create().unwrap();
    let mut feed = Feed::default();
    let now = SystemTime::now();
    let _live = queue.add(&Entry::default()).unwrap();

    let titles = runtime.path().join("approval-queue/titles");
    let orphan = titles.join("1-1-2");
    fs::write(&orphan, "stale title").unwrap();
    fs::set_permissions(&titles, fs::Permissions::from_mode(0o000)).unwrap();

    let failed = feed.refresh(&queue, now, false);
    fs::set_permissions(&titles, fs::Permissions::from_mode(0o700)).unwrap();
    let failed_snapshot = failed.snapshot.unwrap();
    assert!(!failed_snapshot.stale);
    assert_eq!(failed_snapshot.prompts.len(), 1);
    assert!(
        failed_snapshot
            .errors
            .iter()
            .any(|error| error.starts_with("Queue cleanup failed:")),
        "{:?}",
        failed_snapshot.errors
    );

    let cleared = feed.refresh(&queue, now, false);
    let cleared_snapshot = cleared.snapshot.unwrap();
    assert!(!cleared_snapshot.stale);
    assert!(
        cleared_snapshot.errors.is_empty(),
        "{:?}",
        cleared_snapshot.errors
    );
    assert!(!orphan.exists());
}
