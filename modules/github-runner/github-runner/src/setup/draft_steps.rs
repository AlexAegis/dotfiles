use anyhow::{Context, Result, bail};

use crate::setup::{
    prompt::Console,
    state::{CredentialState, SetupDraft, SetupProbe, SetupStep},
    steps::{
        PemChoice, SetupHosts, StepOutcome, ask_app_id, ask_hostname_tag, ask_installation_id,
        ask_pem, ask_repos, build_config, offer_pem_deletion,
    },
};

pub fn run_draft_step(
    step: SetupStep,
    hosts: &SetupHosts<'_>,
    console: &mut dyn Console,
    probe: &SetupProbe,
) -> Result<StepOutcome> {
    let draft = probe.draft();
    match step {
        SetupStep::AppId => draft_app_id(hosts, console, probe, &draft),
        SetupStep::Credential => draft_credential(hosts, console),
        SetupStep::InstallationId => draft_installation_id(hosts, console, &draft),
        SetupStep::Config => draft_config(hosts, console, &draft),
        SetupStep::Image | SetupStep::Service => {
            bail!("{} is not a step before config.toml", step.cli_name())
        }
    }
}

fn draft_app_id(
    hosts: &SetupHosts<'_>,
    console: &mut dyn Console,
    probe: &SetupProbe,
    draft: &SetupDraft,
) -> Result<StepOutcome> {
    let Some(app_id) = ask_app_id(hosts, console, draft.app_id) else {
        return Ok(StepOutcome::Paused);
    };
    if draft.app_id == Some(app_id) {
        return Ok(StepOutcome::Saved);
    }
    let changed = SetupDraft {
        app_id: Some(app_id),
        installation_id: None,
        ..SetupDraft::default()
    };
    if probe.credential_present {
        match draft.app_id {
            Some(previous) => console.say(&format!(
                "  The stored private key belongs to App {previous}. Enter the key of App {app_id}."
            )),
            None => console.say(&format!(
                "  A private key is stored. Keep it only if it belongs to App {app_id}."
            )),
        }
        let keep_allowed = draft.app_id.is_none() && probe.credential == CredentialState::Valid;
        match ask_pem(hosts, console, keep_allowed) {
            PemChoice::New(path, pem) => {
                hosts.store.commit_auth_and_config(Some(&pem), None)?;
                hosts.store.save_draft(&changed)?;
                offer_pem_deletion(hosts, console, &path);
                return Ok(StepOutcome::Saved);
            }
            PemChoice::Keep => {}
            PemChoice::Paused => return Ok(StepOutcome::Paused),
        }
    }
    hosts.store.save_draft(&changed)?;
    Ok(StepOutcome::Saved)
}

fn draft_credential(hosts: &SetupHosts<'_>, console: &mut dyn Console) -> Result<StepOutcome> {
    let PemChoice::New(path, pem) = ask_pem(hosts, console, false) else {
        return Ok(StepOutcome::Paused);
    };
    hosts.store.commit_auth_and_config(Some(&pem), None)?;
    offer_pem_deletion(hosts, console, &path);
    Ok(StepOutcome::Saved)
}

fn draft_installation_id(
    hosts: &SetupHosts<'_>,
    console: &mut dyn Console,
    draft: &SetupDraft,
) -> Result<StepOutcome> {
    let app_id = draft.app_id.context("the App ID is not set")?;
    let pem = hosts.store.read_credential()?;
    let installation_id = match ask_installation_id(hosts, console, app_id, &pem).into_value() {
        Ok(id) => id,
        Err(outcome) => return Ok(outcome),
    };
    if draft.installation_id != Some(installation_id) {
        hosts.store.save_draft(&SetupDraft {
            installation_id: Some(installation_id),
            ..draft.clone()
        })?;
    }
    Ok(StepOutcome::Saved)
}

fn draft_config(
    hosts: &SetupHosts<'_>,
    console: &mut dyn Console,
    draft: &SetupDraft,
) -> Result<StepOutcome> {
    let app_id = draft.app_id.context("the App ID is not set")?;
    let installation_id = draft
        .installation_id
        .context("the installation ID is not set")?;
    let pem = hosts.store.read_credential()?;
    let repos = match ask_repos(hosts, console, app_id, installation_id, &pem).into_value() {
        Ok(repos) => repos,
        Err(outcome) => return Ok(outcome),
    };
    let Some(tag) = ask_hostname_tag(console, &hosts.runtime.default_hostname_tag()) else {
        return Ok(StepOutcome::Paused);
    };
    let config = build_config(None, hosts.defaults, app_id, installation_id, repos, tag);
    hosts.store.commit_auth_and_config(None, Some(&config))?;
    hosts.store.remove_draft()?;
    console.say("  wrote /etc/aegis-runner/config.toml");
    Ok(StepOutcome::Saved)
}
