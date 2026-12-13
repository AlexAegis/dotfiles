use std::{
    ffi::OsStr,
    fs::{self, File, OpenOptions, TryLockError},
    io::BufReader,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};

use crate::{
    folder_files::{LEFTOVER_AGE, create_private_folders, files_of, is_older_than},
    locked_files::store_by_rename,
    notification::{
        ListedNotification, LocalDismissRefusal, NotificationChange, NotificationOutcome,
        NotificationReport, NotificationStatus, StoredNotification,
    },
    process_tree::process_folder,
    request::{VERSION, is_account_name},
    session_state::{is_session_id, latest_sent_at},
};

/// The most active notifications for the owner, and in total across other users.
pub const MAX_ACTIVE_NOTIFICATIONS: usize = 64;
/// The most dismissed tombstones kept per bucket (owner vs other users).
pub const MAX_TOMBSTONES: usize = 256;

#[derive(Debug, Clone)]
pub(crate) struct NotificationStore {
    folder: PathBuf,
    lock_path: PathBuf,
}

impl NotificationStore {
    pub(crate) fn in_queue_folder(root: &Path) -> Self {
        Self {
            folder: root.join("notifications"),
            lock_path: root.join("notifications.lock"),
        }
    }

    pub(crate) fn create(&self) -> Result<()> {
        create_private_folders(&[&self.folder])?;
        open_lock_file(&self.lock_path)?;
        Ok(())
    }

    pub(crate) fn report(
        &self,
        report: &NotificationReport,
        now_millis: u64,
        user_is_verified: bool,
    ) -> Result<NotificationOutcome> {
        let now = now_millis / 1000;
        ensure!(
            is_account_name(&report.user) && report.user.len() <= 64,
            "Notification field user is no account name"
        );
        ensure!(
            is_session_id(&report.id),
            "Notification field id is no notification ID"
        );
        ensure!(
            report.sent_at <= latest_sent_at(now),
            "Report field sent_at is after the time of the service"
        );
        let _lock = self.lock_exclusive()?;
        let key = storage_key(&report.user, &report.id, user_is_verified);
        let path = self.path_of_key(&key);
        let before = read_live_or_clean(&path, &report.user, user_is_verified, now);
        let next = match StoredNotification::after_report(
            before.as_ref(),
            report,
            now_millis,
            user_is_verified,
        ) {
            NotificationChange::Keep => return Ok(NotificationOutcome::Kept),
            NotificationChange::Store(stored) => *stored,
        };
        let enters_active =
            !before.as_ref().is_some_and(StoredNotification::is_active) && next.is_active();
        let enters_tombstone =
            before.as_ref().is_none_or(StoredNotification::is_active) && !next.is_active();
        if enters_active {
            let counts = self.prune_and_count_bucket(user_is_verified, now)?;
            ensure!(
                counts.active < MAX_ACTIVE_NOTIFICATIONS,
                "User has {MAX_ACTIVE_NOTIFICATIONS} active notifications"
            );
        }
        if enters_tombstone {
            self.evict_tombstones_for_new(user_is_verified, now)?;
        }
        store_by_rename(&path, &serde_json::to_vec(&next)?)
            .with_context(|| format!("Notification {} not stored", path.display()))?;
        Ok(NotificationOutcome::of(&next))
    }

    pub(crate) fn dismiss_local(
        &self,
        key: &str,
        expected_incident_sent_at: u64,
        now: u64,
    ) -> Result<bool> {
        let Some((is_verified, expected_user, _)) = parse_storage_key(key) else {
            bail!("Notification key {key:?} has another form");
        };
        let _lock = self.lock_exclusive()?;
        let path = self.path_of_key(key);
        let Some(existing) = read_stored(&path) else {
            let _ = fs::remove_file(&path);
            return Ok(false);
        };
        if !is_valid_record(&existing, is_verified, expected_user, now) {
            let _ = fs::remove_file(&path);
            return Ok(false);
        }
        let next = match existing.after_local_dismiss(expected_incident_sent_at, now) {
            Ok(Some(stored)) => stored,
            Ok(None) => return Ok(false),
            Err(LocalDismissRefusal::IncidentChanged) => {
                bail!("No dismissal: a newer notification replaced it")
            }
        };
        self.evict_tombstones_for_new(is_verified, now)?;
        store_by_rename(&path, &serde_json::to_vec(&next)?)
            .with_context(|| format!("Notification {} not stored", path.display()))?;
        Ok(true)
    }

    pub(crate) fn active(&self, now: u64) -> Result<Vec<ListedNotification>> {
        let mut listed = Vec::new();
        for path in files_of(&self.folder)? {
            let name = path.file_name().and_then(OsStr::to_str).unwrap_or_default();
            let Some(key) = name.strip_suffix(".json") else {
                continue;
            };
            let Some((is_verified, expected_user, id)) = parse_storage_key(key) else {
                continue;
            };
            let Some(stored) = read_stored(&path) else {
                continue;
            };
            if !is_valid_record(&stored, is_verified, expected_user, now) {
                continue;
            }
            if let Some(notification) = stored.to_active() {
                listed.push(ListedNotification {
                    key: key.to_owned(),
                    id: id.to_owned(),
                    notification,
                });
            }
        }
        listed.sort_by(|one, other| {
            one.notification
                .created_at_millis
                .cmp(&other.notification.created_at_millis)
                .then_with(|| one.key.cmp(&other.key))
        });
        Ok(listed)
    }

