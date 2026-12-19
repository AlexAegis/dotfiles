//! Unified identifiers and ordering across prompts and notifications.

use crate::{Prompt, notification::ListedNotification};

/// Identifies either a waiting prompt or an active notification in the list.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum ItemId {
    Prompt(String),
    Notification(String),
}

/// Borrowed view of one row in the unified command-center list.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum QueueItemRef<'a> {
    Prompt(&'a Prompt),
    Notification(&'a ListedNotification),
}

impl QueueItemRef<'_> {
    #[must_use]
    pub fn id(&self) -> ItemId {
        match self {
            Self::Prompt(listed) => ItemId::Prompt(listed.target.id().to_owned()),
            Self::Notification(listed) => ItemId::Notification(listed.key.clone()),
        }
    }
}

/// Builds the unified display order from prompts and notifications.
/// Preserves caller prompt order verbatim when no notifications are present.
#[must_use]
pub(crate) fn merge_order(entries: &[Prompt], notifications: &[ListedNotification]) -> Vec<ItemId> {
    if notifications.is_empty() {
        return entries
            .iter()
            .map(|listed| ItemId::Prompt(listed.target.id().to_owned()))
            .collect();
    }
    let mut order = Vec::with_capacity(entries.len() + notifications.len());
    let mut entry_index = 0;
    let mut notif_index = 0;
    while entry_index < entries.len() && notif_index < notifications.len() {
        let entry_ms = entries[entry_index].details.received_millis;
        let notif_ms = notifications[notif_index].notification.created_at_millis;
        if entry_ms <= notif_ms {
            order.push(ItemId::Prompt(entries[entry_index].target.id().to_owned()));
            entry_index += 1;
        } else {
            order.push(ItemId::Notification(notifications[notif_index].key.clone()));
            notif_index += 1;
        }
    }
    for listed in &entries[entry_index..] {
        order.push(ItemId::Prompt(listed.target.id().to_owned()));
    }
    for listed in &notifications[notif_index..] {
        order.push(ItemId::Notification(listed.key.clone()));
    }
    order
}
