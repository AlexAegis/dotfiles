use crate::{
    CommandCenter, alerts::Alerts, queue_folder::QueueFolder, queue_units,
    sound_socket::SoundSocket,
};
use anyhow::{Context, Result};
use command_center_api::{
    float_in_sound::SoundRequest,
    tray::{Activation, AlertSettings, Notifier, SoundFeed, TrayCommand, TrayUpdate},
};
use std::{
    env,
    fs::DirBuilder,
    io,
    os::unix::fs::DirBuilderExt,
    path::PathBuf,
    time::{Duration, Instant, SystemTime},
};

const REFRESH_INTERVAL: Duration = Duration::from_millis(500);

impl CommandCenter {
    pub fn notifier() -> Result<impl Notifier> {
        let runtime_folder =
            PathBuf::from(env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR is not set")?);
        let settings_path = state_folder()
            .unwrap_or_else(|error| {
                let folder = runtime_folder.join("approval-queue");
                eprintln!(
                    "{error:#}. Settings stay in {} until the user logs out.",
                    folder.display()
                );
                folder
            })
            .join("settings.json");
        let queue = QueueFolder::in_runtime_folder(&runtime_folder);
        queue.create()?;

        Ok(Alerts::new(queue, settings_path))
    }
}

impl SoundFeed for SoundSocket {
    fn receive(&self) -> io::Result<Option<SoundRequest>> {
        Self::receive(self)
    }
}

impl Notifier for Alerts {
    fn settings(&self) -> AlertSettings {
        Self::settings(self)
    }

    fn sounds(&self) -> io::Result<Box<dyn SoundFeed>> {
        Ok(Box::new(SoundSocket::bind(self.queue().sound_socket())?))
    }

    fn refresh(&mut self, commands: &[TrayCommand], has_host: bool) -> TrayUpdate {
        let mut errors = Vec::new();
        let mut activate = false;
        for &command in commands {
            if command == TrayCommand::Quit {
                if let Err(error) = queue_units::stop() {
                    errors.push(format!("Queue not stopped: {error:#}"));
                }
                continue;
            }
            match self.carry_out(command, SystemTime::now()) {
                Ok(open) => activate |= open,
                Err(error) => errors.push(format!("{error:#}")),
            }
        }
        let (view, pinged) = match self.refresh(Instant::now(), SystemTime::now(), has_host) {
            Ok(updated) => {
                activate |= updated.shows_list;
                (Some(updated.view), updated.pinged)
            }
            Err(error) => {
                errors.push(format!("Queue unreadable: {error:#}"));
                (None, None)
            }
        };
        let activation = if activate {
            match self.queue().has_open_list() {
                Ok(true) => Some(Activation::Focus),
                Ok(false) => Some(Activation::Launch),
                Err(error) => {
                    errors.push(format!("Window state unreadable: {error:#}"));
                    None
                }
            }
        } else {
            None
        };
        let wait = self
            .flash_left(Instant::now())
            .map_or(REFRESH_INTERVAL, |left| left.min(REFRESH_INTERVAL));
        TrayUpdate {
            view,
            pinged,
            activation,
            errors,
            wait,
        }
    }
}

/// The folder of the settings: the state folder that systemd gives the unit,
/// else the state folder of the user.
fn state_folder() -> Result<PathBuf> {
    if let Some(folder) = env::var_os("STATE_DIRECTORY").filter(|folder| !folder.is_empty()) {
        return Ok(PathBuf::from(folder));
    }
    let folder = env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|folder| folder.is_absolute())
        .map_or_else(
            || {
                env::var_os("HOME")
                    .map(PathBuf::from)
                    .filter(|home| home.is_absolute())
                    .map(|home| home.join(".local/state"))
                    .context("No state folder: HOME is not an absolute path")
            },
            Ok,
        )?
        .join("approval-queue");
    DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&folder)
        .with_context(|| format!("Folder {} not created", folder.display()))?;
    Ok(folder)
}
