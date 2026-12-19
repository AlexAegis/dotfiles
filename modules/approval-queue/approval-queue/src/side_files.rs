use std::{
    fs, io,
    path::{Path, PathBuf},
};

use anyhow::Result;

use crate::{folder_files::remove_if_present, locked_files::store_by_rename};

#[derive(Debug, Clone)]
pub(crate) struct SideFiles {
    folder: PathBuf,
}

impl SideFiles {
    pub(crate) fn in_folder(folder: PathBuf) -> Self {
        Self { folder }
    }

    pub(crate) fn folder(&self) -> &Path {
        &self.folder
    }

    pub(crate) fn path_of(&self, id: &str) -> PathBuf {
        self.folder.join(id)
    }

    pub(crate) fn store(&self, id: &str, content: &[u8]) -> Result<()> {
        store_by_rename(&self.path_of(id), content)?;
        Ok(())
    }

    pub(crate) fn remove(&self, id: &str) -> io::Result<()> {
        remove_if_present(&self.path_of(id))
    }

    pub(crate) fn read(&self, id: &str) -> Option<String> {
        fs::read_to_string(self.path_of(id)).ok()
    }
}
