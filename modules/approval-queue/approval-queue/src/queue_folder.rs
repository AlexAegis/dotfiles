use std::{
    collections::BTreeMap,
    error::Error,
    ffi::OsStr,
    fmt::{self, Display, Formatter},
    fs::{self, File},
    io::{self, BufReader, ErrorKind},
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result, ensure};

use crate::{
    answer::Answer,
    entry::Entry,
    entry_id::{file_name_of, id_in_file_name, is_id, new_id},
    folder_files::{self, create_private_folders, files_of},
    judge_slots::JudgeSlot,
    judge_state::Judgment,
    judge_store::{JudgeStore, KEPT_JUDGMENT_TIME},
    listed_entry::ListedEntry,
    locked_files::{locked, store_by_link, store_by_rename},
    notification::{
        ListedNotification, NotificationOutcome, NotificationReport, store::NotificationStore,
    },
    open_list::OpenList,
    request::check_title,
    session_groups::SessionGroups,
    session_state::{ListedSession, SessionReport, SessionState},
    session_store::SessionStore,
    side_files::{SideFile, SideFiles},
    waiting_entry::WaitingEntry,
};
pub use crate::{
    notification::store::{MAX_ACTIVE_NOTIFICATIONS, MAX_TOMBSTONES},
    session_store::MAX_SESSIONS_OF_USER,
};

/// The folders through which the service processes and the lists share the
/// waiting prompts, active notifications and reported sessions: one file for
/// each entry, answer, later title, open list, notification and session.
#[derive(Debug, Clone)]
pub struct QueueFolder {
    entries: PathBuf,
    answers: PathBuf,
    titles: SideFiles,
    title_calls: SideFiles,
    risks_of_older_services: PathBuf,
    lists: PathBuf,
    session_store: SessionStore,
    judge_store: JudgeStore,
    notification_store: NotificationStore,
    mute: PathBuf,
    sound_socket: PathBuf,
}

const TITLE_CALL_PENDING: &str = "pending";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnswerExists;

impl Display for AnswerExists {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> fmt::Result {
        formatter.write_str("Prompt has its answer")
    }
}

impl Error for AnswerExists {}

impl QueueFolder {
    /// The queue of a user, in the runtime folder of that user.
    #[must_use]
    pub fn in_runtime_folder(runtime_folder: &Path) -> Self {
        let root = runtime_folder.join("approval-queue");
        Self {
            entries: root.join("entries"),
            answers: root.join("answers"),
            titles: SideFiles::in_folder(root.join("titles")),
            title_calls: SideFiles::in_folder(root.join("title-calls")),
            risks_of_older_services: root.join("risks"),
            lists: root.join("lists"),
            session_store: SessionStore::in_folder(root.join("sessions")),
            judge_store: JudgeStore::in_queue_folder(&root),
            notification_store: NotificationStore::in_queue_folder(&root),
            mute: root.join("pings-muted-until"),
            sound_socket: root.join("sounds.socket"),
        }
    }

    /// Creates the folders, for their owner only.
    pub fn create(&self) -> Result<()> {
        create_private_folders(&[
            &self.entries,
            &self.answers,
            self.titles.folder(),
            self.title_calls.folder(),
            &self.lists,
            self.session_store.folder(),
        ])?;
        self.judge_store.create()?;
        self.notification_store.create()
    }

    /// Stores the entry of the calling service process. The entry leaves the
    /// queue when the returned value drops, or when the process ends.
    pub fn add(&self, entry: &Entry) -> Result<WaitingEntry> {
        let id = new_id()?;
        let path = self.entry_path(&id);
        let lock = store_by_rename(&path, &serde_json::to_vec(entry)?)
            .with_context(|| format!("Entry {} not stored", path.display()))?;
        Ok(WaitingEntry {
            _answer_file: SideFile::at(self.answer_path(&id)),
            _side_files: vec![self.titles.of_entry(&id), self.title_calls.of_entry(&id)],
            judgment_file: self.judge_store.judgment_file(&id),
            id,
            path,
            _lock: lock,
        })
    }

    /// Marks a list as open until the returned value drops, or until the
    /// process of the list ends.
    pub fn open_list(&self) -> Result<OpenList> {
        let id = new_id()?;
        let path = self.lists.join(&id);
        let lock = store_by_rename(&path, &[])
            .with_context(|| format!("Mark {} of the list not stored", path.display()))?;
        Ok(OpenList { path, _lock: lock })
    }

    /// True while a list is open. Removes the mark of each list whose process
    /// ended without removing it.
    pub fn has_open_list(&self) -> Result<bool> {
        Ok(files_of(&self.lists)?
            .iter()
            .filter_map(|path| locked(path))
            .count()
            > 0)
    }

