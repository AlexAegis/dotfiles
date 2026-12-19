use std::{
    ffi::OsStr,
    fs::{self, DirBuilder, File},
    io::{self, ErrorKind},
    os::unix::fs::DirBuilderExt,
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result};

use crate::entry_id::{file_name_of, id_in_file_name};

pub(crate) const LEFTOVER_AGE: Duration = Duration::from_secs(60);

pub(crate) fn create_private_folders(folders: &[&Path]) -> Result<()> {
    for folder in folders {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(folder)
            .with_context(|| format!("Folder {} not created", folder.display()))?;
    }
    Ok(())
}

pub(crate) fn files_of(folder: &Path) -> Result<Vec<PathBuf>> {
    fs::read_dir(folder)
        .with_context(|| format!("Folder {} unreadable", folder.display()))?
        .map(|item| Ok(item?.path()))
        .collect()
}

pub(crate) fn remove_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
        _ => Ok(()),
    }
}

pub(crate) fn is_older_than(file: &File, age: Duration) -> bool {
    file.metadata()
        .and_then(|metadata| metadata.modified())
        .ok()
        .and_then(|modified| modified.elapsed().ok())
        .is_some_and(|elapsed| elapsed > age)
}

pub(crate) fn remove_leftovers(
    folders: &[(&Path, Duration)],
    entries: &Path,
    decisions: &Path,
) -> Result<()> {
    let mut paths = Vec::new();
    for (folder, kept_for) in folders {
        paths.extend(files_of(folder)?.into_iter().map(|path| (path, *kept_for)));
    }
    for (path, kept_for) in paths {
        let name = path.file_name().and_then(OsStr::to_str).unwrap_or_default();
        let id = id_in_file_name(name).unwrap_or(name);
        let is_leftover = if name.starts_with('.') {
            File::open(&path).is_ok_and(|file| {
                file.try_lock_shared().is_ok() && is_older_than(&file, LEFTOVER_AGE)
            })
        } else {
            !entries.join(file_name_of(id)).try_exists()?
                && !decisions.join(id).try_exists()?
                && (kept_for.is_zero()
                    || File::open(&path).is_ok_and(|file| is_older_than(&file, kept_for)))
        };
        if is_leftover {
            fs::metadata(entries)?;
            fs::metadata(decisions)?;
            let _ = fs::remove_file(&path);
        }
    }
    Ok(())
}
