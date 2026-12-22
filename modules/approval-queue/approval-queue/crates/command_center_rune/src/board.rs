use crate::gestures::{Control, Gestures};
use command_center_api::{
    Actions, Prompt, Snapshot, Update, muted_minutes, notification::ListedNotification,
};
use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, UNIX_EPOCH},
};

mod drafts;
pub(crate) use drafts::{Draft, DraftKind};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy)]
pub enum Item<'a> {
    Prompt(&'a Prompt),
    Notification(&'a ListedNotification),
}

impl Item<'_> {
    pub(crate) fn scroll_key(self, page: &Page) -> String {
        match self {
            Self::Prompt(_) if page.question().is_some() => {
                format!(
                    "details/{}/{}/{}",
                    self.key(),
                    page.form_revision,
                    page.answers().map_or(0, |a| a.index)
                )
            }
            Self::Prompt(_) => format!("details/{}", self.key()),
            Self::Notification(n) => {
                format!("details/{}/{}", self.key(), n.notification.incident_sent_at)
            }
        }
    }

    pub(crate) fn matches(self, other: Self) -> bool {
        match (self, other) {
            (Self::Prompt(a), Self::Prompt(b)) => {
                a.target.same_issue(&b.target)
                    && a.details.read_status == b.details.read_status
                    && a.details.questions == b.details.questions
            }
            (Self::Notification(a), Self::Notification(b)) => {
                a.key == b.key && a.notification.incident_sent_at == b.notification.incident_sent_at
            }
            _ => false,
        }
    }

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
    pub(crate) focus: Option<Control>,
    form_revision: u64,
    answers: Arc<BTreeMap<String, drafts::Answers>>,
}

impl Page {
    fn reset_form_scroll(&mut self) {
        self.form_revision = self.form_revision.wrapping_add(1);
    }

    pub(crate) fn prompt(&self) -> Option<&Prompt> {
        match self.selected()? {
            Item::Prompt(p) => Some(p),
            Item::Notification(_) => None,
        }
    }

    pub(crate) fn primary(&self) -> Option<Control> {
        Some(match self.selected()? {
            Item::Notification(_) => Control::Dismiss,
            Item::Prompt(p) if p.details.questions.is_some() => Control::Respond,
            Item::Prompt(_) => Control::Approve,
        })
    }

    pub(crate) fn has_same_item(&self, other: &Self) -> bool {
        self.selected()
            .zip(other.selected())
            .is_some_and(|(a, b)| a.matches(b))
    }

    pub(crate) fn can_decline(&self) -> bool {
        self.actions().is_some_and(|actions| actions.decline)
    }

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
    pub(crate) newest: Option<Page>,
    drawn: Option<Page>,
    last_poll: Option<f64>,
    taken_at: u64,
    pub(crate) gestures: Gestures,
    pub(crate) draft: Option<Draft>,
    pub(crate) view_changed: bool,
    pub(crate) clock: Duration,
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
        [
            age,
            countdown,
            approval,
            page.next_mute_change(),
            self.gestures.next_wake(self.clock, self.draft.is_some()),
        ]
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

    pub fn hidden(&mut self, clock: f64, now_millis: u64, update: Option<Update>) -> bool {
        self.last_poll = None;
        self.clock = Duration::from_secs_f64(clock);
        self.gestures.hidden();
        self.take_snapshot(now_millis, update)
    }

    pub fn select(&mut self, key: String, commits: u64) {
        if self.draft.is_none()
            && let Some(page) = &mut self.newest
            && page.selection.as_ref() != Some(&key)
            && page.item(&key).is_some()
        {
            page.selection = Some(key);
            page.focus = page.primary();
            page.reset_form_scroll();
            self.gestures.activity(self.clock);
            self.changed(commits);
        }
    }

    pub(crate) fn changed(&mut self, commits: u64) {
        self.taken_at = commits;
        self.view_changed = true;
        self.gestures.cancel();
    }

    pub fn poll(
        &mut self,
        clock: f64,
        commits: u64,
        now_millis: u64,
        update: Option<Update>,
    ) -> bool {
        if self.gestures.closing() {
            return false;
        }
        let reveal = self.last_poll.is_none() && self.newest.is_some();
        if commits > self.taken_at && self.last_poll.is_some_and(|last| clock > last) {
            self.drawn.clone_from(&self.newest);
            self.gestures.presented(self.drawn.as_ref());
            self.view_changed = false;
        }
        self.last_poll = Some(clock);
        self.clock = Duration::from_secs_f64(clock);
        let feedback = self.gestures.tick(self.clock);
        let (availability_changed, labels_changed) = self.advance_clock(now_millis);
        if self.take_snapshot(now_millis, update) || reveal || availability_changed {
            self.taken_at = commits;
            return true;
        }
        feedback || labels_changed
    }

    fn advance_clock(&mut self, now_millis: u64) -> (bool, bool) {
        let Some(page) = &mut self.newest else {
            return (false, false);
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
        if !was_open && page.can_approve() {
            self.gestures.activity(self.clock);
        }
        (
            was_open != page.can_approve(),
            tick || mute != page.mute_minutes_left() || previous != countdown(page),
        )
    }

    fn take_snapshot(&mut self, now_millis: u64, update: Option<Update>) -> bool {
        let Some(update) = update.filter(|_| !self.gestures.closing()) else {
            return false;
        };
        self.gestures
            .receive(&update, self.newest.as_ref(), self.clock);
        self.refresh_draft(&update);
        if let Some(snapshot) = update.snapshot {
            let old = self.newest.take();
            let mut page = Page {
                snapshot: Arc::new(snapshot),
                selection: old.as_ref().and_then(|p| p.selection.clone()),
                focus: old.as_ref().and_then(|p| p.focus),
                form_revision: old.as_ref().map_or(0, |p| p.form_revision),
                answers: Arc::default(),
                now_millis,
            };
            if page.selected().is_none() {
                page.selection = page.items().first().map(|item| item.key());
            }
            if old
                .as_ref()
                .is_none_or(|p| p.selection != page.selection || p.focus == p.primary())
            {
                page.focus = page.primary();
            }
            if let Some(mut previous) = old {
                if previous.selection != page.selection
                    || previous.prompt().map(|p| &p.details.questions)
                        != page.prompt().map(|p| &p.details.questions)
                {
                    page.reset_form_scroll();
                }
                self.gestures.refresh(&previous, &page, self.clock);
                page.keep_answers(&mut previous);
            } else if page.selection.is_some() {
                self.gestures.activity(self.clock);
            }
            self.newest = Some(page);
        }
        true
    }
}
