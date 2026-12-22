use super::*;

#[test]
fn should_stop_waking_an_empty_queue_when_the_mute_expires() {
    let mut board = Board::default();
    let snapshot = Snapshot {
        muted_until: Some(std::time::UNIX_EPOCH + std::time::Duration::from_secs(2)),
        ..Snapshot::default()
    };
    board.poll(
        0.0,
        0,
        1999,
        Some(Update {
            snapshot: Some(snapshot),
            ..Update::default()
        }),
    );
    assert_eq!(board.next_wake(), Some(Duration::from_millis(1)));
    assert!(board.poll(1.0, 1, 2000, None));
    assert_eq!(board.next_wake(), None);
    assert!(!board.poll(2.0, 2, 3000, None));
}

#[test]
fn should_remove_the_mute_when_a_poll_crosses_expiry_within_a_second() {
    let mut board = Board::default();
    let snapshot = Snapshot {
        muted_until: Some(UNIX_EPOCH + Duration::from_millis(1500)),
        ..Snapshot::default()
    };
    board.poll(
        0.0,
        0,
        1400,
        Some(Update {
            snapshot: Some(snapshot),
            ..Update::default()
        }),
    );
    assert_eq!(board.next_wake(), Some(Duration::from_millis(100)));
    assert!(board.poll(0.1, 1, 1500, None));
    assert_eq!(board.next_wake(), None);
    assert!(!board.poll(0.6, 2, 2000, None));
}

#[test]
fn should_wake_an_idle_queue_only_when_the_mute_label_changes() {
    let mut board = Board::default();
    board.poll(
        0.0,
        0,
        500,
        Some(Update {
            snapshot: Some(Snapshot {
                muted_until: Some(UNIX_EPOCH + Duration::from_millis(81_250)),
                ..Snapshot::default()
            }),
            ..Update::default()
        }),
    );
    assert_eq!(board.next_wake(), Some(Duration::from_millis(20_750)));
    assert!(board.poll(20.75, 1, 21_250, None));
    assert_eq!(board.next_wake(), Some(Duration::from_secs(60)));
}

#[test]
fn should_wait_for_both_a_commit_and_a_later_frame() {
    let mut board = Board::default();
    board.poll(
        1.0,
        0,
        0,
        Some(Update {
            snapshot: Some(Snapshot::default()),
            ..Update::default()
        }),
    );
    board.poll(1.0, 1, 0, None);
    assert!(board.drawn.is_none());
    board.poll(2.0, 1, 0, None);
    assert!(board.drawn.is_some());
}

#[test]
fn should_redraw_after_hidden_commits_before_promoting_an_update() {
    let mut board = Board::default();
    let snapshot = |label: &str| {
        Some(Update {
            snapshot: Some(Snapshot {
                errors: vec![label.to_owned()],
                ..Snapshot::default()
            }),
            ..Update::default()
        })
    };
    board.poll(1.0, 0, 0, snapshot("visible"));
    board.poll(2.0, 1, 0, snapshot("new"));
    board.hidden(2.1, 0, None);
    assert!(board.hidden(2.2, 0, snapshot("hidden")));
    assert!(board.poll(3.0, 3, 0, None));
    assert_eq!(board.drawn().unwrap().snapshot.errors, ["visible"]);
    board.poll(4.0, 3, 0, None);
    assert_eq!(board.drawn().unwrap().snapshot.errors, ["visible"]);
    board.poll(5.0, 4, 0, None);
    assert_eq!(board.drawn().unwrap().snapshot.errors, ["hidden"]);
}

#[test]
fn should_wait_for_a_commit_after_the_last_wake() {
    let mut board = Board::default();
    for (time, error) in [(0.0, "old"), (1.0, "first wake"), (1.0, "last wake")] {
        board.poll(
            time,
            u64::from(time > 0.0),
            0,
            Some(Update {
                snapshot: Some(Snapshot {
                    errors: vec![error.into()],
                    ..Snapshot::default()
                }),
                ..Update::default()
            }),
        );
    }
    board.poll(1.0, 2, 0, None);
    assert_eq!(board.drawn().unwrap().snapshot.errors, ["old"]);
    board.poll(2.0, 2, 0, None);
    assert_eq!(board.drawn().unwrap().snapshot.errors, ["last wake"]);
}
