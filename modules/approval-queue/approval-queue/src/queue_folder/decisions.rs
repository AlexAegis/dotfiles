use std::{
    fs::{self, File, TryLockError},
    io::{self, BufReader, ErrorKind},
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
    time::SystemTime,
};

use anyhow::{Context, Result, ensure};

use super::{AnswerExists, QueueFolder, entry_id};
use crate::{
    answer::Answer,
    entry::Entry,
    entry_id::{is_id, is_legacy_id, new_decision_id},
    folder_files::{files_of, remove_if_present},
    locked_files::{link_if, locked, store_by_link},
};

/// One service's exclusive entry lock. Dropping it retires the prompt
/// under the same decision lock that serializes answers.
#[derive(Debug)]
pub struct WaitingEntry {
    id: String,
    files: EntryFiles,
    retain_judgment: bool,
    lifetime: File,
}

impl WaitingEntry {
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn keep_judgment(&mut self) {
        self.retain_judgment = true;
    }
}

impl Drop for WaitingEntry {
    fn drop(&mut self) {
        if let Ok(Some(_decision)) = acquire(&self.files.decision)
            && same_file(&self.lifetime, &self.files.entry).unwrap_or(false)
        {
            let _ = self.files.retire(self.retain_judgment);
        }
    }
}

#[derive(Debug)]
struct EntryFiles {
    entry: PathBuf,
    decision: PathBuf,
    answer: PathBuf,
    title: PathBuf,
    title_call: PathBuf,
    judgment: PathBuf,
}

impl EntryFiles {
    fn retire(&self, retain_judgment: bool) -> io::Result<()> {
        remove_if_present(&self.entry)?;
        let mut first_error = None;
        let mut note = |result: io::Result<()>| {
            if let Err(error) = result
                && first_error.is_none()
            {
                first_error = Some(error);
            }
        };
        let answer_removed = remove_if_present(&self.answer);
        let can_unlock = answer_removed.is_ok();
        note(answer_removed);
        note(if retain_judgment {
            open_if_present(&self.judgment)
                .and_then(|file| file.map_or(Ok(()), |file| file.set_modified(SystemTime::now())))
        } else {
            remove_if_present(&self.judgment)
        });
        note(remove_if_present(&self.title));
        note(remove_if_present(&self.title_call));
        if can_unlock {
            note(remove_if_present(&self.decision));
        }
        first_error.map_or(Ok(()), Err)
    }
}

fn same_file(file: &File, path: &Path) -> io::Result<bool> {
    let held = file.metadata()?;
    let named = fs::symlink_metadata(path)?;
    Ok(held.dev() == named.dev() && held.ino() == named.ino())
}

