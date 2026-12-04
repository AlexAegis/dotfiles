use std::{
    ffi::OsString,
    fs,
    path::Path,
    process::{Command, Stdio},
};

use anyhow::{Context, Result, bail, ensure};

pub const PROGRAM: &str = "aegis_command_center";

pub const TITLE: &str = PROGRAM;

pub const FOCUS_SCRIPT: &str = include_str!("focus_list.js");

pub const APPLICATION_ID: &str = "io.github.alexaegis.aegis_command_center";

const SCRIPT_NAME: &str = "approval-queue-focus-list";

#[must_use]
pub fn terminal_command(program: &Path) -> Vec<OsString> {
    let mut command: Vec<OsString> = [
        "systemd-run",
        "--user",
        "--collect",
        "--quiet",
        "--description=Command center of the coding agent sessions",
        "ghostty",
    ]
    .map(OsString::from)
    .to_vec();
    command.push(format!("--class={APPLICATION_ID}").into());
    command.push(format!("--title={TITLE}").into());
    command.push("-e".into());
    command.push(program.into());
    command
}

pub fn open_terminal(program: &Path) -> Result<()> {
    run(&terminal_command(program)).map(drop)
}

pub fn bring_to_view(runtime_folder: &Path) -> Result<()> {
    let script = runtime_folder.join("approval-queue").join("focus-list.js");
    fs::write(&script, FOCUS_SCRIPT)
        .with_context(|| format!("Script {} not written", script.display()))?;
    let _ = forget_script();
    let script_text = script.to_str().context("Path of the script is not UTF-8")?;
    let loaded = run(&scripting_call(
        "loadScript",
        &["ss", script_text, SCRIPT_NAME],
    ))?;
    ensure!(is_loaded(&loaded)?, "KWin did not load the script");
    run(&scripting_call("start", &[])).map(drop)
}

pub fn forget_script() -> Result<()> {
    run(&scripting_call("unloadScript", &["s", SCRIPT_NAME])).map(drop)
}

pub fn is_loaded(reply: &str) -> Result<bool> {
    let id = reply
        .trim()
        .strip_prefix("i ")
        .and_then(|id| id.parse::<i64>().ok())
        .with_context(|| format!("Reply {reply:?} of KWin has another form"))?;
    Ok(id >= 0)
}

fn scripting_call(method: &str, arguments: &[&str]) -> Vec<OsString> {
    [
        "busctl",
        "--user",
        "--timeout=2",
        "call",
        "org.kde.KWin",
        "/Scripting",
        "org.kde.kwin.Scripting",
        method,
    ]
    .iter()
    .chain(arguments)
    .map(OsString::from)
    .collect()
}

fn run(command: &[OsString]) -> Result<String> {
    let (program, arguments) = command.split_first().context("Command is empty")?;
    let output = Command::new(program)
        .args(arguments)
        .stdin(Stdio::null())
        .output()
        .with_context(|| format!("{} not started", program.display()))?;
    if !output.status.success() {
        bail!(
            "{} failed: {}",
            program.display(),
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let reply = String::from_utf8(output.stdout).context("Reply is not UTF-8")?;
    ensure!(reply.len() < 4096, "Reply is too long");
    Ok(reply)
}
