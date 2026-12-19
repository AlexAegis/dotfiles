use std::{
    ffi::OsStr,
    fs::{self, File, OpenOptions, TryLockError},
    io::{ErrorKind, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process,
    sync::Mutex,
};

use anyhow::Result;

use crate::folder_files::{LEFTOVER_AGE, is_older_than};

pub(crate) fn store_by_rename(path: &Path, content: &[u8]) -> Result<File> {
    let _writer = writer(path)?;
    let temporary = temporary_of(path);
    let stored = store_temporary(path, &temporary, content).and_then(|file| {
        fs::rename(&temporary, path)?;
        Ok(file)
    });
    if stored.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    stored
}

pub(crate) fn store_by_link(path: &Path, content: &[u8]) -> Result<File> {
    link_if(path, content, || Ok(()))
}

pub(crate) fn link_if(
    path: &Path,
    content: &[u8],
    validate: impl FnOnce() -> Result<()>,
) -> Result<File> {
    let _writer = writer(path)?;
    let temporary = temporary_of(path);
    let stored = store_temporary(path, &temporary, content).and_then(|file| {
        validate()?;
        fs::hard_link(&temporary, path)?;
        Ok(file)
    });
    let _ = fs::remove_file(&temporary);
    stored
}

pub(crate) fn writer(path: &Path) -> Result<std::sync::MutexGuard<'static, ()>> {
    use std::hash::{BuildHasher, RandomState};
    use std::sync::LazyLock;

    static HASH: LazyLock<RandomState> = LazyLock::new(RandomState::new);
    static WRITERS: [Mutex<()>; 64] = [const { Mutex::new(()) }; 64];
    let index = usize::try_from(HASH.hash_one(path.file_name()) % 64)?;
    WRITERS[index]
        .lock()
        .map_err(|_| anyhow::anyhow!("Previous write failed"))
}

pub(crate) fn locked(path: &Path) -> Option<File> {
    let name = path.file_name().and_then(OsStr::to_str)?;
    let file = File::open(path).ok()?;
    match file.try_lock_shared() {
        Ok(()) => {
            if !name.starts_with('.') || is_older_than(&file, LEFTOVER_AGE) {
                let _ = fs::remove_file(path);
            }
            None
        }
        Err(TryLockError::WouldBlock) => Some(file),
        Err(TryLockError::Error(_)) => None,
    }
}

fn temporary_of(path: &Path) -> PathBuf {
    path.with_file_name(format!(
        "{}{}.tmp",
        temporary_prefix_of(path),
        process::id()
    ))
}

fn temporary_prefix_of(path: &Path) -> String {
    format!(
        ".{}.",
        path.file_name().unwrap_or_default().to_string_lossy()
    )
}

fn remove_old_temporaries_of(path: &Path) {
    let Some(folder) = path.parent() else {
        return;
    };
    let Ok(items) = fs::read_dir(folder) else {
        return;
    };
    let prefix = temporary_prefix_of(path);
    for item in items.flatten() {
        let is_temporary_of_path = item
            .file_name()
            .to_string_lossy()
            .strip_prefix(&prefix)
            .and_then(|rest| rest.strip_suffix(".tmp"))
            .is_some_and(|pid| !pid.is_empty() && pid.bytes().all(|byte| byte.is_ascii_digit()));
        if is_temporary_of_path
            && let Ok(file) = File::open(item.path())
            && file.try_lock_shared().is_ok()
            && is_older_than(&file, LEFTOVER_AGE)
        {
            let _ = fs::remove_file(item.path());
        }
    }
}

fn store_temporary(path: &Path, temporary: &Path, content: &[u8]) -> Result<File> {
    remove_old_temporaries_of(path);
    match fs::remove_file(temporary) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
        _ => store(temporary, content),
    }
}

fn store(path: &Path, content: &[u8]) -> Result<File> {
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?;
    file.lock()?;
    file.write_all(content)?;
    Ok(file)
}
