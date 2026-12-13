use anyhow::Result;
use approval_queue::notification::{
    LOCAL_DISMISS_TTL_SECS, LocalDismissRefusal, NotificationAction, NotificationChange,
    NotificationLifetime, NotificationReport, NotificationStatus, StoredNotification,
    TOMBSTONE_TTL_SECS,
};
use serde_json::{Value, json};

fn active_json() -> Value {
    json!({
        "version": 1,
        "kind": "notification",
        "state": "active",
        "id": "agy-perm-1",
        "host": "antigravity",
        "user": "agent",
        "pid": 1234,
        "sent_at": 1_000_000,
        "title": "Antigravity needs approval",
        "body": "Run cargo test",
        "session": "conv-1",
        "folder": "/home/agent/git/dotfiles",
    })
}

fn dismissed_json() -> Value {
    json!({
        "version": 1,
        "kind": "notification",
        "state": "dismissed",
        "id": "agy-perm-1",
        "user": "agent",
        "pid": 1234,
        "sent_at": 1_000_100,
    })
}

fn with(mut value: Value, key: &str, field: Value) -> Value {
    value[key] = field;
    value
}

fn without(mut value: Value, key: &str) -> Value {
    value.as_object_mut().unwrap().remove(key);
    value
}

fn parsed(value: &Value) -> Result<NotificationReport> {
    NotificationReport::parse(&value.to_string())
}

fn stored(change: NotificationChange) -> StoredNotification {
    match change {
        NotificationChange::Store(stored) => *stored,
        NotificationChange::Keep => panic!("expected Store, got Keep"),
    }
}

#[test]
fn should_apply_full_active_and_dismissed_transition_matrix() {
    let active_1 = parsed(&with(active_json(), "sent_at", json!(1_000_000))).unwrap();
    let stored_1 = stored(StoredNotification::after_report(
        None, &active_1, 1_000_250, true,
    ));
    let NotificationStatus::Active {
        created_at,
        created_at_millis,
        incident_sent_at,
        lifetime,
        ..
    } = &stored_1.status
    else {
        panic!("expected active");
    };
    assert_eq!(
        (*created_at, *created_at_millis, *incident_sent_at),
        (1000, 1_000_250, 1_000_000)
    );
    assert_eq!(*lifetime, NotificationLifetime::Process { pid: 1234 });

    let stale_active = parsed(&with(active_json(), "sent_at", json!(999_999))).unwrap();
    assert_eq!(
        StoredNotification::after_report(Some(&stored_1), &stale_active, 1_001_000, true),
        NotificationChange::Keep
    );
    let stale_dismiss = parsed(&with(dismissed_json(), "sent_at", json!(999_999))).unwrap();
    assert_eq!(
        StoredNotification::after_report(Some(&stored_1), &stale_dismiss, 1_001_000, true),
        NotificationChange::Keep
    );

    let updated_report = parsed(&with(
        with(active_json(), "sent_at", json!(1_001_000)),
        "title",
        json!("Updated title"),
    ))
    .unwrap();
    let updated = stored(StoredNotification::after_report(
        Some(&stored_1),
        &updated_report,
        1_002_000,
        true,
    ));
    let NotificationStatus::Active {
        created_at,
        created_at_millis,
        incident_sent_at,
        content,
        ..
    } = &updated.status
    else {
        panic!("expected active");
    };
    assert_eq!(
        (*created_at, *created_at_millis, *incident_sent_at),
        (1000, 1_000_250, 1_000_000)
    );
    assert_eq!(content.title, "Updated title");
    assert_eq!(updated.last_sent_at, 1_001_000);

    let remote_dismiss = parsed(&with(dismissed_json(), "sent_at", json!(1_001_000))).unwrap();
    let dismissed_remotely = stored(StoredNotification::after_report(
        Some(&updated),
        &remote_dismiss,
        1_003_000,
        true,
    ));
    assert_eq!(
        dismissed_remotely.status,
        NotificationStatus::DismissedRemotely { dismissed_at: 1003 }
    );
    assert_eq!(
        dismissed_remotely.after_local_dismiss(1_000_000, 1004),
        Ok(None)
    );
}

#[test]
fn should_apply_remote_tombstone_transitions_and_reopen_on_newer_incident() {
    let remote_dismiss = parsed(&with(dismissed_json(), "sent_at", json!(1_001_000))).unwrap();
    let dismissed_remotely = stored(StoredNotification::after_report(
        None,
        &remote_dismiss,
        1_003_000,
        true,
    ));
    assert_eq!(
        dismissed_remotely.status,
        NotificationStatus::DismissedRemotely { dismissed_at: 1003 }
    );

    let same_ts_active = parsed(&with(active_json(), "sent_at", json!(1_001_000))).unwrap();
    assert_eq!(
        StoredNotification::after_report(
            Some(&dismissed_remotely),
            &same_ts_active,
            1_004_000,
            true
        ),
        NotificationChange::Keep
    );
    let same_ts_dismiss = parsed(&with(dismissed_json(), "sent_at", json!(1_001_000))).unwrap();
    assert_eq!(
        StoredNotification::after_report(
            Some(&dismissed_remotely),
            &same_ts_dismiss,
            1_004_000,
            true
        ),
        NotificationChange::Keep
    );

    let newer_dismiss = parsed(&with(dismissed_json(), "sent_at", json!(1_001_001))).unwrap();
    let refreshed_tombstone = stored(StoredNotification::after_report(
        Some(&dismissed_remotely),
        &newer_dismiss,
        1_005_000,
        true,
    ));
    assert_eq!(
        refreshed_tombstone.status,
        NotificationStatus::DismissedRemotely { dismissed_at: 1005 }
    );

    let next_incident = parsed(&with(active_json(), "sent_at", json!(1_001_002))).unwrap();
    let active_2 = stored(StoredNotification::after_report(
        Some(&refreshed_tombstone),
        &next_incident,
        1_006_500,
        true,
    ));
    let NotificationStatus::Active {
        created_at,
        created_at_millis,
        incident_sent_at,
        ..
    } = &active_2.status
    else {
        panic!("expected active");
    };
    assert_eq!(
        (*created_at, *created_at_millis, *incident_sent_at),
        (1006, 1_006_500, 1_001_002)
    );
}

