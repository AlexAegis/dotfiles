use std::{
    process,
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result};

const FILE_SUFFIX: &str = ".json";

pub(crate) fn file_name_of(id: &str) -> String {
    format!("{id}{FILE_SUFFIX}")
}

pub(crate) fn id_in_file_name(name: &str) -> Option<&str> {
    name.strip_suffix(FILE_SUFFIX).filter(|id| is_id(id))
}

pub(crate) fn new_id() -> Result<String> {
    let nanoseconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .context("Clock is before 1970")?
        .as_nanos();
    Ok(format!("{nanoseconds:020}-{}", process::id()))
}

pub(crate) fn is_id(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'-')
}
