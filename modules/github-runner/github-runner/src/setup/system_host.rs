use std::{
    fs,
    os::unix::fs::FileTypeExt,
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant, SystemTime},
};

use anyhow::{Context, Result, bail};
use jsonwebtoken::EncodingKey;
use rustix::process::{Pid, Signal, kill_process};

use crate::{
    config::Config,
    github::auth::GitHubAuth,
    runtime_state::{StatusFile, read_status},
    setup::{
        fs_store::{
            Ownership, PathCheck, StagedFile, changed_between, check_path, decrypt_credential,
            encrypt_credential, ensure_dir, expand_user_path, lookup_gid, needs_forced_build,
            read_config_state, read_draft, read_pem_file, remove_leftover_staged_files,
            remove_plaintext_key, repair_ownership, user_exists,
        },
        host::{ImageBuild, SetupPaths, SetupRuntime, SetupStore},
        repo_selection::sanitize_hostname_tag,
        state::{
            CredentialState, HostConfigState, ServiceState, SetupDraft, SetupProbe,
            classify_service,
        },
    },
    systemd_units::{
        FIREWALL_SERVICE_UNIT, SUPERVISOR_SERVICE_UNIT, SystemdUnitControl, UnitActiveState,
        UnitControl,
    },
};

const CTL_ACCOUNT: &str = "aegis-runner-ctl";
const VM_ACCOUNT: &str = "aegis-runner-vm";
const CREDSTORE_DIR: Ownership = Ownership {
    mode: 0o700,
    uid: 0,
    gid: 0,
};
const CREDENTIAL_FILE: Ownership = Ownership {
    mode: 0o400,
    uid: 0,
    gid: 0,
};
const DRAFT_FILE: Ownership = Ownership {
    mode: 0o600,
    uid: 0,
    gid: 0,
};
const READY_POLL_INTERVAL: Duration = Duration::from_millis(250);

pub struct SystemSetupHost {
    paths: SetupPaths,
    api_base: String,
    units: SystemdUnitControl,
}

impl SystemSetupHost {
    pub fn connect(paths: SetupPaths, api_base: &str) -> Result<Self> {
        Ok(Self {
            paths,
            api_base: api_base.to_owned(),
            units: SystemdUnitControl::connect_system()?,
        })
    }

    fn missing_prereqs(&self) -> Result<Vec<String>> {
        let mut missing = Vec::new();
        let kvm = &self.paths.kvm_device;
        if !fs::metadata(kvm).is_ok_and(|meta| meta.file_type().is_char_device()) {
            missing.push(format!("{} character device (KVM)", kvm.display()));
        }
        if !self.paths.supervisor_binary.is_file() {
            missing.push(format!(
                "{} (run pont -ex github-runner)",
                self.paths.supervisor_binary.display()
            ));
        }
        for account in [CTL_ACCOUNT, VM_ACCOUNT] {
            if !user_exists(account)? {
                missing.push(format!(
                    "system user {account} (run pont -ex github-runner)"
                ));
            }
        }
        match self.units.unit_status(FIREWALL_SERVICE_UNIT) {
            Ok(unit) if unit.active_state == UnitActiveState::Active => {}
            Ok(unit) => missing.push(format!(
                "{FIREWALL_SERVICE_UNIT} is {:?}, not active",
                unit.active_state
            )),
            Err(err) => missing.push(format!("{FIREWALL_SERVICE_UNIT}: {err:#}")),
        }
        Ok(missing)
    }

    fn probe_credential(
        &self,
        config: &HostConfigState,
        drift: &mut Vec<String>,
    ) -> Result<(bool, CredentialState)> {
        let dir = &self.paths.credstore_dir;
        match check_path(dir, true, CREDSTORE_DIR)? {
            PathCheck::Missing => return Ok((false, CredentialState::Missing)),
            PathCheck::Symlink | PathCheck::WrongType => {
                let reason = format!("{} is not a plain directory", dir.display());
                return Ok((true, CredentialState::Invalid(reason)));
            }
            PathCheck::Present { drift: true } => drift.push(dir.display().to_string()),
            PathCheck::Present { drift: false } => {}
        }
        let path = &self.paths.credential;
        match check_path(path, false, CREDENTIAL_FILE)? {
            PathCheck::Missing => return Ok((false, CredentialState::Missing)),
            PathCheck::Symlink | PathCheck::WrongType => {
                let reason = format!("{} is not a regular file", path.display());
                return Ok((true, CredentialState::Invalid(reason)));
            }
            PathCheck::Present { drift: true } => drift.push(path.display().to_string()),
            PathCheck::Present { drift: false } => {}
        }
        let plaintext = match decrypt_credential(path) {
            Ok(plaintext) => plaintext,
            Err(err) => return Ok((true, CredentialState::Invalid(format!("{err:#}")))),
        };
        let parsed = match config {
            HostConfigState::Valid(config) => {
                GitHubAuth::from_bytes(&config.auth, &plaintext, &self.api_base).map(|_| ())
            }
            HostConfigState::Missing | HostConfigState::Invalid(_) => {
                EncodingKey::from_rsa_pem(&plaintext)
                    .map(|_| ())
                    .context("stored credential is not an RSA private key PEM")
            }
        };
        Ok((
            true,
            parsed.map_or_else(
                |err| CredentialState::Invalid(format!("{err:#}")),
                |()| CredentialState::Valid,
            ),
        ))
    }