    /// Waiting entries, oldest first. Removes entries of stopped services.
    pub fn waiting(&self) -> Result<Vec<ListedEntry>> {
        let mut listed = Vec::new();
        for path in files_of(&self.entries)? {
            let Some(file) = locked(&path) else {
                continue;
            };
            let id = entry_id(&path);
            let entry: serde_json::Result<Entry> = serde_json::from_reader(BufReader::new(&file));
            if let (Some(id), Ok(mut entry)) = (id, entry) {
                if let Some(title) = self.later_title(id) {
                    entry.title = Some(title);
                }
                entry.title_pending =
                    self.title_calls.read(id).as_deref() == Some(TITLE_CALL_PENDING);
                if let Some(judgment) = self.judge_store.judgment_of(id) {
                    entry.judge = Some(judgment);
                }
                listed.push(ListedEntry {
                    id: id.to_owned(),
                    entry,
                });
            }
        }
        listed.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(listed)
    }

    /// Waiting IDs, oldest first. Skips entry content and removes entries of stopped services.
    pub fn waiting_ids(&self) -> Result<Vec<String>> {
        let mut ids: Vec<String> = files_of(&self.entries)?
            .iter()
            .filter(|path| locked(path).is_some())
            .filter_map(|path| entry_id(path).map(str::to_owned))
            .collect();
        ids.sort();
        Ok(ids)
    }

    /// The tool of a waiting entry. Keeps no other field. `None` when the
    /// entry left or has another form.
    #[must_use]
    pub fn tool_of(&self, id: &str) -> Option<String> {
        #[derive(serde::Deserialize)]
        struct Tool {
            tool: String,
        }
        if !is_id(id) {
            return None;
        }
        let file = File::open(self.entry_path(id)).ok()?;
        let entry: Tool = serde_json::from_reader(BufReader::new(file)).ok()?;
        Some(entry.tool)
    }

    #[must_use]
    pub fn sound_socket(&self) -> &Path {
        &self.sound_socket
    }

    /// Mutes the pings until the time. A later call replaces the time.
    pub fn mute_pings_until(&self, until: SystemTime) -> Result<()> {
        let seconds = until
            .duration_since(UNIX_EPOCH)
            .context("Time is before 1970")?
            .as_secs();
        store_by_rename(&self.mute, seconds.to_string().as_bytes())
            .with_context(|| format!("Mute {} not stored", self.mute.display()))?;
        Ok(())
    }

    pub fn unmute_pings(&self) -> Result<()> {
        folder_files::remove_if_present(&self.mute)
            .with_context(|| format!("Mute {} not removed", self.mute.display()))
    }

    /// The time until which the pings are muted. `None` without a mute, and
    /// for a stored time that is not a count of seconds.
    #[must_use]
    pub fn pings_muted_until(&self) -> Option<SystemTime> {
        let seconds = fs::read_to_string(&self.mute).ok()?.trim().parse().ok()?;
        UNIX_EPOCH.checked_add(Duration::from_secs(seconds))
    }

    /// Stores a later title of the waiting entry, in place of an earlier
    /// one. The lists show it in place of the title of the request.
    pub fn set_title(&self, id: &str, title: &str) -> Result<()> {
        ensure!(is_id(id), "Entry ID {id:?} has another form");
        check_title(title)?;
        self.titles
            .store(id, title.as_bytes())
            .with_context(|| format!("Title {} not stored", self.titles.path_of(id).display()))
    }

    pub fn set_title_pending(&self, id: &str, is_pending: bool) -> Result<()> {
        ensure!(is_id(id), "Entry ID {id:?} has another form");
        let path = self.title_calls.path_of(id);
        if is_pending {
            return self
                .title_calls
                .store(id, TITLE_CALL_PENDING.as_bytes())
                .with_context(|| format!("Title call {} not stored", path.display()));
        }
        self.title_calls
            .remove(id)
            .with_context(|| format!("Title call {} not removed", path.display()))
    }

    pub fn set_judgment(&self, id: &str, judgment: &Judgment) -> Result<()> {
        self.judge_store.store(id, judgment)
    }

    #[must_use]
    pub fn judgment_of(&self, id: &str) -> Option<Judgment> {
        self.judge_store.judgment_of(id)
    }

    pub(crate) fn judge_approvals(&self) -> Result<BTreeMap<String, bool>> {
        self.judge_store.approvals()
    }

    #[must_use]
    pub fn take_judge_slot(&self) -> Option<JudgeSlot> {
        self.judge_store.take_slot()
    }

    /// The later title of the entry, when its service process stored one
    /// that is a title.
    fn later_title(&self, id: &str) -> Option<String> {
        let title = self.titles.read(id)?;
        check_title(&title).ok()?;
        Some(title)
    }

    pub fn report_session(
        &self,
        report: &SessionReport,
        now: u64,
        user_is_verified: bool,
    ) -> Result<Option<SessionState>> {
        self.report_from_sender(report, user_is_verified, || Ok(now))
    }

