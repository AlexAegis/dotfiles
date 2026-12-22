use anyhow::{Context, Result};
use command_center_tray::command_center_window::WindowClient;
use std::{env, ffi::OsString, path::PathBuf, process::ExitCode};

const PROGRAM: &str = "aegis_command_center";
const CAPTION: &str = "aegis_command_center";

fn launcher_path() -> Result<PathBuf> {
    if let Some(bin_home) = env::var_os("XDG_BIN_HOME")
        .map(PathBuf::from)
        .filter(|path| path.is_absolute())
    {
        return Ok(bin_home.join(PROGRAM));
    }
    env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|home| home.is_absolute())
        .map(|home| home.join(".local/bin").join(PROGRAM))
        .context("No launcher path: XDG_BIN_HOME and HOME are not absolute paths")
}

fn clients() -> Result<Vec<WindowClient>> {
    let launcher = launcher_path()?;
    Ok(vec![WindowClient {
        caption: CAPTION.to_owned(),
        start_command: vec![
            OsString::from("systemd-run"),
            OsString::from("--user"),
            OsString::from("--collect"),
            launcher.into_os_string(),
            OsString::from("--native"),
        ],
    }])
}

fn main() -> ExitCode {
    match clients().and_then(|clients| {
        command_center_backend::CommandCenter::notifier()
            .and_then(|alerts| command_center_tray::run(alerts, &clients))
    }) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error:#}");
            ExitCode::FAILURE
        }
    }
}
