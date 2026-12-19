use std::{
    collections::BTreeMap,
    fs::{self, OpenOptions},
    io::ErrorKind,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, ensure};
use command_center_api::ReadStatus;

use crate::{
    entry_id::is_id,
    folder_files::{create_private_folders, files_of},
    judge_slots::{JudgeSlot, take_free_slot},
    judge_state::{JudgeState, Judgment},
    side_files::SideFiles,
};

pub const JUDGE_SLOTS: usize = 2;
pub(crate) const KEPT_JUDGMENT_TIME: Duration = Duration::from_secs(10);

#[derive(Debug, Clone)]
pub(crate) struct JudgeStore {
    judgments: SideFiles,
    slots: PathBuf,
}

impl JudgeStore {
    pub(crate) fn in_queue_folder(root: &Path) -> Self {
        Self {
            judgments: SideFiles::in_folder(root.join("judgments")),
            slots: root.join("judge-slots"),
        }
    }

    pub(crate) fn create(&self) -> Result<()> {
        create_private_folders(&[self.judgments.folder(), &self.slots])?;
        for path in self.slot_paths() {
            OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(false)
                .mode(0o600)
                .open(&path)
                .with_context(|| format!("Judge slot {} not created", path.display()))?;
        }
        Ok(())
    }

    pub(crate) fn judgments_folder(&self) -> &Path {
        self.judgments.folder()
    }

    pub(crate) fn store(&self, id: &str, judgment: &Judgment) -> Result<()> {
        ensure!(is_id(id), "Entry ID {id:?} has another form");
        self.judgments
            .store(id, &serde_json::to_vec(judgment)?)
            .with_context(|| {
                format!(
                    "Judgment {} not stored",
                    self.judgments.path_of(id).display()
                )
            })
    }

    pub(crate) fn judgment_of(&self, id: &str) -> Option<Judgment> {
        self.read(id).0
    }

    pub(crate) fn read(&self, id: &str) -> (Option<Judgment>, ReadStatus) {
        if !is_id(id) {
            return (None, ReadStatus::Initial);
        }
        match fs::read(self.judgments.path_of(id)) {
            Err(error) if error.kind() == ErrorKind::NotFound => (None, ReadStatus::Initial),
            read => match read
                .ok()
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            {
                Some(judgment) => (Some(judgment), ReadStatus::Published),
                None => (
                    Some(Judgment {
                        state: JudgeState::NotJudged,
                        at: 0,
                    }),
                    ReadStatus::Degraded,
                ),
            },
        }
    }

    pub(crate) fn retained(&self) -> Result<BTreeMap<String, Judgment>> {
        Ok(files_of(self.judgments_folder())?
            .iter()
            .filter_map(|path| path.file_name()?.to_str())
            .filter(|id| is_id(id))
            .filter_map(|id| Some((id.to_owned(), self.judgment_of(id)?)))
            .collect())
    }

    pub(crate) fn take_slot(&self) -> Option<JudgeSlot> {
        take_free_slot(&self.slot_paths())
    }

    fn slot_paths(&self) -> Vec<PathBuf> {
        (0..JUDGE_SLOTS)
            .map(|slot| self.slots.join(slot.to_string()))
            .collect()
    }
}
