use std::{
    process::{Child, Command, ExitStatus, Stdio},
    time::Instant,
};

use crate::tray::launch::{ChildCommand, CommandSpec};

/// The children that may run at one time.
pub const MAX_CHILDREN: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NotStarted {
    Full,
    Spawn(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChildOutcome {
    Exited(ExitStatus),
    /// Killed by the tray at its time limit.
    TimedOut,
    WaitFailed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChildEnd {
    pub command: ChildCommand,
    pub outcome: ChildOutcome,
}

struct RunningChild {
    command: ChildCommand,
    process: Child,
    deadline: Instant,
    is_killed: bool,
}

/// The programs that the tray started, which no method waits for.
#[derive(Default)]
pub struct ChildRunner {
    children: Vec<RunningChild>,
}

impl ChildRunner {
    /// Starts the program with stdin and stdout from `/dev/null` and the
    /// stderr of the tray.
    pub fn start(
        &mut self,
        command: ChildCommand,
        spec: &CommandSpec,
        now: Instant,
    ) -> Result<(), NotStarted> {
        if self.children.len() >= MAX_CHILDREN {
            return Err(NotStarted::Full);
        }
        let (program, arguments) = spec
            .argv
            .split_first()
            .ok_or_else(|| NotStarted::Spawn("empty argument list".to_owned()))?;
        let process = Command::new(program)
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|error| NotStarted::Spawn(format!("{program}: {error}")))?;
        self.children.push(RunningChild {
            command,
            process,
            deadline: now + spec.timeout,
            is_killed: false,
        });
        Ok(())
    }

    /// The children that ended since the last call. A child past its time
    /// limit gets one kill and stays until its end.
    pub fn reap(&mut self, now: Instant) -> Vec<ChildEnd> {
        let mut ended = Vec::new();
        let mut running = Vec::with_capacity(self.children.len());
        for mut child in self.children.drain(..) {
            let outcome = match child.process.try_wait() {
                Ok(Some(_)) if child.is_killed => ChildOutcome::TimedOut,
                Ok(Some(status)) => ChildOutcome::Exited(status),
                Ok(None) => {
                    if now >= child.deadline && !child.is_killed {
                        let _ = child.process.kill();
                        child.is_killed = true;
                    }
                    running.push(child);
                    continue;
                }
                Err(error) => ChildOutcome::WaitFailed(error.to_string()),
            };
            ended.push(ChildEnd {
                command: child.command,
                outcome,
            });
        }
        self.children = running;
        ended
    }
}
