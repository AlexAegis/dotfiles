use std::{
    ffi::OsStr,
    fs::{self, File},
    io::BufReader,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};

use crate::{
    folder_files::{LEFTOVER_AGE, files_of, is_older_than, remove_if_present},
    locked_files::store_by_rename,
    process_tree::process_folder,
    session_state::{
        Change, ListedSession, SessionReport, SessionState, is_session_id, latest_sent_at,
    },
};

/// The most sessions with a state for the owner, and in total across other
/// users.
pub const MAX_SESSIONS_OF_USER: usize = 64;

#[derive(Debug, Clone)]
pub(crate) struct SessionStore {
    folder: PathBuf,
}

impl SessionStore {
    pub(crate) fn in_folder(folder: PathBuf) -> Self {
        Self { folder }
    }

    pub(crate) fn folder(&self) -> &Path {
        &self.folder
    }

    pub(crate) fn report(
        &self,
        report: &SessionReport,
        now: u64,
        user_is_verified: bool,
    ) -> Result<Option<SessionState>> {
        let path = self.path_of(&report.session)?;
        let before = read_session(&path);
        if let Some(before) = &before {
            ensure!(
                before.user == report.user && before.user_is_verified == user_is_verified,
                "Session belongs to another user"
            );
        }
        ensure!(
            report.sent_at <= latest_sent_at(now),
            "Report field sent_at is after the time of the service"
        );
        let stored = match SessionState::after(before.as_ref(), report, now, user_is_verified) {
            Change::Keep => return Ok(before),
            Change::Remove => {
                remove_if_present(&path)
                    .with_context(|| format!("State {} not removed", path.display()))?;
                return Ok(None);
            }
            Change::Store(stored) => stored,
        };
        if before.is_none() {
            let in_bucket = self
                .sessions()?
                .iter()
                .filter(|listed| {
                    listed.state.user_is_verified == user_is_verified
                        && (!user_is_verified || listed.state.user == report.user)
                })
                .count();
            ensure!(
                in_bucket < MAX_SESSIONS_OF_USER,
                "User has {MAX_SESSIONS_OF_USER} sessions with a state"
            );
        }
        store_by_rename(&path, &serde_json::to_vec(&stored)?)
            .with_context(|| format!("State {} not stored", path.display()))?;
        Ok(Some(stored))
    }

    pub(crate) fn sessions(&self) -> Result<Vec<ListedSession>> {
        let mut listed = Vec::new();
        for path in files_of(&self.folder)? {
            let name = path.file_name().and_then(OsStr::to_str).unwrap_or_default();
            let session = name
                .strip_suffix(".json")
                .filter(|session| is_session_id(session));
            let Some(session) = session else {
                let is_new_temporary = name.starts_with('.')
                    && !File::open(&path).is_ok_and(|file| is_older_than(&file, LEFTOVER_AGE));
                if !is_new_temporary {
                    let _ = fs::remove_file(&path);
                }
                continue;
            };
            match read_session(&path) {
                Some(state) if process_folder(state.pid).exists() => listed.push(ListedSession {
                    session: session.to_owned(),
                    state,
                }),
                read => self.forget(session, read.as_ref()),
            }
        }
        listed.sort_by(|one, other| one.session.cmp(&other.session));
        Ok(listed)
    }

    pub(crate) fn forget(&self, session: &str, read: Option<&SessionState>) {
        if let Ok(path) = self.path_of(session)
            && read_session(&path).as_ref() == read
        {
            let _ = fs::remove_file(&path);
        }
    }

    fn path_of(&self, session: &str) -> Result<PathBuf> {
        ensure!(
            is_session_id(session),
            "Session ID {session:?} has another form"
        );
        Ok(self.folder.join(format!("{session}.json")))
    }
}

fn read_session(path: &Path) -> Option<SessionState> {
    serde_json::from_reader(BufReader::new(File::open(path).ok()?)).ok()
}
