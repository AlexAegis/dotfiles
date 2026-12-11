use std::{collections::VecDeque, sync::atomic::Ordering};

use anyhow::{Result, bail};

use crate::setup::{
    draft_steps::run_draft_step,
    prompt::Console,
    reconfigure::run_existing_step,
    runtime_steps::{SERVICE_READY_TIMEOUT, run_image_step, run_service_step},
    state::{
        CredentialState, DraftFile, ServiceState, SetupProbe, SetupStatus, SetupStep, checklist,
        evaluate_setup,
    },
    steps::{RESUME_HINT, Session, SetupHosts, StepOutcome},
};

const MAX_ROUNDS: usize = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowMode {
    Default,
    Step(SetupStep),
    Reconfigure,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FlowExit {
    Complete,
    Paused,
    Failed,
}

pub fn run_interactive(
    mode: FlowMode,
    hosts: &SetupHosts<'_>,
    console: &mut dyn Console,
) -> Result<FlowExit> {
    let mut session = Session::default();
    let mut queue: VecDeque<SetupStep> = VecDeque::new();
    let single = matches!(mode, FlowMode::Step(_));
    match mode {
        FlowMode::Default => {}
        FlowMode::Step(step) => {
            queue.push_back(step);
            session.explicit_service = step == SetupStep::Service;
        }
        FlowMode::Reconfigure => queue.push_back(SetupStep::AppId),
    }
    let mut last_saved = None;
    for _ in 0..MAX_ROUNDS {
        let probe = hosts.store.probe()?;
        let status = evaluate_setup(&probe);
        if status.is_error() {
            report(console, &probe, &status);
            return Ok(FlowExit::Failed);
        }
        tidy(hosts, console, &probe)?;
        let step = if let Some(step) = queue.pop_front() {
            if let Err(reason) = check_prerequisites(step, &probe, mode) {
                console.say(&format!("aegis-runner setup: {reason}"));
                return Ok(FlowExit::Failed);
            }
            step
        } else if single {
            if probe.service != ServiceState::Outdated
                || check_prerequisites(SetupStep::Service, &probe, mode).is_err()
            {
                return Ok(FlowExit::Complete);
            }
            SetupStep::Service
        } else {
            let step = match status {
                SetupStatus::Complete => return Ok(complete(console)),
                SetupStatus::Starting => {
                    if hosts
                        .runtime
                        .poll_service_ready(SERVICE_READY_TIMEOUT, hosts.abort)?
                    {
                        return Ok(complete(console));
                    }
                    if hosts.abort.load(Ordering::Acquire) {
                        return paused(hosts, console);
                    }
                    SetupStep::Service
                }
                SetupStatus::Pending(step) => step,
                other => bail!("unexpected setup status {other:?}"),
            };
            if last_saved == Some(step) {
                bail!("step {} did not take effect", step.cli_name());
            }
            step
        };
        match run_step(step, hosts, console, &mut session, &probe)? {
            StepOutcome::Saved => last_saved = Some(step),
            StepOutcome::Paused => return paused(hosts, console),
            StepOutcome::Redo(redo) => {
                last_saved = None;
                if single {
                    queue.push_front(step);
                }
                queue.push_front(redo);
            }
        }
    }
    bail!("setup did not finish within {MAX_ROUNDS} steps")
}

pub fn run_non_interactive(hosts: &SetupHosts<'_>, console: &mut dyn Console) -> Result<FlowExit> {
    let probe = hosts.store.probe()?;
    let status = evaluate_setup(&probe);
    match status {
        SetupStatus::Complete => Ok(complete(console)),
        SetupStatus::Starting => {
            if hosts
                .runtime
                .poll_service_ready(SERVICE_READY_TIMEOUT, hosts.abort)?
            {
                return Ok(complete(console));
            }
            if hosts.abort.load(Ordering::Acquire) {
                console.say(RESUME_HINT);
                return Ok(FlowExit::Paused);
            }
            console.say(&format!(
                "aegis-runner setup: aegis-runner.service did not report ready within {}s; \
                 see journalctl -u aegis-runner.service",
                SERVICE_READY_TIMEOUT.as_secs()
            ));
            Ok(FlowExit::Failed)
        }
        SetupStatus::Pending(_) => {
            print_checklist(console, &probe, &status);
            console.say("aegis-runner setup: pending, no terminal for the prompts.");
            console.say(RESUME_HINT);
            Ok(FlowExit::Paused)
        }
        _ => {
            report(console, &probe, &status);
            Ok(FlowExit::Failed)
        }
    }
}

pub fn status_report(hosts: &SetupHosts<'_>, console: &mut dyn Console) -> Result<FlowExit> {
    let probe = hosts.store.probe()?;
    let status = evaluate_setup(&probe);
    if status.is_error() {
        report(console, &probe, &status);
        return Ok(FlowExit::Failed);
    }
    print_checklist(console, &probe, &status);
    Ok(if status == SetupStatus::Complete {
        FlowExit::Complete
    } else {
        FlowExit::Paused
    })
}

fn paused(hosts: &SetupHosts<'_>, console: &mut dyn Console) -> Result<FlowExit> {
    let probe = hosts.store.probe()?;
    let status = evaluate_setup(&probe);
    print_checklist(console, &probe, &status);
    console.say(RESUME_HINT);
    Ok(FlowExit::Paused)
}

fn complete(console: &mut dyn Console) -> FlowExit {
    console.say("aegis-runner setup: complete");
    FlowExit::Complete
}

fn run_step(
    step: SetupStep,
    hosts: &SetupHosts<'_>,
    console: &mut dyn Console,
    session: &mut Session,
    probe: &SetupProbe,
) -> Result<StepOutcome> {
    match (step, probe.valid_config()) {
        (SetupStep::Image, _) => run_image_step(hosts, console, probe.base_image_present),
        (SetupStep::Service, Some(config)) => {
            run_service_step(hosts, console, session, config, probe.service)
        }
        (SetupStep::Service, None) => bail!("config.toml is not written yet"),
        (_, Some(config)) => {
            let credential_valid = probe.credential == CredentialState::Valid;
            run_existing_step(step, hosts, console, config, credential_valid)
        }
        (_, None) => run_draft_step(step, hosts, console, probe),
    }
}

fn check_prerequisites(step: SetupStep, probe: &SetupProbe, mode: FlowMode) -> Result<(), String> {
    let config = probe.valid_config();
    if probe.is_pat() && step.is_app_only() {
        return Err(
            "auth.kind is pat; configure the token by hand as readme.md describes. \
             Only --step image and --step service run on this host."
                .to_owned(),
        );
    }
    if mode == FlowMode::Reconfigure && config.is_none() {
        return Err("no config.toml yet; run sudo aegis-runner setup".to_owned());
    }
    let draft = probe.draft();
    let credential_valid = probe.credential == CredentialState::Valid;
    let app_id_missing = config.is_none() && draft.app_id.is_none();
    let missing = match step {
        SetupStep::Credential => app_id_missing.then_some("the App ID"),
        SetupStep::InstallationId | SetupStep::Config if app_id_missing => Some("the App ID"),
        SetupStep::InstallationId | SetupStep::Config if !credential_valid => {
            Some("a valid private key")
        }
        SetupStep::Config => {
            (config.is_none() && draft.installation_id.is_none()).then_some("the installation ID")
        }
        SetupStep::AppId | SetupStep::InstallationId | SetupStep::Image => None,
        SetupStep::Service if config.is_none() => Some("config.toml"),
        SetupStep::Service if !credential_valid => Some("a valid private key"),
        SetupStep::Service => (!probe.base_image_present).then_some("base.qcow2"),
    };
    match missing {
        Some(what) => Err(format!(
            "step {} needs {what} first; run sudo aegis-runner setup",
            step.cli_name()
        )),
        None => Ok(()),
    }
}

fn tidy(hosts: &SetupHosts<'_>, console: &mut dyn Console, probe: &SetupProbe) -> Result<()> {
    for message in hosts.store.repair_drift(probe)? {
        console.say(&format!("  {message}"));
    }
    if probe.valid_config().is_some()
        && probe.draft != DraftFile::Missing
        && hosts.store.remove_draft()?
    {
        console.say("  removed the leftover /var/lib/aegis-runner/setup-state.toml");
    }
    Ok(())
}

fn print_checklist(console: &mut dyn Console, probe: &SetupProbe, status: &SetupStatus) {
    console.say("aegis-runner setup:");
    for line in checklist(probe, status) {
        console.say(&line);
    }
}

fn report(console: &mut dyn Console, probe: &SetupProbe, status: &SetupStatus) {
    print_checklist(console, probe, status);
    match status {
        SetupStatus::PrereqsMissing(missing) => {
            console.say("aegis-runner setup: missing prerequisites:");
            for item in missing {
                console.say(&format!("  {item}"));
            }
        }
        SetupStatus::CorruptConfig(reason) => console.say(&format!(
            "aegis-runner setup: /etc/aegis-runner/config.toml is invalid: {reason}. \
             Fix or move the file, then run sudo aegis-runner setup again."
        )),
        SetupStatus::CorruptDraft(reason) => console.say(&format!(
            "aegis-runner setup: /var/lib/aegis-runner/setup-state.toml is invalid: {reason}. \
             Fix the file or run sudo aegis-runner setup --reset-draft."
        )),
        SetupStatus::PatCredentialMissing(reason) => console.say(&format!(
            "aegis-runner setup: the PAT credential is not usable: {reason}. \
             Encrypt the token by hand as readme.md describes."
        )),
        _ => {}
    }
}
