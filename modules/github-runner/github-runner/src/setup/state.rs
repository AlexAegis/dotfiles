use std::num::NonZeroU64;

use serde::{Deserialize, Serialize};

use crate::{
    config::{AuthConfig, Config},
    runtime_state::{StatusFile, StatusMode, trusted_snapshot},
    systemd_units::{ServiceStatus, UnitActiveState},
};

pub const DRAFT_FORMAT_VERSION: u32 = 1;

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupDefaults {
    pub owner: Option<String>,
    pub app_slug: Option<String>,
    pub app_id: Option<NonZeroU64>,
    pub installation_id: Option<NonZeroU64>,
    pub runner_labels: Option<Vec<String>>,
}

impl SetupDefaults {
    #[must_use]
    pub fn installation_id_for(&self, app_id: NonZeroU64) -> Option<NonZeroU64> {
        if self.app_id == Some(app_id) {
            self.installation_id
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetupDraft {
    pub format_version: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app_id: Option<NonZeroU64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installation_id: Option<NonZeroU64>,
}

impl Default for SetupDraft {
    fn default() -> Self {
        Self {
            format_version: DRAFT_FORMAT_VERSION,
            app_id: None,
            installation_id: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DraftFile {
    Missing,
    Valid(SetupDraft),
    Corrupt(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostConfigState {
    Missing,
    Valid(Config),
    Invalid(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CredentialState {
    Missing,
    Valid,
    Invalid(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceState {
    Healthy,
    Starting,
    NeedsActivation { running: bool },
    Outdated,
}

impl ServiceState {
    #[must_use]
    pub const fn is_running(self) -> bool {
        matches!(
            self,
            Self::Healthy
                | Self::Starting
                | Self::Outdated
                | Self::NeedsActivation { running: true }
        )
    }
}

#[must_use]
pub fn classify_service(
    enabled: bool,
    unit: &ServiceStatus,
    status: &StatusFile,
    inputs_changed_since_start: bool,
) -> ServiceState {
    let running = matches!(
        unit.active_state,
        UnitActiveState::Active | UnitActiveState::Activating
    ) && unit.main_pid != 0;
    if running && inputs_changed_since_start {
        return ServiceState::Outdated;
    }
    if !enabled || !running {
        return ServiceState::NeedsActivation { running };
    }
    match trusted_snapshot(status, unit.main_pid) {
        Ok(snapshot)
            if snapshot.mode != StatusMode::Starting
                && unit.active_state == UnitActiveState::Active =>
        {
            ServiceState::Healthy
        }
        _ => ServiceState::Starting,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupProbe {
    pub missing_prereqs: Vec<String>,
    pub config: HostConfigState,
    pub draft: DraftFile,
    pub credential_present: bool,
    pub credential: CredentialState,
    pub drift: Vec<String>,
    pub base_image_present: bool,
    pub service: ServiceState,
}

impl SetupProbe {
    #[must_use]
    pub fn valid_config(&self) -> Option<&Config> {
        match &self.config {
            HostConfigState::Valid(config) => Some(config),
            _ => None,
        }
    }

    #[must_use]
    pub fn draft(&self) -> SetupDraft {
        match &self.draft {
            DraftFile::Valid(draft) => draft.clone(),
            DraftFile::Missing | DraftFile::Corrupt(_) => SetupDraft::default(),
        }
    }

    #[must_use]
    pub fn is_pat(&self) -> bool {
        self.valid_config()
            .is_some_and(|config| matches!(config.auth, AuthConfig::Pat { .. }))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SetupStep {
    AppId,
    Credential,
    InstallationId,
    Config,
    Image,
    Service,
}

impl SetupStep {
    pub const ALL: [Self; 6] = [
        Self::AppId,
        Self::Credential,
        Self::InstallationId,
        Self::Config,
        Self::Image,
        Self::Service,
    ];

    #[must_use]
    pub const fn cli_name(self) -> &'static str {
        match self {
            Self::AppId => "app-id",
            Self::Credential => "credential",
            Self::InstallationId => "installation-id",
            Self::Config => "config",
            Self::Image => "image",
            Self::Service => "service",
        }
    }

    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|step| step.cli_name() == name)
    }

    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::AppId => "GitHub App ID",
            Self::Credential => "encrypted GitHub App private key",
            Self::InstallationId => "GitHub App installation ID",
            Self::Config => "/etc/aegis-runner/config.toml",
            Self::Image => "Ubuntu 26.04 base image",
            Self::Service => "aegis-runner.service",
        }
    }

    #[must_use]
    pub const fn is_app_only(self) -> bool {
        matches!(
            self,
            Self::AppId | Self::Credential | Self::InstallationId | Self::Config
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SetupStatus {
    PrereqsMissing(Vec<String>),
    CorruptConfig(String),
    CorruptDraft(String),
    PatCredentialMissing(String),
    Pending(SetupStep),
    Starting,
    Complete,
}

impl SetupStatus {
    #[must_use]
    pub const fn is_error(&self) -> bool {
        matches!(
            self,
            Self::PrereqsMissing(_)
                | Self::CorruptConfig(_)
                | Self::CorruptDraft(_)
                | Self::PatCredentialMissing(_)
        )
    }
}

#[must_use]
pub fn evaluate_setup(probe: &SetupProbe) -> SetupStatus {
    if !probe.missing_prereqs.is_empty() {
        return SetupStatus::PrereqsMissing(probe.missing_prereqs.clone());
    }
    match &probe.config {
        HostConfigState::Invalid(reason) => SetupStatus::CorruptConfig(reason.clone()),
        HostConfigState::Valid(config) => match (&probe.credential, &config.auth) {
            (CredentialState::Valid, _) => runtime_status(probe),
            (CredentialState::Missing, AuthConfig::Pat { .. }) => {
                SetupStatus::PatCredentialMissing("credential is missing".to_owned())
            }
            (CredentialState::Invalid(reason), AuthConfig::Pat { .. }) => {
                SetupStatus::PatCredentialMissing(reason.clone())
            }
            (_, AuthConfig::GithubApp { .. }) => SetupStatus::Pending(SetupStep::Credential),
        },
        HostConfigState::Missing => {
            if let DraftFile::Corrupt(reason) = &probe.draft {
                return SetupStatus::CorruptDraft(reason.clone());
            }
            let draft = probe.draft();
            if draft.app_id.is_none() {
                SetupStatus::Pending(SetupStep::AppId)
            } else if probe.credential != CredentialState::Valid {
                SetupStatus::Pending(SetupStep::Credential)
            } else if draft.installation_id.is_none() {
                SetupStatus::Pending(SetupStep::InstallationId)
            } else {
                SetupStatus::Pending(SetupStep::Config)
            }
        }
    }
}

fn runtime_status(probe: &SetupProbe) -> SetupStatus {
    if !probe.base_image_present {
        return SetupStatus::Pending(SetupStep::Image);
    }
    match probe.service {
        ServiceState::Healthy => SetupStatus::Complete,
        ServiceState::Starting => SetupStatus::Starting,
        ServiceState::Outdated | ServiceState::NeedsActivation { .. } => {
            SetupStatus::Pending(SetupStep::Service)
        }
    }
}

fn step_done(probe: &SetupProbe, step: SetupStep) -> bool {
    let config_valid = probe.valid_config().is_some();
    let draft = probe.draft();
    match step {
        SetupStep::AppId => config_valid || draft.app_id.is_some(),
        SetupStep::Credential => probe.credential == CredentialState::Valid,
        SetupStep::InstallationId => config_valid || draft.installation_id.is_some(),
        SetupStep::Config => config_valid,
        SetupStep::Image => probe.base_image_present,
        SetupStep::Service => probe.service == ServiceState::Healthy,
    }
}

#[must_use]
pub fn checklist(probe: &SetupProbe, status: &SetupStatus) -> Vec<String> {
    let mut next_marked = false;
    SetupStep::ALL
        .into_iter()
        .map(|step| {
            let marker = step_marker(probe, status, step, &mut next_marked);
            format!("  {marker:<10} {}: {}", step.cli_name(), step.title())
        })
        .collect()
}

fn step_marker(
    probe: &SetupProbe,
    status: &SetupStatus,
    step: SetupStep,
    next_marked: &mut bool,
) -> &'static str {
    let corrupt = match status {
        SetupStatus::CorruptConfig(_) => step == SetupStep::Config,
        SetupStatus::CorruptDraft(_) => step == SetupStep::AppId,
        SetupStatus::PatCredentialMissing(_) => step == SetupStep::Credential,
        _ => false,
    };
    let drift = match step {
        SetupStep::Config => probe.drift.iter().any(|path| path.ends_with("config.toml")),
        SetupStep::Credential => probe.drift.iter().any(|path| path.contains("credstore")),
        _ => false,
    };
    if corrupt {
        "[corrupt]"
    } else if step == SetupStep::Service && *status == SetupStatus::Starting {
        "[starting]"
    } else if step == SetupStep::Service && probe.service == ServiceState::Outdated {
        "[restart]"
    } else if step_done(probe, step) {
        if drift { "[drift]" } else { "[done]" }
    } else if *next_marked {
        "[pending]"
    } else {
        *next_marked = true;
        "[next]"
    }
}

#[must_use]
pub fn is_skip(input: &str) -> bool {
    input.trim().eq_ignore_ascii_case("skip")
}

pub fn parse_nonzero_id(input: &str) -> Result<NonZeroU64, String> {
    let trimmed = input.trim();
    trimmed
        .parse::<NonZeroU64>()
        .map_err(|_| format!("'{trimmed}' is not a positive integer ID"))
}

#[must_use]
pub fn parse_yes_no(input: &str, default: bool) -> Option<bool> {
    match input.trim().to_ascii_lowercase().as_str() {
        "" => Some(default),
        "y" | "yes" => Some(true),
        "n" | "no" => Some(false),
        _ => None,
    }
}
