use std::{
    fs::{self, OpenOptions},
    io::ErrorKind,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result};

use crate::{
    folder_files::create_private_folders,
    judge_slots::{JudgeSlot, take_free_slot},
    judge_state::{JudgeState, Judgment},
    side_files::{SideFile, SideFiles},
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
        match fs::read(self.judgments.path_of(id)) {
            Err(error) if error.kind() == ErrorKind::NotFound => None,
            read => Some(
                read.ok()
                    .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                    .unwrap_or(Judgment {
                        state: JudgeState::NotJudged,
                        at: 0,
                    }),
            ),
        }
    }

    pub(crate) fn judgment_file(&self, id: &str) -> SideFile {
        self.judgments.of_entry(id)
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
