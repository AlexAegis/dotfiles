use anyhow::{Context, Result, ensure};
use serde::Deserialize;

use crate::{
    notification::{
        MAX_BODY_BYTES, MAX_TTL_SECS, NotificationAction, NotificationContent, NotificationReport,
        ReportedLifetime,
    },
    request::{VERSION, check_title, is_account_name},
    session_state::is_session_id,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Kind {
    Notification,
}

#[derive(Debug, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case", deny_unknown_fields)]
enum RawReport {
    Active {
        version: u32,
        #[serde(rename = "kind")]
        _kind: Kind,
        user: String,
        id: String,
        host: String,
        pid: Option<u32>,
        ttl_secs: Option<u64>,
        sent_at: u64,
        title: String,
        body: Option<String>,
        session: Option<String>,
        folder: Option<String>,
    },
    Dismissed {
        version: u32,
        #[serde(rename = "kind")]
        _kind: Kind,
        user: String,
        id: String,
        pid: Option<u32>,
        sent_at: u64,
    },
}

pub(super) fn parse_report(line: &str) -> Result<NotificationReport> {
    let raw: RawReport =
        serde_json::from_str(line).context("Notification report has another form")?;
    match raw {
        RawReport::Active {
            version,
            user,
            id,
            host,
            pid,
            ttl_secs,
            sent_at,
            title,
            body,
            session,
            folder,
            ..
        } => {
            check_common(version, &user, &id, pid)?;
            check_text("host", &host, 32)?;
            check_title(&title)?;
            let lifetime = if let Some(pid) = pid {
                ensure!(
                    ttl_secs.is_none(),
                    "Notification field ttl_secs is only allowed when pid is omitted"
                );
                ReportedLifetime::Process(pid)
            } else {
                let ttl_secs = ttl_secs.unwrap_or(MAX_TTL_SECS);
                ensure!(
                    (1..=MAX_TTL_SECS).contains(&ttl_secs),
                    "Notification field ttl_secs must be between 1 and {MAX_TTL_SECS}"
                );
                ReportedLifetime::TtlSecs(ttl_secs)
            };
            if let Some(body) = &body {
                check_text("body", body, MAX_BODY_BYTES)?;
            }
            if let Some(session) = &session {
                ensure!(!session.is_empty(), "Notification field session is empty");
                ensure!(
                    is_session_id(session),
                    "Notification field session is no session ID"
                );
            }
            if let Some(folder) = &folder {
                check_text("folder", folder, 4096)?;
            }
            Ok(NotificationReport {
                user,
                id,
                sent_at,
                action: NotificationAction::Active {
                    content: NotificationContent {
                        host,
                        title,
                        body,
                        session,
                        folder,
                    },
                    lifetime,
                },
            })
        }
        RawReport::Dismissed {
            version,
            user,
            id,
            pid,
            sent_at,
            ..
        } => {
            check_common(version, &user, &id, pid)?;
            Ok(NotificationReport {
                user,
                id,
                sent_at,
                action: NotificationAction::Dismissed { pid },
            })
        }
    }
}

fn check_common(version: u32, user: &str, id: &str, pid: Option<u32>) -> Result<()> {
    ensure!(
        version == VERSION,
        "Notification version {version} is not {VERSION}"
    );
    check_text("user", user, 64)?;
    ensure!(
        is_account_name(user),
        "Notification field user is no account name"
    );
    ensure!(
        is_session_id(id),
        "Notification field id is no notification ID"
    );
    if let Some(pid) = pid {
        ensure!(pid > 0, "Notification field pid is 0");
    }
    Ok(())
}

fn check_text(name: &str, value: &str, limit: usize) -> Result<()> {
    ensure!(!value.is_empty(), "Notification field {name} is empty");
    ensure!(
        value.len() <= limit,
        "Notification field {name} is longer than {limit} bytes"
    );
    Ok(())
}
