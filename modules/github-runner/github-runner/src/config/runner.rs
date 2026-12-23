use std::{collections::BTreeSet, fmt, fs, path::Path};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

pub const STANDARD_RUNNER_LABELS: &[&str] = &[
    "self-hosted",
    "linux",
    "x64",
    "x86_64",
    "arm64",
    "arm",
    "windows",
    "macos",
];

pub const DEFAULT_CREDENTIAL_NAME: &str = "github-auth";

const MIN_POLL_INTERVAL_SECS: u64 = 5;
const MAX_POLL_INTERVAL_SECS: u64 = 3600;
const MIN_QUEUED_FALLBACK_SECS: u64 = 15;
const MAX_QUEUED_FALLBACK_SECS: u64 = 86_400;
const DEFAULT_FIRST_VM_CPU_PERCENT: u32 = 50;
const MIN_IDLE_WINDOW_SECS: u64 = 10;
const MAX_IDLE_WINDOW_SECS: u64 = 3600;
const MIN_QUEUE_DEADLINE_SECS: u64 = 3600;
const MAX_QUEUE_DEADLINE_SECS: u64 = 82_800;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct RepoKey {
    pub owner: String,
    pub name: String,
}

impl RepoKey {
    /// Parses `owner/name`, each part a valid repository slug.
    pub fn parse(input: &str) -> Result<Self, String> {
        let Some((owner, name)) = input.split_once('/') else {
            return Err(format!("'{input}' is not owner/name"));
        };
        if !is_valid_slug(owner) || !is_valid_slug(name) {
            return Err(format!("'{input}' is not a valid owner/name"));
        }
        Ok(Self {
            owner: owner.to_owned(),
            name: name.to_owned(),
        })
    }
}

impl fmt::Display for RepoKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.owner, self.name)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AuthConfig {
    GithubApp {
        app_id: u64,
        installation_id: u64,
        credential_name: String,
    },
    Pat {
        credential_name: String,
    },
}

impl AuthConfig {
    #[must_use]
    pub fn credential_name(&self) -> &str {
        match self {
            Self::GithubApp {
                credential_name, ..
            }
            | Self::Pat { credential_name } => credential_name,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub hostname_tag: String,
    #[serde(default = "default_max_concurrent_vms")]
    pub max_concurrent_vms: usize,
    #[serde(default = "default_poll_interval_secs")]
    pub poll_interval_secs: u64,
    #[serde(default = "default_queued_fallback_secs")]
    pub queued_fallback_secs: u64,
    #[serde(default = "default_host_reserve_mib")]
    pub host_reserve_mib: u64,
    #[serde(default = "default_min_free_disk_gib")]
    pub min_free_disk_gib: u64,
    #[serde(default = "default_runner_labels")]
    pub runner_labels: Vec<String>,
    #[serde(default = "default_idle_cpu_percent")]
    pub idle_cpu_percent: u32,
    #[serde(default = "default_idle_cpu_peak_percent")]
    pub idle_cpu_peak_percent: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_vm_cpu_percent: Option<u32>,
    #[serde(default = "default_idle_window_secs")]
    pub idle_window_secs: u64,
    #[serde(default = "default_queue_deadline_secs")]
    pub queue_deadline_secs: u64,
    pub auth: AuthConfig,
    pub repos: Vec<RepoKey>,
}

fn default_max_concurrent_vms() -> usize {
    2
}

fn default_poll_interval_secs() -> u64 {
    15
}

fn default_queued_fallback_secs() -> u64 {
    90
}

fn default_host_reserve_mib() -> u64 {
    4096
}

fn default_min_free_disk_gib() -> u64 {
    25
}

fn default_idle_cpu_percent() -> u32 {
    40
}

fn default_idle_cpu_peak_percent() -> u32 {
    50
}

fn default_idle_window_secs() -> u64 {
    30
}

fn default_queue_deadline_secs() -> u64 {
    72_000
}

fn default_runner_labels() -> Vec<String> {
    vec![
        "self-hosted".to_owned(),
        "linux".to_owned(),
        "x64".to_owned(),
        "aegis-vm".to_owned(),
    ]
}

impl Config {
    #[must_use]
    pub fn with_defaults(
        hostname_tag: String,
        runner_labels: Option<Vec<String>>,
        auth: AuthConfig,
        repos: Vec<RepoKey>,
    ) -> Self {
        Self {
            hostname_tag,
            max_concurrent_vms: default_max_concurrent_vms(),
            poll_interval_secs: default_poll_interval_secs(),
            queued_fallback_secs: default_queued_fallback_secs(),
            host_reserve_mib: default_host_reserve_mib(),
            min_free_disk_gib: default_min_free_disk_gib(),
            runner_labels: runner_labels.unwrap_or_else(default_runner_labels),
            idle_cpu_percent: default_idle_cpu_percent(),
            idle_cpu_peak_percent: default_idle_cpu_peak_percent(),
            first_vm_cpu_percent: None,
            idle_window_secs: default_idle_window_secs(),
            queue_deadline_secs: default_queue_deadline_secs(),
            auth,
            repos,
        }
    }

    /// The average CPU use below which the first VM may start.
    #[must_use]
    pub fn first_vm_limit_percent(&self) -> u32 {
        self.first_vm_cpu_percent
            .unwrap_or_else(|| self.idle_cpu_percent.max(DEFAULT_FIRST_VM_CPU_PERCENT))
    }

    pub fn to_toml_pretty(&self) -> Result<String> {
        self.validate()?;
        toml::to_string_pretty(self).context("failed to serialize config TOML")
    }

    pub fn from_file(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path)
            .with_context(|| format!("failed to read config {}", path.display()))?;
        Self::from_toml(&raw)
    }

    pub fn from_toml(raw: &str) -> Result<Self> {
        let config: Self = toml::from_str(raw).context("failed to parse config TOML")?;
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&self) -> Result<()> {
        validate_hostname_tag(&self.hostname_tag)?;
        if self.max_concurrent_vms == 0 || self.max_concurrent_vms > 64 {
            bail!("max_concurrent_vms must be between 1 and 64");
        }
        if !(MIN_POLL_INTERVAL_SECS..=MAX_POLL_INTERVAL_SECS).contains(&self.poll_interval_secs) {
            bail!(
                "poll_interval_secs must be between {MIN_POLL_INTERVAL_SECS} and {MAX_POLL_INTERVAL_SECS}"
            );
        }
        if !(MIN_QUEUED_FALLBACK_SECS..=MAX_QUEUED_FALLBACK_SECS)
            .contains(&self.queued_fallback_secs)
        {
            bail!(
                "queued_fallback_secs must be between {MIN_QUEUED_FALLBACK_SECS} and {MAX_QUEUED_FALLBACK_SECS}"
            );
        }
        self.validate_idle()?;
        validate_runner_labels(&self.runner_labels)?;
        validate_auth(&self.auth)?;
        validate_repos(&self.repos)?;
        Ok(())
    }

    fn validate_idle(&self) -> Result<()> {
        if !(1..=100).contains(&self.idle_cpu_percent) {
            bail!("idle_cpu_percent must be between 1 and 100");
        }
        if !(self.idle_cpu_percent..=100).contains(&self.idle_cpu_peak_percent) {
            bail!("idle_cpu_peak_percent must be between idle_cpu_percent and 100");
        }
        if !(self.idle_cpu_percent..=100).contains(&self.first_vm_limit_percent()) {
            bail!("first_vm_cpu_percent must be between idle_cpu_percent and 100");
        }
        if !(MIN_IDLE_WINDOW_SECS..=MAX_IDLE_WINDOW_SECS).contains(&self.idle_window_secs) {
            bail!(
                "idle_window_secs must be between {MIN_IDLE_WINDOW_SECS} and {MAX_IDLE_WINDOW_SECS}"
            );
        }
        if !(MIN_QUEUE_DEADLINE_SECS..=MAX_QUEUE_DEADLINE_SECS).contains(&self.queue_deadline_secs)
        {
            bail!(
                "queue_deadline_secs must be between {MIN_QUEUE_DEADLINE_SECS} and {MAX_QUEUE_DEADLINE_SECS}"
            );
        }
        Ok(())
    }
}

pub fn validate_hostname_tag(tag: &str) -> Result<()> {
    if tag.is_empty()
        || tag.len() > 32
        || !tag
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        bail!("hostname_tag must be 1..=32 ASCII alphanumeric, '-' or '_' characters");
    }
    Ok(())
}

