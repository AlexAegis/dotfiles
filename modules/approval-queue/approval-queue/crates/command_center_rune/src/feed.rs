use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex, PoisonError,
        mpsc::{self, Receiver, Sender, TryRecvError},
    },
    thread,
    time::Duration,
};

use command_center_api::{CommandHandle, CommandResult, Outcome, Update, Window};
use rune::Waker;

#[cfg(test)]
mod tests;

const RECEIVE_WAIT: Duration = Duration::from_millis(250);
const CLOSE_WAIT: Duration = Duration::from_secs(2);
const RESULT_LIMIT: usize = crate::gestures::CAPACITY;

#[derive(Default)]
struct Delivery {
    update: Option<Update>,
    recent: VecDeque<CommandResult>,
}

#[derive(Default, Clone)]
struct Inbox(Arc<Mutex<Delivery>>);

impl Inbox {
    fn push(&self, fresh: Update) {
        let mut delivery = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        for result in &fresh.results {
            if delivery.recent.len() == RESULT_LIMIT {
                delivery.recent.pop_front();
            }
            delivery.recent.push_back(result.clone());
        }
        let Some(update) = delivery.update.as_mut() else {
            delivery.update = Some(fresh);
            return;
        };
        if fresh.snapshot.is_some()
            || (fresh.interrupted
                && update
                    .snapshot
                    .as_ref()
                    .is_some_and(|s| !s.stale && !s.stopped))
        {
            update.snapshot = fresh.snapshot;
        }
        update.interrupted |= fresh.interrupted;
        update.changed_prompts.extend(fresh.changed_prompts);
        update.notices.extend(fresh.notices);
        update.departures.extend(fresh.departures);
        update.results.extend(fresh.results);
    }

    fn take(&self) -> Option<Update> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .update
            .take()
    }

    fn take_recent(&self) -> VecDeque<CommandResult> {
        let mut delivery = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut delivery.recent)
    }
}

type Reporter = Box<dyn FnMut(&str) + Send>;

struct Close(Option<CloseReport>);

struct CloseReport {
    inbox: Inbox,
    pending: Vec<u64>,
    report: Reporter,
    finish: Option<Box<dyn FnOnce() + Send>>,
}

impl CloseReport {
    fn complete(mut self, last: &[CommandResult]) {
        let recent = self.inbox.take_recent();
        for &sequence in &self.pending {
            let result = last
                .iter()
                .chain(&recent)
                .find(|result| result.sequence == sequence);
            match result.map(|r| &r.outcome) {
                Some(Outcome::Recorded) => {}
                Some(Outcome::Refused(message)) => (self.report)(message),
                Some(Outcome::Indeterminate) | None => {
                    (self.report)(crate::gestures::UNKNOWN_OUTCOME);
                }
            }
        }
    }
}

impl Drop for CloseReport {
    fn drop(&mut self) {
        if let Some(finish) = self.finish.take() {
            finish();
        }
    }
}

impl Close {
    fn fallback_worker(&mut self) -> Option<impl FnOnce() + 'static> {
        let report = self.0.take()?;
        (!report.pending.is_empty()).then_some(move || report.complete(&[]))
    }
}

impl Drop for Close {
    fn drop(&mut self) {
        if let Some(worker) = self.fallback_worker() {
            let _ = thread::Builder::new()
                .name("command-center-report".into())
                .spawn(worker);
        }
    }
}

pub(crate) struct Feed {
    inbox: Inbox,
    close: Sender<Close>,
    pub(crate) commands: CommandHandle,
    report: Reporter,
}

impl Feed {
    #[cfg(test)]
    pub fn set_reporter(&mut self, report: Reporter) {
        self.report = report;
    }

    pub fn start(
        window: Window,
        wake: Waker,
        report: impl FnMut(&str) + Send + 'static,
    ) -> std::io::Result<Self> {
        let inbox = Inbox::default();
        let publisher = inbox.clone();
        let commands = window.commands();
        let (close, receiver) = mpsc::channel();
        thread::Builder::new()
            .name("command-center-feed".into())
            .spawn(move || receive(window, &publisher, &receiver, &wake))?;
        Ok(Self {
            inbox,
            close,
            commands,
            report: Box::new(report),
        })
    }

    pub fn take(&self) -> Option<Update> {
        self.inbox.take()
    }

    pub fn close(self, pending: Vec<u64>, finish: impl FnOnce() + Send + 'static) {
        drop(self.commands);
        let report = CloseReport {
            inbox: self.inbox,
            pending,
            report: self.report,
            finish: Some(Box::new(finish)),
        };
        let _ = self.close.send(Close(Some(report)));
    }
}

fn receive(window: Window, inbox: &Inbox, close: &Receiver<Close>, wake: &Waker) {
    let mut request = loop {
        match close.try_recv() {
            Ok(request) => break request,
            Err(TryRecvError::Disconnected) => {
                drop(window.close(CLOSE_WAIT));
                return;
            }
            Err(TryRecvError::Empty) => {}
        }
        if let Some(update) = window.receive(RECEIVE_WAIT) {
            inbox.push(update);
            wake();
        }
    };
    let last = window.close(CLOSE_WAIT);
    if let Some(report) = request.0.take() {
        report.complete(&last);
    }
}
