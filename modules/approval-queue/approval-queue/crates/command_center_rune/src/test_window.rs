use command_center_api::{
    Command, CommandHandle, CommandResult, CommandSender, SubmitError, Subscription, Update, Window,
};
use std::{
    sync::{
        Arc, Mutex,
        mpsc::{self, Receiver, Sender},
    },
    time::Duration,
};

pub const LIMIT: Duration = Duration::from_secs(5);

pub struct Controls {
    pub waits: Receiver<Duration>,
    pub release: Sender<Option<Update>>,
    pub timeouts: Receiver<Duration>,
}

pub fn paused(results: Vec<CommandResult>) -> (Window, Controls) {
    let (received, waits) = mpsc::channel();
    let (release, updates) = mpsc::channel();
    let (closed, timeouts) = mpsc::channel();
    let window = FakeWindow {
        received,
        updates: Mutex::new(updates),
        closed,
        results,
    };
    (
        Box::new(window),
        Controls {
            waits,
            release,
            timeouts,
        },
    )
}

struct FakeWindow {
    received: Sender<Duration>,
    updates: Mutex<Receiver<Option<Update>>>,
    closed: Sender<Duration>,
    results: Vec<CommandResult>,
}

struct ReadOnly;

impl CommandSender for ReadOnly {
    fn submit(&self, _: Command) -> Result<u64, SubmitError> {
        panic!("read-only client submitted a command")
    }
}

impl Subscription for FakeWindow {
    fn receive(&self, timeout: Duration) -> Option<Update> {
        self.received.send(timeout).unwrap();
        self.updates.lock().unwrap().recv_timeout(LIMIT).unwrap()
    }

    fn commands(&self) -> CommandHandle {
        CommandHandle::new(Arc::new(ReadOnly))
    }

    fn submit(&self, command: Command) -> Result<u64, SubmitError> {
        self.commands().submit(command)
    }

    fn close(self: Box<Self>, timeout: Duration) -> Vec<CommandResult> {
        self.closed.send(timeout).unwrap();
        self.results
    }
}
