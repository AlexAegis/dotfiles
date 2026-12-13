//! Unified identifiers and ordering across prompts and notifications.

use crate::{listed_entry::ListedEntry, notification::ListedNotification};

/// Identifies either a waiting prompt or an active notification in the list.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ItemId {
    Prompt(String),
    Notification(String),
}

/// Borrowed view of one row in the unified command-center list.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum QueueItemRef<'a> {
    Prompt(&'a ListedEntry),
    Notification(&'a ListedNotification),
}

impl QueueItemRef<'_> {
    #[must_use]
    pub fn id(&self) -> ItemId {
        match self {
            Self::Prompt(listed) => ItemId::Prompt(listed.id.clone()),
            Self::Notification(listed) => ItemId::Notification(listed.key.clone()),
        }
    }
}

/// Builds the unified display order from prompts and notifications.
/// Preserves caller prompt order verbatim when no notifications are present.
#[must_use]
pub(crate) fn merge_order(
    entries: &[ListedEntry],
    notifications: &[ListedNotification],
) -> Vec<ItemId> {
    if notifications.is_empty() {
        return entries
            .iter()
            .map(|listed| ItemId::Prompt(listed.id.clone()))
            .collect();
    }
    let mut order = Vec::with_capacity(entries.len() + notifications.len());
    let mut entry_index = 0;
    let mut notif_index = 0;
    while entry_index < entries.len() && notif_index < notifications.len() {
        let entry_ms = prompt_sort_millis(&entries[entry_index]);
        let notif_ms = notifications[notif_index].notification.created_at_millis;
        if entry_ms <= notif_ms {
            order.push(ItemId::Prompt(entries[entry_index].id.clone()));
            entry_index += 1;
        } else {
            order.push(ItemId::Notification(notifications[notif_index].key.clone()));
            notif_index += 1;
        }
    }
    for listed in &entries[entry_index..] {
        order.push(ItemId::Prompt(listed.id.clone()));
    }
    for listed in &notifications[notif_index..] {
        order.push(ItemId::Notification(listed.key.clone()));
    }
    order
}

/// Extracts a millisecond timestamp from a nanosecond-prefixed entry ID
/// (`prefix.len() >= 19` and all ASCII digits), else falls back to `received * 1000`.
fn prompt_sort_millis(listed: &ListedEntry) -> u64 {
    listed
        .id
        .split_once('-')
        .map(|(prefix, _)| prefix)
        .filter(|prefix| prefix.len() >= 19 && prefix.bytes().all(|byte| byte.is_ascii_digit()))
        .and_then(|prefix| prefix.parse::<u128>().ok())
        .map_or_else(
            || listed.entry.received.saturating_mul(1000),
            |nanos| u64::try_from(nanos / 1_000_000).unwrap_or(u64::MAX),
        )
}
