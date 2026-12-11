use std::{
    cell::RefCell,
    collections::{BTreeMap, VecDeque},
    num::NonZeroU64,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::Duration,
};

use anyhow::{Result, anyhow, bail};
use github_runner::{
    config::{AuthConfig, Config, DEFAULT_CREDENTIAL_NAME, RepoKey},
    setup::{
        github_discovery::{DiscoveryError, Installation},
        host::{ImageBuild, SetupDiscovery, SetupRuntime, SetupStore},
        prompt::{Console, PromptAnswer},
        state::{
            CredentialState, DraftFile, HostConfigState, ServiceState, SetupDefaults, SetupDraft,
            SetupProbe,
        },
        steps::SetupHosts,
    },
};

pub const KEY_A: &[u8] = b"-----BEGIN RSA PRIVATE KEY-----\nkey-a\n";
pub const KEY_B: &[u8] = b"-----BEGIN RSA PRIVATE KEY-----\nkey-b\n";

pub fn empty<T>() -> Vec<T> {
    Vec::new()
}

pub fn nz(value: u64) -> NonZeroU64 {
    NonZeroU64::new(value).unwrap()
}

pub fn repo(owner: &str, name: &str) -> RepoKey {
    RepoKey {
        owner: owner.to_owned(),
        name: name.to_owned(),
    }
}

pub fn app_config(app_id: u64, installation_id: u64) -> Config {
    let auth = AuthConfig::GithubApp {
        app_id,
        installation_id,
        credential_name: DEFAULT_CREDENTIAL_NAME.to_owned(),
    };
    Config::with_defaults("oldhost".to_owned(), None, auth, vec![repo("o", "a")])
}

pub fn pat_config() -> Config {
    let auth = AuthConfig::Pat {
        credential_name: DEFAULT_CREDENTIAL_NAME.to_owned(),
    };
    Config::with_defaults("pathost".to_owned(), None, auth, vec![repo("o", "a")])
}

pub fn defaults() -> SetupDefaults {
    SetupDefaults {
        owner: Some("o".to_owned()),
        app_slug: Some("test-app".to_owned()),
        app_id: Some(nz(7)),
        installation_id: Some(nz(9)),
        runner_labels: None,
    }
}

pub struct FakeState {
    pub missing_prereqs: Vec<String>,
    pub config: HostConfigState,
    pub draft: DraftFile,
    pub credential: Option<Vec<u8>>,
    pub drift: Vec<String>,
    pub base_image: bool,
    pub service: ServiceState,
    pub pem_files: BTreeMap<String, Vec<u8>>,
    pub writes: Vec<String>,
    pub image_result: ImageBuild,
    pub ready_result: bool,
    pub service_after_activate: ServiceState,
    pub activations: Vec<bool>,
    pub active_vms: Vec<String>,
    pub installations: Vec<Installation>,
    pub installation_errors: VecDeque<DiscoveryError>,
    pub repos: Vec<RepoKey>,
    pub repo_errors: VecDeque<DiscoveryError>,
    pub verify_errors: VecDeque<DiscoveryError>,
    pub discovery_keys: Vec<Vec<u8>>,
}

impl Default for FakeState {
    fn default() -> Self {
        Self {
            missing_prereqs: Vec::new(),
            config: HostConfigState::Missing,
            draft: DraftFile::Missing,
            credential: None,
            drift: Vec::new(),
            base_image: false,
            service: ServiceState::NeedsActivation { running: false },
            pem_files: BTreeMap::from([
                ("/keys/a.pem".to_owned(), KEY_A.to_vec()),
                ("/keys/b.pem".to_owned(), KEY_B.to_vec()),
            ]),
            writes: Vec::new(),
            image_result: ImageBuild::Built,
            ready_result: true,
            service_after_activate: ServiceState::Starting,
            activations: Vec::new(),
            active_vms: Vec::new(),
            installations: vec![Installation {
                id: nz(9),
                account: "o".to_owned(),
                problem: None,
            }],
            installation_errors: VecDeque::new(),
            repos: vec![repo("o", "a"), repo("o", "b")],
            repo_errors: VecDeque::new(),
            verify_errors: VecDeque::new(),
            discovery_keys: Vec::new(),
        }
    }
}