    pub(crate) fn prune(&self, now: u64) -> Result<()> {
        let Some(_lock) = self.try_lock_exclusive()? else {
            return Ok(());
        };
        for path in files_of(&self.folder)? {
            let name = path.file_name().and_then(OsStr::to_str).unwrap_or_default();
            if name.starts_with('.') {
                if File::open(&path).is_ok_and(|file| is_older_than(&file, LEFTOVER_AGE)) {
                    let _ = fs::remove_file(&path);
                }
                continue;
            }
            let valid = name
                .strip_suffix(".json")
                .and_then(parse_storage_key)
                .and_then(|(is_verified, expected_user, _)| {
                    let stored = read_stored(&path)?;
                    is_valid_record(&stored, is_verified, expected_user, now).then_some(())
                });
            if valid.is_none() {
                let _ = fs::remove_file(&path);
            }
        }
        Ok(())
    }

    fn prune_and_count_bucket(&self, is_verified_bucket: bool, now: u64) -> Result<BucketCounts> {
        let mut active = 0;
        let mut tombstones = Vec::new();
        for path in files_of(&self.folder)? {
            let name = path.file_name().and_then(OsStr::to_str).unwrap_or_default();
            let Some((is_verified, expected_user, _)) =
                name.strip_suffix(".json").and_then(parse_storage_key)
            else {
                continue;
            };
            if is_verified != is_verified_bucket {
                continue;
            }
            let Some(stored) = read_stored(&path) else {
                let _ = fs::remove_file(&path);
                continue;
            };
            if !is_valid_record(&stored, is_verified, expected_user, now) {
                let _ = fs::remove_file(&path);
                continue;
            }
            match stored.status {
                NotificationStatus::Active { .. } => active += 1,
                NotificationStatus::DismissedRemotely { dismissed_at } => {
                    tombstones.push((0u8, dismissed_at, path));
                }
                NotificationStatus::DismissedLocally { dismissed_at, .. } => {
                    tombstones.push((1u8, dismissed_at, path));
                }
            }
        }
        Ok(BucketCounts { active, tombstones })
    }

    fn evict_tombstones_for_new(&self, is_verified_bucket: bool, now: u64) -> Result<()> {
        let mut counts = self.prune_and_count_bucket(is_verified_bucket, now)?;
        let excess = (counts.tombstones.len() + 1).saturating_sub(MAX_TOMBSTONES);
        if excess == 0 {
            return Ok(());
        }
        counts.tombstones.sort_by(|one, other| {
            one.0
                .cmp(&other.0)
                .then_with(|| one.1.cmp(&other.1))
                .then_with(|| one.2.cmp(&other.2))
        });
        for (_, _, path) in counts.tombstones.into_iter().take(excess) {
            let _ = fs::remove_file(path);
        }
        Ok(())
    }

    fn lock_exclusive(&self) -> Result<File> {
        let file = open_lock_file(&self.lock_path)?;
        file.lock()
            .with_context(|| format!("Lock {} not acquired", self.lock_path.display()))?;
        Ok(file)
    }

    fn try_lock_exclusive(&self) -> Result<Option<File>> {
        let file = open_lock_file(&self.lock_path)?;
        match file.try_lock() {
            Ok(()) => Ok(Some(file)),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error)
                .with_context(|| format!("Lock {} not acquired", self.lock_path.display())),
        }
    }

    fn path_of_key(&self, key: &str) -> PathBuf {
        self.folder.join(format!("{key}.json"))
    }
}

struct BucketCounts {
    active: usize,
    tombstones: Vec<(u8, u64, PathBuf)>,
}

pub(crate) fn storage_key(user: &str, id: &str, user_is_verified: bool) -> String {
    if user_is_verified {
        format!("own.{id}")
    } else {
        format!("other.{user}.{id}")
    }
}

pub(crate) fn parse_storage_key(key: &str) -> Option<(bool, Option<&str>, &str)> {
    if let Some(id) = key.strip_prefix("own.") {
        return is_session_id(id).then_some((true, None, id));
    }
    let rest = key.strip_prefix("other.")?;
    let (user, id) = rest.split_once('.')?;
    (is_account_name(user) && user.len() <= 64 && is_session_id(id)).then_some((
        false,
        Some(user),
        id,
    ))
}

fn open_lock_file(path: &Path) -> Result<File> {
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .open(path)
        .with_context(|| format!("Lock {} not opened", path.display()))
}

fn is_valid_record(
    stored: &StoredNotification,
    is_verified: bool,
    expected_user: Option<&str>,
    now: u64,
) -> bool {
    stored.version == VERSION
        && stored.user_is_verified == is_verified
        && expected_user.is_none_or(|user| stored.user == user)
        && !stored.is_expired(now, pid_alive)
}

fn read_live_or_clean(
    path: &Path,
    user: &str,
    user_is_verified: bool,
    now: u64,
) -> Option<StoredNotification> {
    let Some(stored) = read_stored(path) else {
        let _ = fs::remove_file(path);
        return None;
    };
    if !is_valid_record(&stored, user_is_verified, Some(user), now) {
        let _ = fs::remove_file(path);
        return None;
    }
    Some(stored)
}

fn read_stored(path: &Path) -> Option<StoredNotification> {
    serde_json::from_reader(BufReader::new(File::open(path).ok()?)).ok()
}

fn pid_alive(pid: u32) -> bool {
    process_folder(pid).exists()
}