    fn service_state(&self) -> Result<ServiceState> {
        let enabled = Command::new("systemctl")
            .args(["is-enabled", "--quiet", SUPERVISOR_SERVICE_UNIT])
            .status()
            .is_ok_and(|status| status.success());
        let unit = self.units.unit_status(SUPERVISOR_SERVICE_UNIT)?;
        let changed = self.inputs_changed_since_start()?;
        Ok(classify_service(
            enabled,
            &unit,
            &self.status_file(),
            changed,
        ))
    }

    fn inputs_changed_since_start(&self) -> Result<bool> {
        let Some(started) = self.units.main_start_time(SUPERVISOR_SERVICE_UNIT)? else {
            return Ok(false);
        };
        Ok(changed_between(
            &[&self.paths.config, &self.paths.credential],
            started,
            SystemTime::now(),
        ))
    }

    fn status_file(&self) -> StatusFile {
        read_status(&self.paths.status_file)
            .unwrap_or_else(|err| StatusFile::Corrupt(format!("{err:#}")))
    }
}

fn config_ownership() -> Result<Option<Ownership>> {
    Ok(lookup_gid(CTL_ACCOUNT)?.map(|gid| Ownership {
        mode: 0o640,
        uid: 0,
        gid,
    }))
}

fn base_image_mtime(path: &Path) -> Option<SystemTime> {
    fs::symlink_metadata(path)
        .ok()
        .filter(|meta| meta.is_file() && meta.len() > 0)
        .and_then(|meta| meta.modified().ok())
}

fn run_systemctl(args: &[&str]) -> Result<()> {
    let status = Command::new("systemctl")
        .args(args)
        .status()
        .with_context(|| format!("failed to run systemctl {}", args.join(" ")))?;
    if !status.success() {
        bail!("systemctl {} failed ({status})", args.join(" "));
    }
    Ok(())
}

impl SetupStore for SystemSetupHost {
    fn probe(&self) -> Result<SetupProbe> {
        let missing_prereqs = self.missing_prereqs()?;
        let mut drift = Vec::new();
        let (config, config_drift) = match config_ownership()? {
            Some(ownership) => read_config_state(&self.paths.config, ownership)?,
            None => (HostConfigState::Missing, false),
        };
        if config_drift {
            drift.push(self.paths.config.display().to_string());
        }
        let (credential_present, credential) = self.probe_credential(&config, &mut drift)?;
        Ok(SetupProbe {
            missing_prereqs,
            config,
            draft: read_draft(&self.paths.draft)?,
            credential_present,
            credential,
            drift,
            base_image_present: base_image_mtime(&self.paths.base_image).is_some(),
            service: self.service_state()?,
        })
    }

    fn repair_drift(&self, probe: &SetupProbe) -> Result<Vec<String>> {
        let mut repaired = Vec::new();
        for target in [
            &self.paths.config,
            &self.paths.credential,
            &self.paths.draft,
        ] {
            for path in remove_leftover_staged_files(target)? {
                repaired.push(format!("removed the leftover {}", path.display()));
            }
        }
        for entry in &probe.drift {
            let path = PathBuf::from(entry);
            if path == self.paths.config {
                let ownership = config_ownership()?.context("group aegis-runner-ctl is missing")?;
                repair_ownership(&path, false, ownership)?;
            } else if path == self.paths.credstore_dir {
                repair_ownership(&path, true, CREDSTORE_DIR)?;
            } else if path == self.paths.credential {
                repair_ownership(&path, false, CREDENTIAL_FILE)?;
            } else {
                continue;
            }
            repaired.push(format!("repaired the owner and mode of {entry}"));
        }
        Ok(repaired)
    }

    fn save_draft(&self, draft: &SetupDraft) -> Result<()> {
        let encoded = toml::to_string(draft).context("failed to serialize setup draft")?;
        StagedFile::create(&self.paths.draft, encoded.as_bytes(), DRAFT_FILE)?.commit()
    }