impl FakeState {
    pub fn configured() -> Self {
        Self {
            config: HostConfigState::Valid(app_config(7, 9)),
            credential: Some(KEY_A.to_vec()),
            base_image: true,
            service: ServiceState::Healthy,
            ..Self::default()
        }
    }

    pub fn with_draft(app_id: Option<u64>, installation_id: Option<u64>) -> Self {
        Self {
            draft: DraftFile::Valid(SetupDraft {
                app_id: app_id.map(nz),
                installation_id: installation_id.map(nz),
                ..SetupDraft::default()
            }),
            ..Self::default()
        }
    }
}

#[derive(Default)]
pub struct FakeHost {
    pub state: RefCell<FakeState>,
}

impl FakeHost {
    pub fn new(state: FakeState) -> Self {
        Self {
            state: RefCell::new(state),
        }
    }

    pub fn writes(&self) -> Vec<String> {
        self.state.borrow().writes.clone()
    }

    pub fn config(&self) -> Option<Config> {
        match &self.state.borrow().config {
            HostConfigState::Valid(config) => Some(config.clone()),
            _ => None,
        }
    }

    pub fn draft(&self) -> DraftFile {
        self.state.borrow().draft.clone()
    }
}

fn is_key(bytes: &[u8]) -> bool {
    bytes.starts_with(b"-----BEGIN")
}

impl SetupStore for FakeHost {
    fn probe(&self) -> Result<SetupProbe> {
        let state = self.state.borrow();
        let pat = matches!(
            &state.config,
            HostConfigState::Valid(config) if matches!(config.auth, AuthConfig::Pat { .. })
        );
        let credential = match &state.credential {
            None => CredentialState::Missing,
            Some(bytes) if is_key(bytes) || (pat && !bytes.is_empty()) => CredentialState::Valid,
            Some(_) => CredentialState::Invalid("not a key".to_owned()),
        };
        Ok(SetupProbe {
            missing_prereqs: state.missing_prereqs.clone(),
            config: state.config.clone(),
            draft: state.draft.clone(),
            credential_present: state.credential.is_some(),
            credential,
            drift: state.drift.clone(),
            base_image_present: state.base_image,
            service: state.service,
        })
    }

    fn repair_drift(&self, probe: &SetupProbe) -> Result<Vec<String>> {
        let mut state = self.state.borrow_mut();
        for path in &probe.drift {
            state.writes.push(format!("repair {path}"));
        }
        state.drift.clear();
        Ok(probe
            .drift
            .iter()
            .map(|path| format!("repaired the owner and mode of {path}"))
            .collect())
    }

    fn save_draft(&self, draft: &SetupDraft) -> Result<()> {
        let mut state = self.state.borrow_mut();
        state.draft = DraftFile::Valid(draft.clone());
        state.writes.push("draft".to_owned());
        Ok(())
    }

    fn remove_draft(&self) -> Result<bool> {
        let mut state = self.state.borrow_mut();
        let existed = state.draft != DraftFile::Missing;
        state.draft = DraftFile::Missing;
        if existed {
            state.writes.push("remove draft".to_owned());
        }
        Ok(existed)
    }

    fn read_credential(&self) -> Result<Vec<u8>> {
        self.state
            .borrow()
            .credential
            .clone()
            .ok_or_else(|| anyhow!("no credential"))
    }

    fn read_plaintext_pem(&self, input: &str) -> Result<(PathBuf, Vec<u8>)> {
        match self.state.borrow().pem_files.get(input) {
            Some(bytes) => Ok((PathBuf::from(input), bytes.clone())),
            None => bail!("{input}: no such key file"),
        }
    }

    fn commit_auth_and_config(&self, pem: Option<&[u8]>, config: Option<&Config>) -> Result<()> {
        let mut state = self.state.borrow_mut();
        let mut parts = Vec::new();
        if let Some(pem) = pem {
            state.credential = Some(pem.to_vec());
            parts.push("credential");
        }
        if let Some(config) = config {
            config.validate()?;
            state.config = HostConfigState::Valid(config.clone());
            parts.push("config");
        }
        if state.service.is_running() {
            state.service = ServiceState::Outdated;
        }
        state.writes.push(format!("commit {}", parts.join("+")));
        Ok(())
    }

