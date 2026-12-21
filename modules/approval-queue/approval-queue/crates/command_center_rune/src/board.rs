use command_center_api::{
    Actions, Prompt, Snapshot, Update, muted_minutes, notification::ListedNotification,
};
use std::{
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy)]
pub enum Item<'a> {
    Prompt(&'a Prompt),
    Notification(&'a ListedNotification),
}

impl Item<'_> {
    #[must_use]
    pub fn key(self) -> String {
        match self {
            Self::Prompt(p) => format!("prompt/{}", p.target.id()),
            Self::Notification(n) => format!("notice/{}", n.key),
        }
    }

    fn received(self) -> u64 {
        match self {
            Self::Prompt(p) => p.details.received_millis,
            Self::Notification(n) => n.notification.created_at_millis,
        }
    }
}

#[derive(Clone)]
pub struct Page {
    pub snapshot: Arc<Snapshot>,
    pub selection: Option<String>,
    pub now_millis: u64,
}

impl Page {
    #[must_use]
    pub fn items(&self) -> Vec<Item<'_>> {
        let mut items: Vec<_> = self
            .snapshot
            .prompts
            .iter()
            .map(Item::Prompt)
            .chain(self.snapshot.notifications.iter().map(Item::Notification))
            .collect();
        items.sort_by_key(|item| item.received());
        items
    }

    #[must_use]
    pub fn selected(&self) -> Option<Item<'_>> {
        let key = self.selection.as_ref()?;
        self.item(key)
    }

    fn item(&self, key: &str) -> Option<Item<'_>> {
        if let Some(id) = key.strip_prefix("prompt/") {
            self.snapshot
                .prompts
                .iter()
                .find(|p| p.target.id() == id)
                .map(Item::Prompt)
        } else {
            let id = key.strip_prefix("notice/")?;
            self.snapshot
                .notifications
                .iter()
                .find(|n| n.key == id)
                .map(Item::Notification)
        }
    }

    #[must_use]
    pub fn can_approve(&self) -> bool {
        self.actions()
            .is_some_and(|actions| actions.can_approve(self.now_millis))
    }

    fn actions(&self) -> Option<Actions> {
        if self.snapshot.stale || self.snapshot.stopped {
            return None;
        }
        match self.selected()? {
            Item::Prompt(prompt) => Some(prompt.details.actions),
            Item::Notification(_) => None,
        }
    }

    fn approval_wait(&self) -> Option<u64> {
        self.actions()?
            .approve_from
            .filter(|at| *at > self.now_millis)
            .map(|at| at - self.now_millis)
    }

    #[must_use]
    pub fn countdown(&self) -> Option<(&'static str, u64)> {
        if let Some(deadline) = self
            .actions()?
            .deadline
            .filter(|deadline| deadline.at > self.now_millis)
        {
            return Some(("Decline", deadline.at - self.now_millis));
        }
        self.approval_wait().map(|millis| ("Approve", millis))
    }

    #[must_use]
    pub fn mute_minutes_left(&self) -> Option<u64> {
        muted_minutes(self.snapshot.muted_until?, self.now()?)
    }

    fn now(&self) -> Option<std::time::SystemTime> {
        UNIX_EPOCH.checked_add(Duration::from_millis(self.now_millis))
    }

    fn next_mute_change(&self) -> Option<Duration> {
        let minutes = self.mute_minutes_left()?;
        let left = self
            .snapshot
            .muted_until?
            .duration_since(self.now()?)
            .ok()?;
        let next = Duration::from_secs(minutes.saturating_sub(1) * 60);
        Some(left.saturating_sub(next).max(Duration::from_millis(1)))
    }

    fn shows_age(&self) -> bool {
        self.selection.is_some()
            || self
                .snapshot
                .sessions
                .iter()
                .any(|s| s.state.activity != command_center_api::session::Activity::Open)
    }
}

#[derive(Default)]
pub struct Board {
    newest: Option<Page>,
    drawn: Option<Page>,
    last_poll: Option<f64>,
    taken_at: u64,
}

impl Board {
    #[must_use]
    pub fn next_wake(&self) -> Option<Duration> {
        let page = self.newest.as_ref()?;
        let age = page
            .shows_age()
            .then(|| Duration::from_millis(1000 - page.now_millis % 1000));
        let countdown = page
            .countdown()
            .map(|(_, millis)| Duration::from_millis((millis - 1) % 1000 + 1));
        let approval = page.approval_wait().map(Duration::from_millis);
        [age, countdown, approval, page.next_mute_change()]
            .into_iter()
            .flatten()
            .min()
    }

    #[must_use]
    pub fn newest(&self) -> Option<&Page> {
        self.newest.as_ref()
    }

    #[must_use]
    pub fn drawn(&self) -> Option<&Page> {
        self.drawn.as_ref()
    }

    pub fn hidden(&mut self, now_millis: u64, update: Option<Update>) -> bool {
        self.last_poll = None;
        self.take_snapshot(now_millis, update)
    }

    pub fn select(&mut self, key: String, commits: u64) {
        if let Some(page) = &mut self.newest
            && page.item(&key).is_some()
        {
            page.selection = Some(key);
            self.taken_at = commits;
        }
    }

    pub fn poll(
        &mut self,
        clock: f64,
        commits: u64,
        now_millis: u64,
        update: Option<Update>,
    ) -> bool {
        let reveal = self.last_poll.is_none() && self.newest.is_some();
        if commits > self.taken_at && self.last_poll.is_some_and(|last| clock > last) {
            self.drawn.clone_from(&self.newest);
        }
        self.last_poll = Some(clock);
        if self.take_snapshot(now_millis, update) {
            self.taken_at = commits;
            return true;
        }
        let Some(page) = &mut self.newest else {
            return false;
        };
        let was_open = page.can_approve();
        let tick = page.now_millis / 1000 != now_millis / 1000 && page.shows_age();
        let mute = page.mute_minutes_left();
        let countdown = |page: &Page| {
            page.countdown()
                .map(|(action, millis)| (action, millis.div_ceil(1000)))
        };
        let previous = countdown(page);
        page.now_millis = now_millis;
        if reveal || was_open != page.can_approve() {
            self.taken_at = commits;
            return true;
        }
        tick || mute != page.mute_minutes_left() || previous != countdown(page)
    }

    fn take_snapshot(&mut self, now_millis: u64, update: Option<Update>) -> bool {
        if let Some(snapshot) = update.and_then(|u| u.snapshot) {
            let mut page = Page {
                snapshot: Arc::new(snapshot),
                selection: self.newest.take().and_then(|page| page.selection),
                now_millis,
            };
            if page.selected().is_none() {
                page.selection = page.items().first().map(|item| item.key());
            }
            self.newest = Some(page);
            return true;
        }
        false
    }
}
