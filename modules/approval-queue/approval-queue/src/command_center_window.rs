use std::{
    ffi::OsString,
    fs,
    path::Path,
    process::{Command, Stdio},
};

use anyhow::{Context, Result, bail, ensure};
use command_center_api::tray::Activation;

const FOCUS_SCRIPT_BODY: &str = include_str!("focus_list.js");
const SCRIPT_NAME: &str = "approval-queue-focus-list";

/// One window client that the tray can focus by caption or launch by command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowClient {
    pub caption: String,
    pub start_command: Vec<OsString>,
}

/// Generates the `KWin` focus script with a JSON array of target captions.
pub fn focus_script(captions: &[&str]) -> Result<String> {
    ensure!(!captions.is_empty(), "No window captions configured");
    ensure!(
        captions.iter().all(|caption| !caption.is_empty()),
        "Window caption is empty"
    );
    let json = serde_json::to_string(captions)
        .context("Window captions not serialized")?
        .replace('\u{2028}', "\\u2028")
        .replace('\u{2029}', "\\u2029");
    Ok(format!("var captions = {json};\n{FOCUS_SCRIPT_BODY}"))
}

fn launch(command: &[OsString]) -> Result<()> {
    run(command).map(drop)
}

fn bring_to_view(runtime_folder: &Path, captions: &[&str]) -> Result<()> {
    let script = runtime_folder.join("approval-queue").join("focus-list.js");
    let content = focus_script(captions)?;
    fs::write(&script, content)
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

/// Loads the focus script for all clients and launches the first client on `Launch`.
pub fn activate(
    activation: Activation,
    runtime_folder: &Path,
    clients: &[WindowClient],
) -> Result<()> {
    let captions: Vec<&str> = clients
        .iter()
        .map(|client| client.caption.as_str())
        .collect();
    if let Err(error) = bring_to_view(runtime_folder, &captions) {
        eprintln!("Window of the list not focused: {error:#}");
    }
    if activation == Activation::Launch {
        let client = clients.first().context("No window client configured")?;
        launch(&client.start_command)?;
    }
    Ok(())
}

pub(crate) fn forget_script() -> Result<()> {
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