    fn delete_plaintext_pem(&self, path: &Path) -> Result<String> {
        let mut state = self.state.borrow_mut();
        state.writes.push(format!("delete {}", path.display()));
        Ok(format!("deleted {}", path.display()))
    }
}

impl SetupRuntime for FakeHost {
    fn build_base_image(&self, force: bool, _abort: &AtomicBool) -> Result<ImageBuild> {
        let mut state = self.state.borrow_mut();
        state.writes.push(format!("image force={force}"));
        if state.image_result == ImageBuild::Built {
            state.base_image = true;
        }
        Ok(state.image_result)
    }

    fn activate_service(&self, restart: bool) -> Result<()> {
        let mut state = self.state.borrow_mut();
        state.activations.push(restart);
        state.service = state.service_after_activate;
        Ok(())
    }

    fn poll_service_ready(&self, _timeout: Duration, _abort: &AtomicBool) -> Result<bool> {
        let mut state = self.state.borrow_mut();
        if state.ready_result {
            state.service = ServiceState::Healthy;
        }
        Ok(state.ready_result)
    }

    fn list_active_vm_units(&self) -> Result<Vec<String>> {
        Ok(self.state.borrow().active_vms.clone())
    }

    fn default_hostname_tag(&self) -> String {
        "testhost".to_owned()
    }
}

impl SetupDiscovery for FakeHost {
    fn list_installations(
        &self,
        _app_id: NonZeroU64,
        pem: &[u8],
        _abort: &AtomicBool,
    ) -> Result<Vec<Installation>, DiscoveryError> {
        let mut state = self.state.borrow_mut();
        state.discovery_keys.push(pem.to_vec());
        match state.installation_errors.pop_front() {
            Some(err) => Err(err),
            None => Ok(state.installations.clone()),
        }
    }

    fn list_private_repos(
        &self,
        _app_id: NonZeroU64,
        _installation_id: NonZeroU64,
        pem: &[u8],
        _abort: &AtomicBool,
    ) -> Result<Vec<RepoKey>, DiscoveryError> {
        let mut state = self.state.borrow_mut();
        state.discovery_keys.push(pem.to_vec());
        match state.repo_errors.pop_front() {
            Some(err) => Err(err),
            None => Ok(state.repos.clone()),
        }
    }

    fn verify_repos_and_preflight(
        &self,
        _config: &Config,
        _pem: &[u8],
        _abort: &AtomicBool,
    ) -> Result<(), DiscoveryError> {
        match self.state.borrow_mut().verify_errors.pop_front() {
            Some(err) => Err(err),
            None => Ok(()),
        }
    }
}

pub struct ScriptedConsole {
    answers: VecDeque<PromptAnswer>,
    pub prompts: Vec<String>,
    pub output: Vec<String>,
}

impl ScriptedConsole {
    pub fn lines(answers: &[&str]) -> Self {
        Self {
            answers: answers
                .iter()
                .map(|line| PromptAnswer::Line((*line).to_owned()))
                .collect(),
            prompts: Vec::new(),
            output: Vec::new(),
        }
    }

    pub fn then(mut self, answer: PromptAnswer) -> Self {
        self.answers.push_back(answer);
        self
    }

    pub fn said(&self, needle: &str) -> bool {
        self.output.iter().any(|line| line.contains(needle))
    }

    pub fn remaining(&self) -> usize {
        self.answers.len()
    }
}

impl Console for ScriptedConsole {
    fn say(&mut self, text: &str) {
        self.output.push(text.to_owned());
    }

    fn ask(&mut self, prompt: &str) -> PromptAnswer {
        self.prompts.push(prompt.to_owned());
        self.answers.pop_front().unwrap_or(PromptAnswer::Eof)
    }
}

pub static NO_ABORT: AtomicBool = AtomicBool::new(false);

pub fn hosts<'a>(host: &'a FakeHost, defaults: &'a SetupDefaults) -> SetupHosts<'a> {
    SetupHosts {
        store: host,
        runtime: host,
        discovery: host,
        defaults,
        abort: &NO_ABORT,
    }
}
