use std::{
    collections::{HashMap, VecDeque},
    mem,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant, SystemTime},
};

use command_center_api::{
    Command, CommandHandle, CommandResult, CommandSender, Outcome, SubmitError, Subscription,
    Target, Update,
};

use super::{commands, feed::Feed};
use crate::{open_list::OpenList, queue_folder::QueueFolder};

const CAPACITY: usize = 32;
const REFRESH: Duration = Duration::from_millis(250);

#[derive(Default)]
struct Delivery {
    next: u64,
    outstanding: VecDeque<u64>,
    commands: VecDeque<(u64, Option<Command>)>,
    update: Update,
    issued: HashMap<String, Target>,
    available: bool,
    closing: bool,
    finished: bool,
}

impl Delivery {
    fn validate_pending(command: &mut Option<Command>, update: &Update) {
        if let Some(Command::Decide { target, .. }) = command
            && (update.interrupted || update.changed_prompts.contains(target.id()))
        {
            *command = None;
        }
    }

    fn has_update(&self) -> bool {
        self.update.snapshot.is_some()
            || !self.update.results.is_empty()
            || !self.update.notices.is_empty()
            || !self.update.departures.is_empty()
    }

    fn publish(&mut self, fresh: Update) {
        for (_, pending) in &mut self.commands {
            Self::validate_pending(pending, &fresh);
        }
        if let Some(snapshot) = fresh.snapshot {
            if snapshot.stale {
                self.available = false;
            }
            self.update.snapshot = Some(snapshot);
        }
        self.update.interrupted |= fresh.interrupted;
        self.update.changed_prompts.extend(fresh.changed_prompts);
        self.update.notices.extend(fresh.notices);
        self.update.departures.extend(fresh.departures);
    }

    fn interrupted(&mut self) {
        self.available = false;
        self.commands.clear();
        self.update
            .results
            .extend(self.outstanding.drain(..).map(|sequence| CommandResult {
                sequence,
                outcome: Outcome::Indeterminate,
            }));
    }
}

#[derive(Default)]
pub(super) struct Mailbox {
    delivery: Mutex<Delivery>,
    wake: Condvar,
}

impl Mailbox {
    fn stop(&self) {
        self.lock().closing = true;
        self.wake.notify_all();
    }

    fn submit(&self, command: Command) -> Result<u64, SubmitError> {
        let mut delivery = self.lock();
        if !delivery.available || delivery.closing || delivery.finished {
            return Err(SubmitError::Unavailable);
        }
        if delivery.outstanding.len() + delivery.update.results.len() >= CAPACITY {
            return Err(SubmitError::Full);
        }
        let sequence = delivery.next.checked_add(1).ok_or(SubmitError::Full)?;
        delivery.next = sequence;
        delivery.outstanding.push_back(sequence);
        let mut pending = Some(command);
        Delivery::validate_pending(&mut pending, &delivery.update);
        if let Some(Command::Decide { target, .. }) = &pending
            && !delivery
                .issued
                .get(target.id())
                .is_some_and(|t| t.same_issue(target))
        {
            pending = None;
        }
        delivery.commands.push_back((sequence, pending));
        self.wake.notify_all();
        Ok(sequence)
    }

