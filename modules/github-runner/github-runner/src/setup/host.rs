use std::{
    num::NonZeroU64,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::Duration,
};

use anyhow::Result;

use crate::{
    config::{Config, RepoKey},
    setup::{
        github_discovery::{DiscoveryError, GitHubDiscovery, Installation},
        state::{SetupDraft, SetupProbe},
    },
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SetupPaths {
    pub config: PathBuf,
    pub defaults: PathBuf,
    pub draft: PathBuf,
    pub lock: PathBuf,
    pub credstore_dir: PathBuf,
    pub credential: PathBuf,
    pub base_image: PathBuf,
    pub status_file: PathBuf,
    pub supervisor_binary: PathBuf,
    pub build_script: PathBuf,
    pub kvm_device: PathBuf,
}

impl SetupPaths {
    #[must_use]
    pub fn system_default() -> Self {
        Self {
            config: PathBuf::from("/etc/aegis-runner/config.toml"),
            defaults: PathBuf::from("/etc/aegis-runner/setup-defaults.toml"),
            draft: PathBuf::from("/var/lib/aegis-runner/setup-state.toml"),
            lock: PathBuf::from("/var/lib/aegis-runner/.setup.lock"),
            credstore_dir: PathBuf::from("/etc/credstore.encrypted"),
            credential: PathBuf::from("/etc/credstore.encrypted/aegis-runner-github"),
            base_image: PathBuf::from("/var/lib/aegis-runner/images/base.qcow2"),
            status_file: PathBuf::from("/run/aegis-runner/status.json"),
            supervisor_binary: PathBuf::from("/usr/local/libexec/aegis-runner/aegis-runner"),
            build_script: PathBuf::from("/usr/local/libexec/aegis-runner/build-base-image.sh"),
            kvm_device: PathBuf::from("/dev/kvm"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageBuild {
    Built,
    Deferred,
    Aborted,
}

pub trait SetupStore {
    fn probe(&self) -> Result<SetupProbe>;
    fn repair_drift(&self, probe: &SetupProbe) -> Result<Vec<String>>;
    fn save_draft(&self, draft: &SetupDraft) -> Result<()>;
    fn remove_draft(&self) -> Result<bool>;
    fn read_credential(&self) -> Result<Vec<u8>>;
    fn read_plaintext_pem(&self, input: &str) -> Result<(PathBuf, Vec<u8>)>;
    fn commit_auth_and_config(&self, pem: Option<&[u8]>, config: Option<&Config>) -> Result<()>;
    fn delete_plaintext_pem(&self, path: &Path) -> Result<String>;
}

pub trait SetupRuntime {
    fn build_base_image(&self, force: bool, abort: &AtomicBool) -> Result<ImageBuild>;
    fn activate_service(&self, restart: bool) -> Result<()>;
    fn poll_service_ready(&self, timeout: Duration, abort: &AtomicBool) -> Result<bool>;
    fn list_active_vm_units(&self) -> Result<Vec<String>>;
    fn default_hostname_tag(&self) -> String;
}

pub trait SetupDiscovery {
    fn list_installations(
        &self,
        app_id: NonZeroU64,
        pem: &[u8],
        abort: &AtomicBool,
    ) -> Result<Vec<Installation>, DiscoveryError>;
    fn list_private_repos(
        &self,
        app_id: NonZeroU64,
        installation_id: NonZeroU64,
        pem: &[u8],
        abort: &AtomicBool,
    ) -> Result<Vec<RepoKey>, DiscoveryError>;
    fn verify_repos_and_preflight(
        &self,
        config: &Config,
        pem: &[u8],
        abort: &AtomicBool,
    ) -> Result<(), DiscoveryError>;
}

impl SetupDiscovery for GitHubDiscovery {
    fn list_installations(
        &self,
        app_id: NonZeroU64,
        pem: &[u8],
        abort: &AtomicBool,
    ) -> Result<Vec<Installation>, DiscoveryError> {
        Self::list_installations(self, app_id, pem, abort)
    }

    fn list_private_repos(
        &self,
        app_id: NonZeroU64,
        installation_id: NonZeroU64,
        pem: &[u8],
        abort: &AtomicBool,
    ) -> Result<Vec<RepoKey>, DiscoveryError> {
        Self::list_private_repos(self, app_id, installation_id, pem, abort)
    }

    fn verify_repos_and_preflight(
        &self,
        config: &Config,
        pem: &[u8],
        abort: &AtomicBool,
    ) -> Result<(), DiscoveryError> {
        Self::verify_repos_and_preflight(self, config, pem, abort)
    }
}
