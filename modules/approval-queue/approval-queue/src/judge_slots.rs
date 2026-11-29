use std::{fs::File, path::PathBuf};

#[derive(Debug)]
pub struct JudgeSlot {
    _lock: File,
}

pub(crate) fn take_free_slot(paths: &[PathBuf]) -> Option<JudgeSlot> {
    paths.iter().find_map(|path| {
        let file = File::open(path).ok()?;
        file.try_lock().ok()?;
        Some(JudgeSlot { _lock: file })
    })
}
