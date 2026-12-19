use std::{
    process,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{Context, Result};

const FILE_SUFFIX: &str = ".json";
static LAST_NANOS: AtomicU64 = AtomicU64::new(0);

pub(crate) fn file_name_of(id: &str) -> String {
    format!("{id}{FILE_SUFFIX}")
}

pub(crate) fn id_in_file_name(name: &str) -> Option<&str> {
    name.strip_suffix(FILE_SUFFIX).filter(|id| is_id(id))
}

fn unique_nanos() -> Result<u64> {
    let now = u64::try_from(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .context("Clock is before 1970")?
            .as_nanos(),
    )
    .context("Clock overflow")?;
    let mut current = LAST_NANOS.load(Ordering::Relaxed);
    loop {
        let next = now.max(current.saturating_add(1));
        match LAST_NANOS.compare_exchange_weak(current, next, Ordering::Relaxed, Ordering::Relaxed)
        {
            Ok(_) => return Ok(next),
            Err(observed) => current = observed,
        }
    }
}

pub(crate) fn new_id() -> Result<String> {
    Ok(format!("{:020}-{}", unique_nanos()?, process::id()))
}

pub(crate) fn new_decision_id() -> Result<String> {
    Ok(format!("{}-2", new_id()?))
}

pub(crate) fn is_legacy_id(id: &str) -> bool {
    id.split_once('-').is_some_and(|(time, pid)| {
        !time.is_empty()
            && !pid.is_empty()
            && time.bytes().chain(pid.bytes()).all(|b| b.is_ascii_digit())
    })
}

pub(crate) fn is_id(text: &str) -> bool {
    !text.is_empty()
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || byte == b'-')
}

#[cfg(test)]
mod tests {
    use std::{collections::HashSet, thread};

    use super::new_id;

    #[test]
    fn should_generate_unique_ids_across_concurrent_threads() {
        let batches: Vec<Vec<String>> = thread::scope(|scope| {
            (0..8)
                .map(|_| scope.spawn(|| (0..500).map(|_| new_id().unwrap()).collect::<Vec<_>>()))
                .collect::<Vec<_>>()
                .into_iter()
                .map(|handle| handle.join().unwrap())
                .collect()
        });
        let total: usize = batches.iter().map(Vec::len).sum();
        let unique: HashSet<String> = batches.into_iter().flatten().collect();
        assert_eq!(unique.len(), total);
    }
}
