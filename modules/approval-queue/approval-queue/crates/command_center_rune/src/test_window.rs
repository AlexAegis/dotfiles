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
    pub submitted: Receiver<Command>,
    pub waits: Receiver<Duration>,
    pub release: Sender<Option<Update>>,
    pub timeouts: Receiver<Duration>,
}

pub fn paused(results: Vec<CommandResult>) -> (Window, Controls) {
    let (received, waits) = mpsc::channel();
    let (release, updates) = mpsc::channel();
    let (closed, timeouts) = mpsc::channel();
    let (submit, submitted) = mpsc::channel();
    let window = FakeWindow {
        commands: CommandHandle::new(Arc::new(Recorder(Mutex::new((0, submit))))),
        received,
        updates: Mutex::new(updates),
        closed,
        results,
    };
    (
        Box::new(window),
        Controls {
            submitted,
            waits,
            release,
            timeouts,
        },
    )
}

struct FakeWindow {
    commands: CommandHandle,
    received: Sender<Duration>,
    updates: Mutex<Receiver<Option<Update>>>,
    closed: Sender<Duration>,
    results: Vec<CommandResult>,
}

struct Recorder(Mutex<(u64, Sender<Command>)>);

impl CommandSender for Recorder {
    fn submit(&self, command: Command) -> Result<u64, SubmitError> {
        let mut recorder = self.0.lock().unwrap();
        recorder.1.send(command).unwrap();
        recorder.0 += 1;
        Ok(recorder.0)
    }
}

impl Subscription for FakeWindow {
    fn receive(&self, timeout: Duration) -> Option<Update> {
        self.received.send(timeout).ok()?;
        self.updates.lock().unwrap().recv_timeout(LIMIT).ok()?
    }

    fn commands(&self) -> CommandHandle {
        self.commands.clone()
    }

    fn submit(&self, command: Command) -> Result<u64, SubmitError> {
        self.commands().submit(command)
    }

    fn close(self: Box<Self>, timeout: Duration) -> Vec<CommandResult> {
        let _ = self.closed.send(timeout);
        self.results
    }
}
