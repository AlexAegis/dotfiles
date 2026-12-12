use std::{
    convert::Infallible,
    path::PathBuf,
    sync::mpsc::{Receiver, RecvTimeoutError},
    time::{Duration, Instant},
};

use anyhow::{Result, bail};
use github_runner::{
    runtime_state::read_status,
    systemd_units::{SUPERVISOR_SERVICE_UNIT, SystemdUnitControl, UnitControl},
    tray::{
        children::ChildRunner,
        commands::{Planned, TrayCommand, UnitCommand, plan},
        launch::child_spec,
        notice::{self, Notice},
        observation::{RunnerObservation, TrayClock, observe},
        view::{FRAMES, TrayView},
    },
};
use ksni::blocking::Handle;
use signal_hook::consts::signal::SIGUSR2;
use zbus::blocking::Connection;

use crate::menu::RunnerTray;

const READ_INTERVAL: Duration = Duration::from_secs(1);
const FRAME_INTERVAL: Duration = Duration::from_millis(250);

/// The connections and the tray that the loop owns.
pub struct TrayParts {
    pub units: SystemdUnitControl,
    pub session: Connection,
    pub handle: Handle<RunnerTray>,
    pub commands: Receiver<TrayCommand>,
    pub status_file: PathBuf,
}

/// The one thread that reads the unit and the status file, sends the unit
/// calls and starts the children.
pub struct TrayLoop {
    parts: TrayParts,
    observation: RunnerObservation,
    shown: TrayView,
    frame: u8,
    next_frame_at: Instant,
    next_read_at: Instant,
    children: ChildRunner,
    waiting: Option<TrayCommand>,
}

impl TrayLoop {
    pub fn new(parts: TrayParts, observation: RunnerObservation, shown: TrayView) -> Self {
        let now = Instant::now();
        Self {
            parts,
            observation,
            shown,
            frame: 0,
            next_frame_at: now,
            next_read_at: now,
            children: ChildRunner::default(),
            waiting: None,
        }
    }

    /// Runs until a connection closes.
    pub fn run(mut self) -> Result<Infallible> {
        loop {
            self.check_connections()?;
            let mut is_read_due = Instant::now() >= self.next_read_at;
            let commands: Vec<TrayCommand> = self
                .waiting
                .take()
                .into_iter()
                .chain(self.parts.commands.try_iter())
                .collect();
            for command in commands {
                is_read_due |= self.carry_out(command);
            }
            if is_read_due {
                self.read();
            }
            self.reap();
            self.show();
            self.wait()?;
        }
    }

    fn check_connections(&self) -> Result<()> {
        if self.parts.handle.is_closed() {
            bail!("Tray service ended");
        }
        if self.parts.units.is_closed() {
            bail!("System bus connection closed");
        }
        if self.parts.session.is_closed() {
            bail!("Session bus connection closed");
        }
        Ok(())
    }

    /// Carries out one click. Returns whether the unit needs a read now.
    fn carry_out(&mut self, command: TrayCommand) -> bool {
        match plan(command, &self.observation) {
            Planned::Refused => {
                self.notify(&notice::refused(command, &self.shown));
                false
            }
            Planned::Unit(unit_command) => match send_unit_command(&self.parts.units, unit_command)
            {
                Ok(()) => {
                    eprintln!("{} sent", unit_command.label());
                    if unit_command == UnitCommand::Drain {
                        self.notify(&notice::drain_sent());
                    }
                    true
                }
                Err(error) => {
                    eprintln!("{} failed: {error:#}", unit_command.label());
                    self.notify(&notice::call_failed(unit_command, &error));
                    false
                }
            },
            Planned::Child(child) => {
                let spec = child_spec(&child);
                match self.children.start(child.clone(), &spec, Instant::now()) {
                    Ok(()) => eprintln!("{} started", child.label()),
                    Err(reason) => self.notify(&notice::not_started(&child, &reason)),
                }
                false
            }
        }
    }

    fn read(&mut self) {
        let unit = self
            .parts
            .units
            .service_reading(SUPERVISOR_SERVICE_UNIT)
            .map_err(|error| format!("{error:#}"));
        if let Err(error) = &unit
            && self.observation.unit.as_ref().err() != Some(error)
        {
            eprintln!("Unit unreadable: {error}");
        }
        let status = read_status(&self.parts.status_file).map_err(|error| format!("{error:#}"));
        self.observation = observe(unit, status, TrayClock::read());
        self.next_read_at = Instant::now() + READ_INTERVAL;
    }

    fn reap(&mut self) {
        for end in self.children.reap(Instant::now()) {
            eprintln!("{} ended: {:?}", end.command.label(), end.outcome);
            if let Some(failed) = notice::child_failed(&end) {
                self.notify(&failed);
            }
        }
    }

    fn show(&mut self) {
        let now = Instant::now();
        if now >= self.next_frame_at {
            self.frame = (self.frame + 1) % FRAMES;
            self.next_frame_at = now + FRAME_INTERVAL;
        }
        let view = TrayView::new(&self.observation, self.frame);
        if view != self.shown {
            let shown = view.clone();
            self.parts.handle.update(|tray| tray.view = shown);
            self.shown = view;
        }
    }

    fn wait(&mut self) -> Result<()> {
        let until = if self.shown.is_animated() {
            self.next_read_at.min(self.next_frame_at)
        } else {
            self.next_read_at
        };
        match self
            .parts
            .commands
            .recv_timeout(until.saturating_duration_since(Instant::now()))
        {
            Ok(command) => self.waiting = Some(command),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => bail!("Menu commands closed"),
        }
        Ok(())
    }

    fn notify(&self, shown: &Notice) {
        eprintln!("{}: {}", shown.summary, shown.body);
        if let Err(error) = notice::send(&self.parts.session, shown) {
            eprintln!("Notice not sent: {error}");
        }
    }
}

fn send_unit_command(units: &SystemdUnitControl, command: UnitCommand) -> Result<()> {
    match command {
        UnitCommand::Start => units.start_unit(SUPERVISOR_SERVICE_UNIT),
        UnitCommand::RestartNow => units.restart_unit(SUPERVISOR_SERVICE_UNIT),
        UnitCommand::Drain => units.signal_main_process(SUPERVISOR_SERVICE_UNIT, SIGUSR2),
        UnitCommand::StopNow => units.stop_unit(SUPERVISOR_SERVICE_UNIT),
    }
}
