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

    pub(crate) fn of_entry(&self, id: &str) -> SideFile {
        SideFile::at(self.path_of(id))
    }
}

#[derive(Debug)]
pub(crate) struct SideFile(Option<PathBuf>);

impl SideFile {
    pub(crate) fn at(path: PathBuf) -> Self {
        Self(Some(path))
    }

    pub(crate) fn keep(&mut self) {
        self.0 = None;
    }
}

impl Drop for SideFile {
    fn drop(&mut self) {
        if let Some(path) = &self.0 {
            let _ = fs::remove_file(path);
        }
    }
}
