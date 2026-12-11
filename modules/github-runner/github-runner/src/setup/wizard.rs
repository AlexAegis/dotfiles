use std::{
    env,
    io::{self, IsTerminal},
    process::ExitCode,
    sync::{Arc, atomic::AtomicBool},
};

use anyhow::Result;
use signal_hook::{
    consts::signal::{SIGINT, SIGTERM},
    flag,
};

use crate::{
    github::rest::DEFAULT_GITHUB_API_BASE,
    runtime_state::FileLock,
    setup::{
        flow::{FlowExit, FlowMode, run_interactive, run_non_interactive, status_report},
        fs_store::read_defaults,
        github_discovery::GitHubDiscovery,
        host::{SetupPaths, SetupStore},
        prompt::TerminalConsole,
        state::SetupStep,
        steps::SetupHosts,
        system_host::SystemSetupHost,
    },
};

pub const USAGE: &str = "usage: aegis-runner setup [--status | --reset-draft | --reconfigure | \
     --step <app-id|credential|installation-id|config|image|service>] [--non-interactive]";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupMode {
    Default,
    Status,
    ResetDraft,
    Reconfigure,
    Step(SetupStep),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SetupArgs {
    pub mode: SetupMode,
    pub non_interactive: bool,
}

pub fn parse_setup_args(args: impl IntoIterator<Item = String>) -> Result<SetupArgs, String> {
    let mut mode = None;
    let mut non_interactive = false;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        let next_mode = match arg.as_str() {
            "--non-interactive" => {
                non_interactive = true;
                continue;
            }
            "--status" => SetupMode::Status,
            "--reset-draft" => SetupMode::ResetDraft,
            "--reconfigure" => SetupMode::Reconfigure,
            "--step" => {
                let name = args.next().ok_or("--step needs a step name")?;
                SetupMode::Step(
                    SetupStep::parse(&name).ok_or_else(|| format!("unknown step '{name}'"))?,
                )
            }
            other => return Err(format!("unknown argument '{other}'")),
        };
        if mode.replace(next_mode).is_some() {
            return Err("give at most one mode flag".to_owned());
        }
    }
    let mode = mode.unwrap_or(SetupMode::Default);
    if non_interactive && !matches!(mode, SetupMode::Default | SetupMode::Status) {
        return Err("--non-interactive works only alone or with --status".to_owned());
    }
    Ok(SetupArgs {
        mode,
        non_interactive,
    })
}

pub fn flow_exit_code(exit: FlowExit) -> ExitCode {
    match exit {
        FlowExit::Complete | FlowExit::Paused => ExitCode::SUCCESS,
        FlowExit::Failed => ExitCode::FAILURE,
    }
}

pub fn run_cli(args: impl IntoIterator<Item = String>) -> ExitCode {
    let parsed = match parse_setup_args(args) {
        Ok(parsed) => parsed,
        Err(message) => {
            eprintln!("aegis-runner setup: {message}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    if !rustix::process::geteuid().is_root() {
        eprintln!("aegis-runner setup: run as root: sudo aegis-runner setup");
        return ExitCode::FAILURE;
    }
    match run(parsed) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("aegis-runner setup: {err:#}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: SetupArgs) -> Result<ExitCode> {
    let abort = Arc::new(AtomicBool::new(false));
    flag::register(SIGINT, Arc::clone(&abort))?;
    flag::register(SIGTERM, Arc::clone(&abort))?;
    let paths = SetupPaths::system_default();
    let defaults = read_defaults(&paths.defaults)?;
    let host = SystemSetupHost::connect(paths.clone(), DEFAULT_GITHUB_API_BASE)?;
    let discovery = GitHubDiscovery::new(DEFAULT_GITHUB_API_BASE);
    let hosts = SetupHosts {
        store: &host,
        runtime: &host,
        discovery: &discovery,
        defaults: &defaults,
        abort: &abort,
    };
    let mut console = TerminalConsole::new(Arc::clone(&abort));
    let interactive = !args.non_interactive
        && io::stdin().is_terminal()
        && env::var("AEGIS_RUNNER_SKIP_SETUP").as_deref() != Ok("1");
    let flow_mode = match args.mode {
        SetupMode::Status => return Ok(flow_exit_code(status_report(&hosts, &mut console)?)),
        SetupMode::ResetDraft => {
            let _lock = FileLock::acquire(&paths.lock, "setup lock")?;
            if host.remove_draft()? {
                println!("removed {}", paths.draft.display());
            } else {
                println!("no draft at {}", paths.draft.display());
            }
            return Ok(ExitCode::SUCCESS);
        }
        SetupMode::Default if !interactive => {
            return Ok(flow_exit_code(run_non_interactive(&hosts, &mut console)?));
        }
        SetupMode::Default => FlowMode::Default,
        SetupMode::Reconfigure => FlowMode::Reconfigure,
        SetupMode::Step(step) => FlowMode::Step(step),
    };
    if !interactive {
        eprintln!("aegis-runner setup: this mode needs a terminal");
        return Ok(ExitCode::FAILURE);
    }
    let _lock = FileLock::acquire(&paths.lock, "setup lock")?;
    Ok(flow_exit_code(run_interactive(
        flow_mode,
        &hosts,
        &mut console,
    )?))
}
