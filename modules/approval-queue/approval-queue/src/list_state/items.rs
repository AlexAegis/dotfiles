use std::time::Instant;

use super::{ListState, contains};
use crate::{
    Prompt,
    buttons::AnswerButton,
    notification::ListedNotification,
    queue_item::{ItemId, QueueItemRef, merge_order},
};

impl ListState {
    pub fn apply_snapshot(&mut self, snapshot: command_center_api::Snapshot, now: Instant) {
        if snapshot.stale != self.stale {
            self.cancel_held_answer(now);
            self.start_quiet_time(now);
            self.stale = snapshot.stale;
        }
        self.refresh_queue(snapshot.prompts, snapshot.notifications, now);
        self.show_refresh_error(snapshot.errors.into_iter().next());
        self.show_mute(snapshot.muted_until);
        self.show_sessions(snapshot.sessions);
        self.show_queue_stopped(snapshot.stopped);
    }

    /// Takes the current prompts and active notifications of the queue.
    /// Keeps selection on the same item when it stays present; otherwise
    /// moves to the oldest remaining item.
    pub fn refresh_queue(
        &mut self,
        entries: Vec<Prompt>,
        notifications: Vec<ListedNotification>,
        now: Instant,
    ) {
        let judge_before = self.selected_judge_state();
        if self.selected().is_some_and(|previous| {
            entries.iter().any(|current| {
                current.target.id() == previous.target.id()
                    && current.details.read_status != previous.details.read_status
            })
        }) {
            self.cancel_held_answer(now);
        }
        let selected_incident_before = self
            .selected_notification()
            .map(|listed| listed.notification.incident_sent_at);
        let next_order = merge_order(&entries, &notifications);
        if queue_snapshot(&self.order, &self.notifications)
            != queue_snapshot(&next_order, &notifications)
        {
            self.queue_changed_at = Some(now);
        }
        for prompt in &entries {
            let id = prompt.target.id();
            if let Some(previous) = self.entries.iter().find(|p| p.target.id() == id)
                && previous.details.questions != prompt.details.questions
            {
                self.questions.remove(id);
            }
        }
        self.entries = entries;
        self.notifications = notifications;
        self.order = next_order;
        self.note_draft_judgment();
        self.answered.retain(|id, _| contains(&self.entries, id));
        self.messages.retain(|id, _| contains(&self.entries, id));
        self.questions
            .retain(|id, draft| draft.text().is_some() || contains(&self.entries, id));
        self.dismissed_pending.retain(|key, expected_incident| {
            self.notifications.iter().any(|listed| {
                listed.key == *key && listed.notification.incident_sent_at == *expected_incident
            })
        });
        if self
            .selected
            .as_ref()
            .is_some_and(|selected| self.order.contains(selected))
        {
            if let Some(before) = selected_incident_before
                && self
                    .selected_notification()
                    .is_some_and(|listed| listed.notification.incident_sent_at != before)
            {
                self.scroll = 0;
                self.focus_for_selected(now);
            } else {
                self.start_quiet_time_at_judge_change(judge_before, now);
            }
            return;
        }
        self.selected = self.order.first().cloned();
        self.scroll = 0;
        self.focus_for_selected(now);
    }

    #[must_use]
    pub fn notifications(&self) -> &[ListedNotification] {
        &self.notifications
    }

    #[must_use]
    pub fn item_count(&self) -> usize {
        self.order.len()
    }

    #[must_use]
    pub fn item_at(&self, index: usize) -> Option<QueueItemRef<'_>> {
        self.item_by_id(self.order.get(index)?)
    }

    pub fn items(&self) -> impl Iterator<Item = QueueItemRef<'_>> {
        self.order
            .iter()
            .filter_map(|item_id| self.item_by_id(item_id))
    }

    #[must_use]
    pub fn selected_index(&self) -> Option<usize> {
        let selected = self.selected.as_ref()?;
        self.order.iter().position(|item_id| item_id == selected)
    }

    #[must_use]
    pub fn selected_item(&self) -> Option<QueueItemRef<'_>> {
        self.item_by_id(self.selected.as_ref()?)
    }

    #[must_use]
    pub fn is_dismissed(&self, key: &str) -> bool {
        self.dismissed_pending.contains_key(key)
    }

    /// Takes back a local dismissal that the queue refused so the owner can
    /// see the active notification and try again.
    pub fn report_refused_dismissal(&mut self, key: &str, reason: &str) {
        self.dismissed_pending.remove(key);
        self.notice = Some(reason.to_owned());
    }

    pub(super) fn focus_for_selected(&mut self, now: Instant) {
        match &self.selected {
            Some(ItemId::Prompt(_)) => {
                self.buttons.focus_button(AnswerButton::Approve);
                self.start_quiet_time(now);
            }
            Some(ItemId::Notification(_)) => {
                self.buttons.focus_dismiss();
                self.start_quiet_time(now);
            }
            None => self.buttons.focus_list(),
        }
    }

    pub(super) fn focus_selected_item_without_quiet(&mut self) {
        match &self.selected {
            Some(ItemId::Prompt(_)) => self.buttons.focus_button(AnswerButton::Approve),
            Some(ItemId::Notification(_)) => self.buttons.focus_dismiss(),
            None => self.buttons.focus_list(),
        }
    }

    fn item_by_id(&self, item_id: &ItemId) -> Option<QueueItemRef<'_>> {
        match item_id {
            ItemId::Prompt(id) => self
                .entries
                .iter()
                .find(|listed| listed.target.id() == *id)
                .map(QueueItemRef::Prompt),
            ItemId::Notification(key) => self
                .notifications
                .iter()
                .find(|listed| listed.key == *key)
                .map(QueueItemRef::Notification),
        }
    }
}

fn queue_snapshot<'a>(
    order: &'a [ItemId],
    notifications: &[ListedNotification],
) -> Vec<(&'a ItemId, Option<u64>)> {
    order
        .iter()
        .map(|item_id| {
            let incident = match item_id {
                ItemId::Prompt(_) => None,
                ItemId::Notification(key) => notifications
                    .iter()
                    .find(|listed| listed.key == *key)
                    .map(|listed| listed.notification.incident_sent_at),
            };
            (item_id, incident)
        })
        .collect()
}
