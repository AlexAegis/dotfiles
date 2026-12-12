mod menu;
mod tray_loop;

use std::{env, path::PathBuf, process::ExitCode, sync::mpsc};

use anyhow::{Context, Result, bail};
use github_runner::{
    systemd_units::{SYSTEMD_ANSWER_TIME, SystemdUnitControl},
    tray::{icons, observation::RunnerObservation, view::TrayView},
};
use ksni::blocking::TrayMethods;
use zbus::blocking::Connection;

use crate::{
    menu::RunnerTray,
    tray_loop::{TrayLoop, TrayParts},
};

const DEFAULT_STATUS_FILE: &str = "/run/aegis-runner/status.json";

fn main() -> ExitCode {
    let Err(error) = run();
    eprintln!("{error:#}");
    ExitCode::FAILURE
}

fn run() -> Result<std::convert::Infallible> {
    let status_file = parse_status_file()?;
    let runtime_folder =
        PathBuf::from(env::var_os("XDG_RUNTIME_DIR").context("XDG_RUNTIME_DIR is not set")?);
    let icon_theme_path = icons::write(&runtime_folder.join("aegis-runner-tray"))?;
    let observation = RunnerObservation::connecting();
    let view = TrayView::new(&observation, 0);
    let (sender, commands) = mpsc::channel();
    let handle = RunnerTray {
        view: view.clone(),
        icon_theme_path: icon_theme_path.to_string_lossy().into_owned(),
        commands: sender,
    }
    .assume_sni_available(true)
    .spawn()
    .context("Tray icon not shown")?;
    let session = Connection::session().context("No session bus for the notices")?;
    let units = SystemdUnitControl::connect_system_with_method_timeout(SYSTEMD_ANSWER_TIME)?;
    let parts = TrayParts {
        units,
        session,
        handle,
        commands,
        status_file,
    };
    TrayLoop::new(parts, observation, view).run()
}

fn parse_status_file() -> Result<PathBuf> {
    let mut status_file = PathBuf::from(DEFAULT_STATUS_FILE);
    let mut args = env::args().skip(1);
    while let Some(flag_name) = args.next() {
        match flag_name.as_str() {
            "--status-file" => {
                status_file = args
                    .next()
                    .map(PathBuf::from)
                    .context("missing value for --status-file")?;
            }
            other => bail!("unknown flag '{other}'"),
        }
    }
    Ok(status_file)
}
