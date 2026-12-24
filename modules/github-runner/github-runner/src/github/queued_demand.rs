use jiff::Timestamp;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct QueuedDemand {
    created_unix_secs: Vec<Option<u64>>,
}

impl QueuedDemand {
    #[must_use]
    pub fn new(mut created_unix_secs: Vec<Option<u64>>) -> Self {
        created_unix_secs.sort_by_key(|created| created.unwrap_or(u64::MAX));
        Self { created_unix_secs }
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.created_unix_secs.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.created_unix_secs.is_empty()
    }

    /// The creation time of the oldest job. An unknown time counts as the newest.
    #[must_use]
    pub fn oldest(&self) -> Option<u64> {
        let created = self.created_unix_secs.first()?;
        Some(created.unwrap_or(u64::MAX))
    }

    pub fn remove_oldest(&mut self) {
        if !self.created_unix_secs.is_empty() {
            self.created_unix_secs.remove(0);
        }
    }

    #[must_use]
    pub fn overdue_count(&self, now_unix: u64, deadline_secs: u64) -> usize {
        self.created_unix_secs
            .iter()
            .flatten()
            .filter(|&&created| now_unix.saturating_sub(created) >= deadline_secs)
            .count()
    }

    #[must_use]
    pub fn age_secs(&self, index: usize, now_unix: u64) -> Option<u64> {
        self.created_unix_secs
            .get(index)
            .copied()
            .flatten()
            .map(|created| now_unix.saturating_sub(created))
    }
}

#[must_use]
pub fn parse_created_at(raw: &str) -> Option<u64> {
    let timestamp: Timestamp = raw.parse().ok()?;
    u64::try_from(timestamp.as_second()).ok()
}