    pub(crate) fn report_from_sender(
        &self,
        report: &SessionReport,
        user_is_verified: bool,
        check_sender: impl FnOnce() -> Result<u64>,
    ) -> Result<Option<SessionState>> {
        self.session_store
            .report(report, user_is_verified, check_sender)
    }

    /// One row per live session, with `OpenCode` reports grouped by root and user.
    pub fn sessions(&self) -> Result<Vec<ListedSession>> {
        self.session_rows(&mut SessionGroups::default())
    }

    pub(crate) fn session_rows(&self, groups: &mut SessionGroups) -> Result<Vec<ListedSession>> {
        Ok(groups.refresh(self.session_store.sessions()?))
    }

    /// Removes the state file only if no report changed it after the read.
    pub fn forget_session(&self, session: &str, read: Option<&SessionState>) {
        self.session_store.forget(session, read);
    }

    pub fn report_notification(
        &self,
        report: &NotificationReport,
        now_millis: u64,
        user_is_verified: bool,
    ) -> Result<NotificationOutcome> {
        self.notification_store
            .report(report, now_millis, user_is_verified)
    }

    pub fn dismiss_notification(
        &self,
        key: &str,
        expected_incident_sent_at: u64,
        now: u64,
    ) -> Result<bool> {
        self.notification_store
            .dismiss_local(key, expected_incident_sent_at, now)
    }

    /// The live active notifications, oldest first.
    pub fn notifications(&self, now: u64) -> Result<Vec<ListedNotification>> {
        self.notification_store.active(now)
    }

    /// Removes expired, corrupt and stale temporary files from the
    /// notification store without blocking when a writer holds the lock.
    pub fn prune_notifications(&self, now: u64) -> Result<()> {
        self.notification_store.prune(now)
    }

    /// Stores the first answer for the service process of the entry.
    pub fn answer(&self, id: &str, answer: &Answer) -> Result<()> {
        ensure!(is_id(id), "Entry ID {id:?} has another form");
        answer.check()?;
        self.check_answer(id, answer)?;
        let path = self.answer_path(id);
        match store_by_link(&path, &serde_json::to_vec(answer)?) {
            Err(error)
                if error
                    .downcast_ref::<io::Error>()
                    .is_some_and(|error| error.kind() == ErrorKind::AlreadyExists) =>
            {
                Err(AnswerExists.into())
            }
            stored => stored.with_context(|| format!("Answer {} not stored", path.display())),
        }
    }

    fn check_answer(&self, id: &str, answer: &Answer) -> Result<()> {
        let file = match File::open(self.entry_path(id)) {
            Ok(file) => file,
            Err(e) if e.kind() == ErrorKind::NotFound => anyhow::bail!("Prompt left the queue"),
            Err(e) => return Err(e).context("Cannot open prompt"),
        };
        answer.check_for(&serde_json::from_reader(BufReader::new(file))?)
    }

    /// The answer file prevents a second answer until the entry leaves the queue.
    pub fn answer_for(&self, id: &str) -> Result<Option<Answer>> {
        let path = self.answer_path(id);
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => {
                return Err(error).with_context(|| format!("Answer {} unreadable", path.display()));
            }
        };
        let answer: Answer = serde_json::from_str(&text).context("Answer has another form")?;
        answer.check()?;
        self.check_answer(id, &answer)?;
        Ok(Some(answer))
    }

    pub fn remove_leftovers(&self) -> Result<()> {
        let mut folders = vec![
            (self.answers.as_path(), Duration::ZERO),
            (self.titles.folder(), Duration::ZERO),
            (self.title_calls.folder(), Duration::ZERO),
            (self.judge_store.judgments_folder(), KEPT_JUDGMENT_TIME),
        ];
        if self.risks_of_older_services.is_dir() {
            folders.push((&self.risks_of_older_services, Duration::ZERO));
        }
        folder_files::remove_leftovers(&folders, &self.entries)
    }

    fn entry_path(&self, id: &str) -> PathBuf {
        self.entries.join(file_name_of(id))
    }

    fn answer_path(&self, id: &str) -> PathBuf {
        self.answers.join(file_name_of(id))
    }
}

fn entry_id(path: &Path) -> Option<&str> {
    path.file_name()
        .and_then(OsStr::to_str)
        .and_then(id_in_file_name)
}

/// The minutes that a mute until `until` still lasts at `now`, a part of a
/// minute as a whole one. `None` when the mute is over.
#[must_use]
pub fn muted_minutes(until: SystemTime, now: SystemTime) -> Option<u64> {
    let left = until
        .duration_since(now)
        .ok()
        .filter(|left| !left.is_zero())?;
    Some(u64::try_from(left.as_millis().div_ceil(60_000)).unwrap_or(u64::MAX))
}