fn open_if_present(path: &Path) -> io::Result<Option<File>> {
    match File::open(path) {
        Ok(file) => Ok(Some(file)),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn is_live(entry: &File) -> io::Result<bool> {
    match entry.try_lock_shared() {
        Err(TryLockError::WouldBlock) => Ok(true),
        Ok(()) => Ok(false),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

fn acquire(path: &Path) -> Result<Option<File>> {
    acquire_with(path, File::lock)
}

fn acquire_if_free(path: &Path) -> Result<Option<File>> {
    acquire_with(path, |file| Ok(file.try_lock()?))
}

fn acquire_with(path: &Path, lock: impl FnOnce(&File) -> io::Result<()>) -> Result<Option<File>> {
    let Some(file) = open_if_present(path)? else {
        return Ok(None);
    };
    lock(&file)?;
    ensure!(
        same_file(&file, path).unwrap_or(false),
        "Prompt left the queue"
    );
    Ok(Some(file))
}

impl QueueFolder {
    fn entry_files(&self, id: &str) -> EntryFiles {
        EntryFiles {
            entry: self.entry_path(id),
            decision: self.decisions.join(id),
            answer: self.answer_path(id),
            title: self.titles.path_of(id),
            title_call: self.title_calls.path_of(id),
            judgment: self.judge_store.judgments_folder().join(id),
        }
    }

    pub fn add(&self, entry: &Entry) -> Result<WaitingEntry> {
        let id = new_decision_id()?;
        let data = serde_json::to_vec(entry)?;
        let files = self.entry_files(&id);
        let _admission = store_by_link(&files.decision, &[])?;
        let published = store_by_link(&files.entry, &data);
        if published.is_err() {
            let _ = fs::remove_file(&files.decision);
        }
        Ok(WaitingEntry {
            lifetime: published
                .with_context(|| format!("Entry {} not stored", files.entry.display()))?,
            files,
            retain_judgment: false,
            id,
        })
    }

    pub(super) fn lock_live(&self, id: &str) -> Result<(File, File)> {
        ensure!(is_id(id), "Entry ID {id:?} has another form");
        let lock = acquire(&self.decisions.join(id))?.context("Prompt left the queue")?;
        let entry = open_if_present(&self.entry_path(id))
            .context("Cannot open prompt")?
            .context("Prompt left the queue")?;
        ensure!(is_live(&entry)?, "Prompt left the queue");
        Ok((lock, entry))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn answer(&self, id: &str, answer: &Answer) -> Result<()> {
        self.decide(id, |_| Ok(answer.clone()), |_| Ok(()))
    }

    pub(crate) fn decide(
        &self,
        id: &str,
        choose: impl FnOnce(&Entry) -> Result<Answer>,
        validate: impl FnOnce(&Entry) -> Result<()>,
    ) -> Result<()> {
        let (decision, file) = self.lock_live(id)?;
        let entry: Entry = serde_json::from_reader(BufReader::new(&file))?;
        let answer = choose(&entry)?;
        answer.check()?;
        answer.check_for(&entry)?;
        let path = self.answer_path(id);
        let data = serde_json::to_vec(&answer)?;
        let stored = link_if(&path, &data, || {
            let current: Entry = serde_json::from_slice(&fs::read(self.entry_path(id))?)?;
            ensure!(current == entry, "Prompt changed");
            validate(&current)?;
            ensure!(
                same_file(&decision, &self.decisions.join(id))?
                    && same_file(&file, &self.entry_path(id))?
                    && is_live(&file)?,
                "Prompt left the queue"
            );
            Ok(())
        });
        match stored {
            Err(error)
                if error
                    .downcast_ref::<io::Error>()
                    .is_some_and(|error| error.kind() == ErrorKind::AlreadyExists) =>
            {
                Err(AnswerExists.into())
            }
            stored => stored
                .map(drop)
                .with_context(|| format!("Answer {} not stored", path.display())),
        }
    }

    pub(super) fn live_entry(&self, path: &Path) -> Result<Option<File>> {
        let Some(id) = entry_id(path) else {
            if path
                .file_name()
                .is_some_and(|name| name.as_encoded_bytes().starts_with(b"."))
            {
                let _ = locked(path);
            }
            return Ok(None);
        };
        let Some(file) = open_if_present(path)? else {
            return Ok(None);
        };
        if is_live(&file)? {
            return Ok(Some(file));
        }
        if let Ok(decision) = acquire_if_free(&self.decisions.join(id))
            && same_file(&file, path).unwrap_or(false)
            && !is_live(&file)?
        {
            if decision.is_some() {
                self.entry_files(id).retire(true)?;
            } else if is_legacy_id(id) {
                remove_if_present(path)?;
            }
        }
        Ok(None)
    }

    pub(super) fn collect_decisions(&self) -> Result<()> {
        let mut first_error = None;
        for path in files_of(&self.decisions)? {
            let Some(id) = path
                .file_name()
                .and_then(|name| name.to_str())
                .filter(|id| is_id(id))
            else {
                let _ = locked(&path);
                continue;
            };
            let result: Result<()> = (|| {
                if let Ok(Some(_decision)) = acquire_if_free(&path) {
                    let entry = open_if_present(&self.entry_path(id))?;
                    match entry {
                        Some(file) if is_live(&file)? => return Ok(()),
                        None => {
                            fs::metadata(&self.entries)?;
                        }
                        Some(_) => {}
                    }
                    self.entry_files(id).retire(true)?;
                }
                Ok(())
            })();
            if let Err(error) = result
                && first_error.is_none()
            {
                first_error = Some(error);
            }
        }
        first_error.map_or(Ok(()), Err)
    }
}

#[cfg(test)]
mod tests;