    fn lock(&self) -> MutexGuard<'_, Delivery> {
        self.delivery.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wait(
        &self,
        timeout: Duration,
        until: impl Fn(&Delivery) -> bool,
    ) -> MutexGuard<'_, Delivery> {
        self.wake
            .wait_timeout_while(self.lock(), timeout, |d| !until(d))
            .unwrap_or_else(PoisonError::into_inner)
            .0
    }

    pub(super) fn run(&self, queue: &QueueFolder) {
        self.run_with(queue, |command| {
            commands::execute(queue, command, SystemTime::now)
        });
    }

    fn run_with(
        &self,
        queue: &QueueFolder,
        mut execute: impl FnMut(Command) -> anyhow::Result<()>,
    ) {
        let mut feed = Feed::default();
        loop {
            let completed = catch_unwind(AssertUnwindSafe(|| {
                self.serve(queue, &mut feed, &mut execute);
            }))
            .is_ok();
            let mut delivery = self.lock();
            if !completed {
                delivery.interrupted();
                delivery.update.interrupted = true;
                delivery.update.snapshot = Some(feed.disconnected());
            }
            if completed || delivery.closing {
                delivery.finished = true;
                self.wake.notify_all();
                return;
            }
            drop(delivery);
            self.wake.notify_all();
            drop(self.wait(REFRESH, |d| d.closing));
        }
    }

    fn serve(
        &self,
        queue: &QueueFolder,
        feed: &mut Feed,
        execute: &mut impl FnMut(Command) -> anyhow::Result<()>,
    ) {
        let mut refresh_at = Instant::now();
        let mut force = true;
        loop {
            let mut delivery = self
                .wait(refresh_at.saturating_duration_since(Instant::now()), |d| {
                    d.closing || !d.commands.is_empty()
                });
            if let Some((sequence, command)) = delivery.commands.pop_front() {
                let available = delivery.available;
                drop(delivery);
                let outcome = match command {
                    None => Outcome::Refused("Prompt changed".into()),
                    Some(_) if !available => Outcome::Refused("Queue unavailable".into()),
                    Some(command) => execute(command).map_or_else(
                        |e| Outcome::Refused(format!("{e:#}")),
                        |()| Outcome::Recorded,
                    ),
                };
                delivery = self.lock();
                if delivery.outstanding.pop_front() != Some(sequence) {
                    return;
                }
                delivery
                    .update
                    .results
                    .push(CommandResult { sequence, outcome });
                self.wake.notify_all();
            }
            if delivery.closing {
                if delivery.commands.is_empty() {
                    return;
                }
                continue;
            }
            drop(delivery);
            let update = feed.refresh(queue, SystemTime::now(), force);
            force = false;
            refresh_at = Instant::now() + REFRESH;
            let mut delivery = self.lock();
            delivery.publish(update);
            if delivery.has_update() {
                self.wake.notify_all();
            }
        }
    }
}

pub(super) struct WindowClient {
    mailbox: Arc<Mailbox>,
    _lease: OpenList,
}

impl WindowClient {
    pub(super) fn new(mailbox: Arc<Mailbox>, lease: OpenList) -> Self {
        Self {
            mailbox,
            _lease: lease,
        }
    }
}

impl Drop for WindowClient {
    fn drop(&mut self) {
        self.mailbox.stop();
    }
}

impl CommandSender for Mailbox {
    fn submit(&self, command: Command) -> Result<u64, SubmitError> {
        Mailbox::submit(self, command)
    }
}

impl Subscription for WindowClient {
    fn submit(&self, command: Command) -> Result<u64, SubmitError> {
        self.mailbox.submit(command)
    }

    fn commands(&self) -> CommandHandle {
        CommandHandle::new(Arc::clone(&self.mailbox) as Arc<dyn CommandSender>)
    }

    fn receive(&self, timeout: Duration) -> Option<Update> {
        let mut delivery = self.mailbox.wait(timeout, |d| d.finished || d.has_update());
        if !delivery.has_update() {
            return None;
        }
        let mut update = mem::take(&mut delivery.update);
        if let Some(snapshot) = &mut update.snapshot {
            delivery.available = !snapshot.stale;
            let previous = mem::take(&mut delivery.issued);
            if delivery.available {
                for prompt in &mut snapshot.prompts {
                    if !update.interrupted
                        && !update.changed_prompts.contains(prompt.target.id())
                        && let Some(target) = previous.get(prompt.target.id())
                        && target == &prompt.target
                    {
                        prompt.target = target.clone();
                    }
                    delivery
                        .issued
                        .insert(prompt.target.id().into(), prompt.target.clone());
                }
            }
        }
        Some(update)
    }

    fn close(self: Box<Self>, timeout: Duration) -> Vec<CommandResult> {
        self.mailbox.stop();
        let mut delivery = self.mailbox.wait(timeout, |d| d.finished);
        if !delivery.finished {
            delivery.interrupted();
        }
        mem::take(&mut delivery.update.results)
    }
}

#[cfg(test)]
mod tests;
