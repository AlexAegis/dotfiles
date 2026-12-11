use std::{num::NonZeroU64, path::PathBuf};

use anyhow::{Context, Result, bail};

use crate::{
    config::{AuthConfig, Config},
    setup::{
        prompt::Console,
        state::SetupStep,
        steps::{
            Choice, PemChoice, SetupHosts, StepOutcome, ask_app_id, ask_hostname_tag,
            ask_installation_id, ask_pem, ask_repos, ask_yes_no, build_config, offer_pem_deletion,
        },
    },
};

struct Staged {
    app_id: NonZeroU64,
    installation_id: NonZeroU64,
    new_key: Option<(PathBuf, Vec<u8>)>,
    config: Option<Config>,
}

pub fn run_existing_step(
    start: SetupStep,
    hosts: &SetupHosts<'_>,
    console: &mut dyn Console,
    current: &Config,
    credential_valid: bool,
) -> Result<StepOutcome> {
    let AuthConfig::GithubApp {
        app_id,
        installation_id,
        ..
    } = current.auth
    else {
        bail!("auth.kind is pat; configure the token by hand as readme.md describes");
    };
    let mut staged = Staged {
        app_id: NonZeroU64::new(app_id).context("auth.app_id is 0")?,
        installation_id: NonZeroU64::new(installation_id).context("auth.installation_id is 0")?,
        new_key: None,
        config: None,
    };
    if let Err(outcome) = stage(
        start,
        hosts,
        console,
        current,
        credential_valid,
        &mut staged,
    )? {
        return Ok(outcome);
    }
    if staged.new_key.is_none() && staged.config.is_none() {
        console.say("  Nothing changed.");
        return Ok(StepOutcome::Saved);
    }
    console.say(&summary(&staged));
    if ask_yes_no(console, "Write these changes? [Y/n]: ", true) != Some(true) {
        return Ok(StepOutcome::Paused);
    }
    let pem = staged.new_key.as_ref().map(|(_, pem)| pem.as_slice());
    hosts
        .store
        .commit_auth_and_config(pem, staged.config.as_ref())?;
    if let Some((path, _)) = &staged.new_key {
        offer_pem_deletion(hosts, console, path);
    }
    Ok(StepOutcome::Saved)
}

fn stage(
    start: SetupStep,
    hosts: &SetupHosts<'_>,
    console: &mut dyn Console,
    current: &Config,
    credential_valid: bool,
    staged: &mut Staged,
) -> Result<Result<(), StepOutcome>> {
    let current_app = staged.app_id;
    let mut next = start;
    loop {
        next = match next {
            SetupStep::AppId => {
                let Some(app_id) = ask_app_id(hosts, console, Some(staged.app_id)) else {
                    return Ok(Err(StepOutcome::Paused));
                };
                staged.app_id = app_id;
                SetupStep::Credential
            }
            SetupStep::Credential => {
                let keep_allowed = credential_valid && staged.app_id == current_app;
                match ask_pem(hosts, console, keep_allowed) {
                    PemChoice::New(path, pem) => staged.new_key = Some((path, pem)),
                    PemChoice::Keep => staged.new_key = None,
                    PemChoice::Paused => return Ok(Err(StepOutcome::Paused)),
                }
                if start == SetupStep::Credential {
                    return Ok(Ok(()));
                }
                SetupStep::InstallationId
            }
            SetupStep::InstallationId => {
                let pem = staged_pem(hosts, staged)?;
                match ask_installation_id(hosts, console, staged.app_id, &pem) {
                    Choice::Value(id) => {
                        staged.installation_id = id;
                        SetupStep::Config
                    }
                    Choice::Redo(step) => step,
                    Choice::Paused => return Ok(Err(StepOutcome::Paused)),
                }
            }
            SetupStep::Config => {
                let pem = staged_pem(hosts, staged)?;
                let repos =
                    match ask_repos(hosts, console, staged.app_id, staged.installation_id, &pem) {
                        Choice::Value(repos) => repos,
                        Choice::Redo(step) => {
                            next = step;
                            continue;
                        }
                        Choice::Paused => return Ok(Err(StepOutcome::Paused)),
                    };
                let Some(tag) = ask_hostname_tag(console, &current.hostname_tag) else {
                    return Ok(Err(StepOutcome::Paused));
                };
                staged.config = Some(build_config(
                    Some(current),
                    hosts.defaults,
                    staged.app_id,
                    staged.installation_id,
                    repos,
                    tag,
                ));
                return Ok(Ok(()));
            }
            SetupStep::Image | SetupStep::Service => {
                bail!("{} is not a configuration step", next.cli_name())
            }
        };
    }
}

fn staged_pem(hosts: &SetupHosts<'_>, staged: &Staged) -> Result<Vec<u8>> {
    match &staged.new_key {
        Some((_, pem)) => Ok(pem.clone()),
        None => hosts.store.read_credential(),
    }
}

fn summary(staged: &Staged) -> String {
    let key = staged.new_key.as_ref().map_or_else(
        || "unchanged".to_owned(),
        |(path, _)| format!("new, from {}", path.display()),
    );
    let config = staged.config.as_ref().map_or_else(
        || "unchanged".to_owned(),
        |config| {
            let repos: Vec<String> = config.repos.iter().map(ToString::to_string).collect();
            format!(
                "App {}, installation {}, hostname_tag {}, repositories {}",
                staged.app_id,
                staged.installation_id,
                config.hostname_tag,
                repos.join(", ")
            )
        },
    );
    format!("  Private key: {key}\n  config.toml: {config}")
}