fn validate_runner_labels(labels: &[String]) -> Result<()> {
    if labels.is_empty() {
        bail!("runner_labels must not be empty");
    }
    let mut has_self_hosted = false;
    let mut has_custom = false;
    for label in labels {
        if label.trim().is_empty() {
            bail!("runner_labels must not contain blank labels");
        }
        if label.eq_ignore_ascii_case("self-hosted") {
            has_self_hosted = true;
        }
        if !is_standard_label(label) {
            has_custom = true;
        }
    }
    if !has_self_hosted {
        bail!("runner_labels must include 'self-hosted'");
    }
    if !has_custom {
        bail!("runner_labels must include at least one custom label");
    }
    Ok(())
}

#[must_use]
pub fn is_standard_label(label: &str) -> bool {
    STANDARD_RUNNER_LABELS
        .iter()
        .any(|standard| label.eq_ignore_ascii_case(standard))
}

fn validate_auth(auth: &AuthConfig) -> Result<()> {
    let name = auth.credential_name();
    if name.is_empty() || name == "." || name == ".." || name.contains('/') || name.contains('\0') {
        bail!("auth.credential_name must be a single safe filename");
    }
    if let AuthConfig::GithubApp {
        app_id,
        installation_id,
        ..
    } = auth
    {
        if *app_id == 0 {
            bail!("auth.app_id must be greater than 0");
        }
        if *installation_id == 0 {
            bail!("auth.installation_id must be greater than 0");
        }
    }
    Ok(())
}

fn validate_repos(repos: &[RepoKey]) -> Result<()> {
    if repos.is_empty() {
        bail!("at least one [[repos]] entry is required");
    }
    let mut seen = BTreeSet::new();
    for repo in repos {
        if !is_valid_slug(&repo.owner) || !is_valid_slug(&repo.name) {
            bail!("invalid repository slug '{repo}'");
        }
        let normalized = format!(
            "{}/{}",
            repo.owner.to_ascii_lowercase(),
            repo.name.to_ascii_lowercase()
        );
        if !seen.insert(normalized) {
            bail!("duplicate repository entry '{repo}'");
        }
    }
    Ok(())
}

fn is_valid_slug(segment: &str) -> bool {
    !segment.is_empty()
        && segment != "."
        && segment != ".."
        && segment
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}
