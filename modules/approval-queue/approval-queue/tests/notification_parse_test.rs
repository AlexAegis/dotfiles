use anyhow::Result;
use approval_queue::notification::{
    MAX_BODY_BYTES, MAX_TTL_SECS, NotificationAction, NotificationReport, ReportedLifetime,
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

#[test]
fn should_parse_valid_active_and_dismissed_reports_with_optional_fields() {
    let full = parsed(&active_json()).unwrap();
    assert_eq!(full.pid(), Some(1234));
    let NotificationAction::Active { content, lifetime } = full.action else {
        panic!("expected active");
    };
    assert_eq!(content.title, "Antigravity needs approval");
    assert_eq!(content.body.as_deref(), Some("Run cargo test"));
    assert_eq!(content.session.as_deref(), Some("conv-1"));
    assert_eq!(content.folder.as_deref(), Some("/home/agent/git/dotfiles"));
    assert_eq!(lifetime, ReportedLifetime::Process(1234));

    let minimal = without(
        without(without(without(active_json(), "pid"), "body"), "session"),
        "folder",
    );
    let minimal = parsed(&minimal).unwrap();
    assert_eq!(minimal.pid(), None);
    let NotificationAction::Active { content, lifetime } = minimal.action else {
        panic!("expected active");
    };
    assert_eq!(content.body, None);
    assert_eq!(content.session, None);
    assert_eq!(content.folder, None);
    assert_eq!(lifetime, ReportedLifetime::TtlSecs(MAX_TTL_SECS));

    let with_nulls = with(
        with(
            with(
                with(without(active_json(), "pid"), "ttl_secs", json!(30)),
                "body",
                Value::Null,
            ),
            "session",
            Value::Null,
        ),
        "folder",
        Value::Null,
    );
    let with_nulls = parsed(&with_nulls).unwrap();
    let NotificationAction::Active { content, lifetime } = with_nulls.action else {
        panic!("expected active");
    };
    assert_eq!(lifetime, ReportedLifetime::TtlSecs(30));
    assert_eq!(
        (content.body, content.session, content.folder),
        (None, None, None)
    );

    let dismissed = parsed(&without(dismissed_json(), "pid")).unwrap();
    assert_eq!(dismissed.pid(), None);
    assert_eq!(
        dismissed.action,
        NotificationAction::Dismissed { pid: None }
    );
}

#[test]
fn should_refuse_invalid_active_and_dismissed_header_fields() {
    for (name, value, expected) in [
        (
            "version",
            with(active_json(), "version", json!(2)),
            "Notification version 2 is not 1",
        ),
        (
            "kind",
            with(active_json(), "kind", json!("session")),
            "Notification report has another form",
        ),
        (
            "state",
            with(active_json(), "state", json!("idle")),
            "Notification report has another form",
        ),
        (
            "extra_active",
            with(active_json(), "extra", json!(1)),
            "Notification report has another form",
        ),
        (
            "extra_dismissed",
            with(dismissed_json(), "title", json!("x")),
            "Notification report has another form",
        ),
        (
            "empty_host",
            with(active_json(), "host", json!("")),
            "Notification field host is empty",
        ),
        (
            "long_host",
            with(active_json(), "host", json!("a".repeat(33))),
            "Notification field host is longer than 32 bytes",
        ),
        (
            "bad_user",
            with(active_json(), "user", json!("Agent")),
            "Notification field user is no account name",
        ),
        (
            "bad_id",
            with(active_json(), "id", json!("a.b")),
            "Notification field id is no notification ID",
        ),
        (
            "long_id",
            with(active_json(), "id", json!("a".repeat(129))),
            "Notification field id is no notification ID",
        ),
        (
            "pid_zero",
            with(active_json(), "pid", json!(0)),
            "Notification field pid is 0",
        ),
        (
            "dismissed_pid_zero",
            with(dismissed_json(), "pid", json!(0)),
            "Notification field pid is 0",
        ),
        (
            "missing_sent_at",
            without(active_json(), "sent_at"),
            "Notification report has another form",
        ),
    ] {
        assert_eq!(parsed(&value).unwrap_err().to_string(), expected, "{name}");
    }
}

#[test]
fn should_refuse_invalid_ttl_title_body_session_and_folder_fields() {
    for (name, value, expected) in [
        (
            "ttl_with_pid",
            with(active_json(), "ttl_secs", json!(30)),
            "Notification field ttl_secs is only allowed when pid is omitted",
        ),
        (
            "ttl_zero",
            with(without(active_json(), "pid"), "ttl_secs", json!(0)),
            "Notification field ttl_secs must be between 1 and 86400",
        ),
        (
            "ttl_over_max",
            with(
                without(active_json(), "pid"),
                "ttl_secs",
                json!(MAX_TTL_SECS + 1),
            ),
            "Notification field ttl_secs must be between 1 and 86400",
        ),
        (
            "empty_title",
            with(active_json(), "title", json!("")),
            "Request field title is empty",
        ),
        (
            "ctrl_title",
            with(active_json(), "title", json!("hi\nthere")),
            "Request field title has a control character",
        ),
        (
            "long_title",
            with(active_json(), "title", json!("x".repeat(145))),
            "Request field title is longer than 144 characters",
        ),
        (
            "empty_body",
            with(active_json(), "body", json!("")),
            "Notification field body is empty",
        ),
        (
            "long_body",
            with(active_json(), "body", json!("x".repeat(MAX_BODY_BYTES + 1))),
            "Notification field body is longer than 8192 bytes",
        ),
        (
            "empty_session",
            with(active_json(), "session", json!("")),
            "Notification field session is empty",
        ),
        (
            "bad_session",
            with(active_json(), "session", json!("../bad")),
            "Notification field session is no session ID",
        ),
        (
            "empty_folder",
            with(active_json(), "folder", json!("")),
            "Notification field folder is empty",
        ),
        (
            "long_folder",
            with(active_json(), "folder", json!("x".repeat(4097))),
            "Notification field folder is longer than 4096 bytes",
        ),
    ] {
        assert_eq!(parsed(&value).unwrap_err().to_string(), expected, "{name}");
    }
}
