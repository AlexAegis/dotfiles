use std::{
    collections::HashSet,
    ffi::OsStr,
    fs::{self, File, TryLockError},
    io::{BufReader, ErrorKind},
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, ensure};

use crate::{
    folder_files::{LEFTOVER_AGE, files_of, is_older_than, remove_if_present},
    locked_files::store_by_rename,
    process_tree::process_folder,
    session_state::{
        Change, ListedSession, SessionReport, SessionState, SessionTransition, is_session_id,
        latest_sent_at,
    },
};

/// The most sessions with a state for the owner, and in total across other
/// users.
pub const MAX_SESSIONS_OF_USER: usize = 64;

#[derive(Debug, Clone)]
pub(crate) struct SessionStore {
    folder: PathBuf,
}

struct SessionLock(File);

impl Drop for SessionLock {
    fn drop(&mut self) {
        let _ = self.0.unlock();
    }
}

#[derive(Default)]
pub(crate) struct SessionScan {
    pub(crate) listed: Vec<ListedSession>,
    pub(crate) unreadable: HashSet<String>,
}

impl SessionStore {
    pub(crate) fn in_folder(folder: PathBuf) -> Self {
        Self { folder }
    }

    pub(crate) fn folder(&self) -> &Path {
        &self.folder
    }

    fn lock(&self) -> Result<SessionLock> {
        let file = File::open(&self.folder)?;
        file.lock()?;
        Ok(SessionLock(file))
    }

    pub(crate) fn report(
        &self,
        report: &SessionReport,
        user_is_verified: bool,
        check_sender: impl FnOnce() -> Result<u64>,
    ) -> Result<Option<SessionState>> {
        let lock = self.lock()?;
        let now = check_sender()?;
        let path = self.path_of(&report.session)?;
        let before = read_session(&path)?;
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
            Change::Keep => {
                ensure!(report.activity_id.is_none(), "Session report not applied");
                return Ok(before);
            }
            Change::Remove => {
                remove_if_present(&path)
                    .with_context(|| format!("State {} not removed", path.display()))?;
                return Ok(None);
            }
            Change::Store(stored) => stored,
        };
        if before.is_none() {
            let scan = self.scan(Some(&lock))?;
            let in_bucket = scan
                .listed
                .iter()
                .filter(|listed| {
                    listed.state.user_is_verified == user_is_verified
                        && (!user_is_verified || listed.state.user == report.user)
                })
                .count();
            ensure!(
                in_bucket + scan.unreadable.len() < MAX_SESSIONS_OF_USER,
                "User has {MAX_SESSIONS_OF_USER} sessions with a state"
            );
        }
        store_by_rename(&path, &serde_json::to_vec(&stored)?)
            .with_context(|| format!("State {} not stored", path.display()))?;
        Ok(Some(stored))
    }

    pub(crate) fn sessions(&self) -> Result<SessionScan> {
        let file = File::open(&self.folder)?;
        let lock = match file.try_lock() {
            Ok(()) => Some(SessionLock(file)),
            Err(TryLockError::WouldBlock) => None,
            Err(TryLockError::Error(error)) => return Err(error.into()),
        };
        self.scan(lock.as_ref())
    }

    fn scan(&self, exclusive: Option<&SessionLock>) -> Result<SessionScan> {
        let mut scan = SessionScan::default();
        for path in files_of(&self.folder)? {
            let name = path.file_name().and_then(OsStr::to_str).unwrap_or_default();
            let session = name
                .strip_suffix(".json")
                .filter(|session| is_session_id(session));
            let Some(session) = session else {
                let is_new_temporary = name.starts_with('.')
                    && !File::open(&path).is_ok_and(|file| is_older_than(&file, LEFTOVER_AGE));
                if exclusive.is_some() && !is_new_temporary {
                    let _ = fs::remove_file(&path);
                }
                continue;
            };
            match live_session(&path) {
                Ok(Some(state)) => scan.listed.push(ListedSession {
                    session: session.to_owned(),
                    state,
                }),
                Err(_) => {
                    scan.unreadable.insert(session.to_owned());
                }
                Ok(None) if exclusive.is_some() => {
                    let _ = fs::remove_file(&path);
                }
                _ => {}
            }
        }
        scan.listed
            .sort_by(|one, other| one.session.cmp(&other.session));
        Ok(scan)
    }

    #[cfg(feature = "test-support")]
    pub(crate) fn forget(&self, session: &str, read: Option<&SessionState>) {
        if let Ok(_lock) = self.lock()
            && let Ok(path) = self.path_of(session)
            && let Ok(current) = read_session(&path)
            && current.as_ref() == read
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

fn live_session(path: &Path) -> Result<Option<SessionState>> {
    let Some(state) = read_session(path)? else {
        return Ok(None);
    };
    Ok(process_folder(state.pid).try_exists()?.then_some(state))
}

fn read_session(path: &Path) -> Result<Option<SessionState>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    match serde_json::from_reader(BufReader::new(file)) {
        Ok(state) => Ok(Some(state)),
        Err(error) if error.is_io() => Err(error.into()),
        Err(_) => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_release_the_lock_even_with_a_shared_descriptor() {
        let directory = tempfile::tempdir().unwrap();
        let store = SessionStore::in_folder(directory.path().to_owned());
        let lock = store.lock().unwrap();
        let inherited = lock.0.try_clone().unwrap();
        let other = File::open(directory.path()).unwrap();
        assert!(matches!(other.try_lock(), Err(TryLockError::WouldBlock)));
        drop(lock);
        other.try_lock().unwrap();
        drop(inherited);
    }
}
