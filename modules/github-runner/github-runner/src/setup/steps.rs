use std::{
    num::NonZeroU64,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

use crate::{
    config::{AuthConfig, Config, DEFAULT_CREDENTIAL_NAME, RepoKey, validate_hostname_tag},
    setup::{
        github_discovery::DiscoveryError,
        host::{SetupDiscovery, SetupRuntime, SetupStore},
        prompt::{Console, PromptAnswer},
        repo_selection::parse_repo_selection,
        state::{SetupDefaults, SetupStep, is_skip, parse_nonzero_id, parse_yes_no},
    },
};

pub const RESUME_HINT: &str = "Resume any time with: sudo aegis-runner setup";

pub struct SetupHosts<'a> {
    pub store: &'a dyn SetupStore,
    pub runtime: &'a dyn SetupRuntime,
    pub discovery: &'a dyn SetupDiscovery,
    pub defaults: &'a SetupDefaults,
    pub abort: &'a AtomicBool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Session {
    pub explicit_service: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepOutcome {
    Saved,
    Paused,
    Redo(SetupStep),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice<T> {
    Value(T),
    Paused,
    Redo(SetupStep),
}

impl<T> Choice<T> {
    pub fn into_value(self) -> Result<T, StepOutcome> {
        match self {
            Self::Value(value) => Ok(value),
            Self::Paused => Err(StepOutcome::Paused),
            Self::Redo(step) => Err(StepOutcome::Redo(step)),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PemChoice {
    New(PathBuf, Vec<u8>),
    Keep,
    Paused,
}

pub fn ask_line(console: &mut dyn Console, prompt: &str) -> Option<String> {
    match console.ask(prompt) {
        PromptAnswer::Line(line) if !is_skip(&line) => Some(line.trim().to_owned()),
        PromptAnswer::Line(_) | PromptAnswer::Eof | PromptAnswer::Interrupted => None,
    }
}

pub fn ask_yes_no(console: &mut dyn Console, prompt: &str, default: bool) -> Option<bool> {
    loop {
        let line = ask_line(console, prompt)?;
        match parse_yes_no(&line, default) {
            Some(answer) => return Some(answer),
            None => console.say("  Answer y or n."),
        }
    }
}

fn ask_id(
    console: &mut dyn Console,
    label: &str,
    default: Option<NonZeroU64>,
) -> Option<NonZeroU64> {
    let prompt = default.map_or_else(
        || format!("{label} (or skip): "),
        |id| format!("{label} [{id}] (or skip): "),
    );
    loop {
        let line = ask_line(console, &prompt)?;
        if line.is_empty() {
            if default.is_some() {
                return default;
            }
            continue;
        }
        match parse_nonzero_id(&line) {
            Ok(id) => return Some(id),
            Err(message) => console.say(&format!("  {message}")),
        }
    }
}

pub fn ask_app_id(
    hosts: &SetupHosts<'_>,
    console: &mut dyn Console,
    current: Option<NonZeroU64>,
) -> Option<NonZeroU64> {
    console.say("Step app-id: the GitHub App that registers the runners.");
    if let Some(slug) = &hosts.defaults.app_slug {
        console.say(&format!(
            "  Existing App: https://github.com/settings/apps/{slug}"
        ));
    }
    console.say(
        "  New App: https://github.com/settings/apps/new with the webhook inactive and the \
         repository permissions Administration: Read and write, Actions: Read-only.",
    );
    ask_id(console, "GitHub App ID", current.or(hosts.defaults.app_id))
}

pub fn ask_pem(hosts: &SetupHosts<'_>, console: &mut dyn Console, keep_allowed: bool) -> PemChoice {
    console.say("Step credential: the private key of the GitHub App.");
    if let Some(slug) = &hosts.defaults.app_slug {
        console.say(&format!(
            "  Generate a key under Private keys at https://github.com/settings/apps/{slug}"
        ));
    }
    console.say("  systemd-creds encrypts it into /etc/credstore.encrypted/aegis-runner-github.");
    let prompt = if keep_allowed {
        "Path of the .pem file (Enter keeps the current key, or skip): "
    } else {
        "Path of the .pem file (or skip): "
    };
    loop {
        let Some(line) = ask_line(console, prompt) else {
            return PemChoice::Paused;
        };
        if line.is_empty() {
            if keep_allowed {
                return PemChoice::Keep;
            }
            continue;
        }
        match hosts.store.read_plaintext_pem(&line) {
            Ok((path, pem)) => return PemChoice::New(path, pem),
            Err(err) => console.say(&format!("  {err:#}")),
        }
    }
}

pub fn offer_pem_deletion(hosts: &SetupHosts<'_>, console: &mut dyn Console, path: &Path) {
    let prompt = format!("Delete the plaintext key {} now? [y/N]: ", path.display());
    if ask_yes_no(console, &prompt, false) == Some(true) {
        match hosts.store.delete_plaintext_pem(path) {
            Ok(message) => console.say(&format!("  {message}")),
            Err(err) => console.say(&format!("  {err:#}")),
        }
    }
}

fn ask_after_rejection(console: &mut dyn Console, reason: &str, redo: &[SetupStep]) -> Choice<()> {
    console.say(&format!("  {reason}"));
    let names: Vec<&str> = redo.iter().map(|step| step.cli_name()).collect();
    let prompt = format!(
        "Enter to retry, {} to enter it again, or skip: ",
        names.join(" or ")
    );
    loop {
        let Some(line) = ask_line(console, &prompt) else {
            return Choice::Paused;
        };
        if line.is_empty() {
            return Choice::Value(());
        }
        if let Some(step) = redo.iter().find(|step| step.cli_name() == line) {
            return Choice::Redo(*step);
        }
        console.say("  Unknown answer.");
    }
}

pub fn ask_installation_id(
    hosts: &SetupHosts<'_>,
    console: &mut dyn Console,
    app_id: NonZeroU64,
    pem: &[u8],
) -> Choice<NonZeroU64> {
    console.say("Step installation-id: the installation of the App on the account.");
    let suggested_default = hosts.defaults.installation_id_for(app_id);
    loop {
        match hosts.discovery.list_installations(app_id, pem, hosts.abort) {
            Ok(found) => {
                for item in &found {
                    let problem = item.problem.as_deref().map(|p| format!(": {p}"));
                    console.say(&format!(
                        "  {} ({}){}",
                        item.id,
                        item.account,
                        problem.unwrap_or_default()
                    ));
                }
                let usable: Vec<NonZeroU64> = found
                    .iter()
                    .filter(|item| item.problem.is_none())
                    .map(|item| item.id)
                    .collect();
                if usable.is_empty() {
                    let slug = hosts.defaults.app_slug.as_deref().unwrap_or("<app-slug>");
                    console.say(&format!(
                        "  No usable installation. Install the App: \
                         https://github.com/apps/{slug}/installations/new"
                    ));
                    if ask_line(console, "Press Enter to look again, or skip: ").is_none() {
                        return Choice::Paused;
                    }
                    continue;
                }
                let suggested = match usable.as_slice() {
                    [only] => Some(*only),
                    _ => suggested_default.filter(|id| usable.contains(id)),
                };
                let Some(id) = ask_id(console, "Installation ID", suggested) else {
                    return Choice::Paused;
                };
                if usable.contains(&id) {
                    return Choice::Value(id);
                }
                console.say(&format!(
                    "  {id} is not a usable installation of App {app_id}."
                ));
            }
            Err(DiscoveryError::Rejected(reason)) => {
                let redo = [SetupStep::AppId, SetupStep::Credential];
                match ask_after_rejection(console, &reason, &redo) {
                    Choice::Value(()) => {}
                    Choice::Paused => return Choice::Paused,
                    Choice::Redo(step) => return Choice::Redo(step),
                }
            }
            Err(err @ DiscoveryError::Unavailable(_)) => {
                console.say(&format!("  {err}"));
                let hint = suggested_default.map(|id| format!(", default {id}"));
                let prompt = format!(
                    "Installation ID to use without the API{}; Enter retries (or skip): ",
                    hint.unwrap_or_default()
                );
                let Some(line) = ask_line(console, &prompt) else {
                    return Choice::Paused;
                };
                if !line.is_empty() {
                    match parse_nonzero_id(&line) {
                        Ok(id) => return Choice::Value(id),
                        Err(message) => console.say(&format!("  {message}")),
                    }
                }
            }
        }
    }
}

pub fn ask_repos(
    hosts: &SetupHosts<'_>,
    console: &mut dyn Console,
    app_id: NonZeroU64,
    installation_id: NonZeroU64,
    pem: &[u8],
) -> Choice<Vec<RepoKey>> {
    console.say("Step config: the private repositories that this host serves.");
    loop {
        let found =
            match hosts
                .discovery
                .list_private_repos(app_id, installation_id, pem, hosts.abort)
            {
                Ok(found) => found,
                Err(DiscoveryError::Rejected(reason)) => {
                    let redo = [SetupStep::InstallationId, SetupStep::Credential];
                    match ask_after_rejection(console, &reason, &redo) {
                        Choice::Value(()) => continue,
                        Choice::Paused => return Choice::Paused,
                        Choice::Redo(step) => return Choice::Redo(step),
                    }
                }
                Err(err @ DiscoveryError::Unavailable(_)) => {
                    console.say(&format!("  {err}"));
                    Vec::new()
                }
            };
        if found.is_empty() {
            console.say(&format!(
                "  No private repository found. Add repositories at \
                 https://github.com/settings/installations/{installation_id}"
            ));
        }
        for (index, repo) in found.iter().enumerate() {
            console.say(&format!("  {}. {repo}", index + 1));
        }
        let prompt = if found.is_empty() {
            "Enter to look again, or owner/name[,owner/name] (or skip): "
        } else {
            "Repositories: all, numbers such as 1,3, or owner/name [all] (or skip): "
        };
        let Some(line) = ask_line(console, prompt) else {
            return Choice::Paused;
        };
        if found.is_empty() && line.is_empty() {
            continue;
        }
        match parse_repo_selection(&line, &found) {
            Ok(repos) => return Choice::Value(repos),
            Err(message) => console.say(&format!("  {message}")),
        }
    }
}

pub fn ask_hostname_tag(console: &mut dyn Console, default_tag: &str) -> Option<String> {
    let prompt = format!("Runner hostname tag [{default_tag}] (or skip): ");
    loop {
        let line = ask_line(console, &prompt)?;
        let tag = if line.is_empty() {
            default_tag.to_owned()
        } else {
            line
        };
        match validate_hostname_tag(&tag) {
            Ok(()) => return Some(tag),
            Err(err) => console.say(&format!("  {err}")),
        }
    }
}

#[must_use]
pub fn build_config(
    base: Option<&Config>,
    defaults: &SetupDefaults,
    app_id: NonZeroU64,
    installation_id: NonZeroU64,
    repos: Vec<RepoKey>,
    hostname_tag: String,
) -> Config {
    let auth = AuthConfig::GithubApp {
        app_id: app_id.get(),
        installation_id: installation_id.get(),
        credential_name: DEFAULT_CREDENTIAL_NAME.to_owned(),
    };
    match base {
        Some(base) => Config {
            hostname_tag,
            auth,
            repos,
            ..base.clone()
        },
        None => Config::with_defaults(hostname_tag, defaults.runner_labels.clone(), auth, repos),
    }
}