    fn remove_draft(&self) -> Result<bool> {
        match fs::remove_file(&self.paths.draft) {
            Ok(()) => Ok(true),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(false),
            Err(err) => {
                Err(err).with_context(|| format!("failed to remove {}", self.paths.draft.display()))
            }
        }
    }

    fn read_credential(&self) -> Result<Vec<u8>> {
        let path = &self.paths.credential;
        if check_path(path, false, CREDENTIAL_FILE)? == PathCheck::Symlink {
            bail!("{} is a symlink; refusing to read it", path.display());
        }
        decrypt_credential(path)
    }

    fn read_plaintext_pem(&self, input: &str) -> Result<(PathBuf, Vec<u8>)> {
        let path = expand_user_path(input)?;
        let pem = read_pem_file(&path)?;
        Ok((path, pem))
    }

    fn commit_auth_and_config(&self, pem: Option<&[u8]>, config: Option<&Config>) -> Result<()> {
        let staged_credential = match pem {
            Some(pem) => {
                EncodingKey::from_rsa_pem(pem).context("not an RSA private key PEM")?;
                ensure_dir(&self.paths.credstore_dir, CREDSTORE_DIR)?;
                let encrypted = encrypt_credential(pem)?;
                Some(StagedFile::create(
                    &self.paths.credential,
                    &encrypted,
                    CREDENTIAL_FILE,
                )?)
            }
            None => None,
        };
        let staged_config = match config {
            Some(config) => {
                let encoded = config.to_toml_pretty()?;
                let ownership = config_ownership()?.context("group aegis-runner-ctl is missing")?;
                Some(StagedFile::create(
                    &self.paths.config,
                    encoded.as_bytes(),
                    ownership,
                )?)
            }
            None => None,
        };
        if let Some(staged) = staged_credential {
            staged.commit()?;
        }
        if let Some(staged) = staged_config {
            staged.commit()?;
        }
        Ok(())
    }

    fn delete_plaintext_pem(&self, path: &Path) -> Result<String> {
        remove_plaintext_key(path)
    }
}

impl SetupRuntime for SystemSetupHost {
    fn build_base_image(&self, force: bool, abort: &AtomicBool) -> Result<ImageBuild> {
        let before = base_image_mtime(&self.paths.base_image);
        let unusable = needs_forced_build(&self.paths.base_image);
        let mut command = Command::new(&self.paths.build_script);
        if force || unusable {
            command.arg("--force");
        }
        let mut child = command
            .spawn()
            .with_context(|| format!("failed to start {}", self.paths.build_script.display()))?;
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break status;
            }
            if abort.load(Ordering::Acquire) {
                let _ = kill_process(Pid::from_child(&child), Signal::TERM);
                let _ = child.wait();
                return Ok(ImageBuild::Aborted);
            }
            thread::sleep(Duration::from_millis(100));
        };
        if abort.load(Ordering::Acquire) {
            return Ok(ImageBuild::Aborted);
        }
        if !status.success() {
            bail!("build-base-image.sh failed ({status})");
        }
        let after = base_image_mtime(&self.paths.base_image);
        Ok(if after.is_some() && after != before {
            ImageBuild::Built
        } else {
            ImageBuild::Deferred
        })
    }

    fn activate_service(&self, restart: bool) -> Result<()> {
        run_systemctl(&["enable", SUPERVISOR_SERVICE_UNIT])?;
        let verb = if restart { "restart" } else { "start" };
        run_systemctl(&[verb, SUPERVISOR_SERVICE_UNIT])
    }

    fn poll_service_ready(&self, timeout: Duration, abort: &AtomicBool) -> Result<bool> {
        let deadline = Instant::now() + timeout;
        loop {
            let unit = self.units.unit_status(SUPERVISOR_SERVICE_UNIT)?;
            if unit.active_state == UnitActiveState::Failed {
                return Ok(false);
            }
            if classify_service(true, &unit, &self.status_file(), false) == ServiceState::Healthy {
                return Ok(true);
            }
            if Instant::now() >= deadline || abort.load(Ordering::Acquire) {
                return Ok(false);
            }
            thread::sleep(READY_POLL_INTERVAL);
        }
    }

    fn list_active_vm_units(&self) -> Result<Vec<String>> {
        self.units.list_active_vm_units()
    }

    fn default_hostname_tag(&self) -> String {
        fs::read_to_string("/proc/sys/kernel/hostname").map_or_else(
            |_| "workstation".to_owned(),
            |raw| sanitize_hostname_tag(&raw),
        )
    }
}
