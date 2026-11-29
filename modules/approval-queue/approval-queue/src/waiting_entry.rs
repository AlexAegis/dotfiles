use std::{
    fs::{self, File},
    path::PathBuf,
};

use crate::side_files::SideFile;

/// The entry file of one service process. The process keeps an exclusive lock
/// on the file, so the list can tell an entry whose process died from a
/// waiting one.
#[derive(Debug)]
pub struct WaitingEntry {
    pub(crate) id: String,
    pub(crate) path: PathBuf,
    pub(crate) _answer_file: SideFile,
    pub(crate) _side_files: Vec<SideFile>,
    pub(crate) judgment_file: SideFile,
    pub(crate) _lock: File,
}

impl WaitingEntry {
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn keep_judgment(&mut self) {
        self.judgment_file.keep();
    }
}

impl Drop for WaitingEntry {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}