#[test]
fn should_suppress_locally_dismissed_notifications_until_remote_dismissal() {
    let active_1000 = parsed(&with(active_json(), "sent_at", json!(1_000_000))).unwrap();
    let active = stored(StoredNotification::after_report(
        None,
        &active_1000,
        1_000_000,
        true,
    ));

    assert_eq!(
        active.after_local_dismiss(999_999, 1001),
        Err(LocalDismissRefusal::IncidentChanged)
    );
    let local = active
        .after_local_dismiss(1_000_000, 1001)
        .unwrap()
        .unwrap();
    assert_eq!(local.after_local_dismiss(1_000_000, 1002), Ok(None));

    let stale = parsed(&with(active_json(), "sent_at", json!(999_000))).unwrap();
    assert_eq!(
        StoredNotification::after_report(Some(&local), &stale, 1_002_000, true),
        NotificationChange::Keep
    );

    let active_1500 = parsed(&with(active_json(), "sent_at", json!(1_000_500))).unwrap();
    let still_local = stored(StoredNotification::after_report(
        Some(&local),
        &active_1500,
        1_002_000,
        true,
    ));
    assert_eq!(still_local.last_sent_at, 1_000_500);
    assert!(matches!(
        still_local.status,
        NotificationStatus::DismissedLocally {
            dismissed_at: 1001,
            lifetime: NotificationLifetime::Process { pid: 1234 },
        }
    ));

    let delayed_dismiss_1200 =
        parsed(&with(dismissed_json(), "sent_at", json!(1_000_200))).unwrap();
    assert_eq!(
        StoredNotification::after_report(
            Some(&still_local),
            &delayed_dismiss_1200,
            1_003_000,
            true
        ),
        NotificationChange::Keep
    );

    let remote_dismiss_1600 = parsed(&with(dismissed_json(), "sent_at", json!(1_000_600))).unwrap();
    let remote = stored(StoredNotification::after_report(
        Some(&still_local),
        &remote_dismiss_1600,
        1_004_000,
        true,
    ));
    assert_eq!(
        remote.status,
        NotificationStatus::DismissedRemotely { dismissed_at: 1004 }
    );

    let reopened = stored(StoredNotification::after_report(
        Some(&remote),
        &parsed(&with(active_json(), "sent_at", json!(1_000_700))).unwrap(),
        1_005_000,
        true,
    ));
    assert!(reopened.is_active());
}

#[test]
fn should_handle_expiry_and_backward_clock_steps() {
    let pid_report = parsed(&with(active_json(), "sent_at", json!(2_000_000))).unwrap();
    let pid_active = stored(StoredNotification::after_report(
        None,
        &pid_report,
        2_000_000,
        true,
    ));
    assert!(!pid_active.is_expired(1_940, |_| true));
    assert!(pid_active.is_expired(2_000, |_| false));

    let ttl_report = parsed(&with(
        with(without(active_json(), "pid"), "ttl_secs", json!(30)),
        "sent_at",
        json!(1_940_000),
    ))
    .unwrap();
    let switched = stored(StoredNotification::after_report(
        Some(&pid_active),
        &ttl_report,
        1_940_000,
        true,
    ));
    assert_eq!(
        switched.status,
        NotificationStatus::Active {
            created_at: 2000,
            created_at_millis: 2_000_000,
            incident_sent_at: 2_000_000,
            lifetime: NotificationLifetime::Until {
                set_at: 1940,
                expires_at: 1970,
            },
            content: match &ttl_report.action {
                NotificationAction::Active { content, .. } => content.clone(),
                NotificationAction::Dismissed { .. } => unreachable!(),
            },
        }
    );
    assert!(!switched.is_expired(1969, |_| true));
    assert!(switched.is_expired(1970, |_| true));
    assert!(switched.is_expired(1934, |_| true));

    let local_ttl = switched
        .after_local_dismiss(2_000_000, 1945)
        .unwrap()
        .unwrap();
    assert!(!local_ttl.is_expired(1969, |_| true));
    assert!(local_ttl.is_expired(1970, |_| true));
    assert!(local_ttl.is_expired(1939, |_| true));

    let local_pid = pid_active
        .after_local_dismiss(2_000_000, 2000)
        .unwrap()
        .unwrap();
    assert!(!local_pid.is_expired(2000 + LOCAL_DISMISS_TTL_SECS - 1, |_| true));
    assert!(local_pid.is_expired(2000 + LOCAL_DISMISS_TTL_SECS, |_| true));
    assert!(local_pid.is_expired(2005, |_| false));
    assert!(local_pid.is_expired(1994, |_| true));

    let tombstone = stored(StoredNotification::after_report(
        None,
        &parsed(&with(dismissed_json(), "sent_at", json!(2_000_000))).unwrap(),
        2_000_000,
        true,
    ));
    assert!(!tombstone.is_expired(2000 + TOMBSTONE_TTL_SECS - 1, |_| true));
    assert!(tombstone.is_expired(2000 + TOMBSTONE_TTL_SECS, |_| true));
    assert!(tombstone.is_expired(1994, |_| true));
}
