use std::{
    env,
    fs::{self, DirBuilder, File, OpenOptions},
    io::{ErrorKind, Read, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, OpenOptionsExt},
    path::{Path, PathBuf},
    process::{self, Command, Stdio},
    thread,
    time::SystemTime,
};

use anyhow::{Context, Result, bail};
use jsonwebtoken::EncodingKey;
use rustix::fs::{FileType, Gid, Mode, OFlags, Uid};

use crate::{
    config::{Config, DEFAULT_CREDENTIAL_NAME},
    setup::state::{DraftFile, HostConfigState, SetupDefaults, SetupDraft},
};

pub const MAX_PEM_BYTES: u64 = 65_536;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ownership {
    pub mode: u32,
    pub uid: u32,
    pub gid: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PathCheck {
    Missing,
    Symlink,
    WrongType,
    Present { drift: bool },
}

pub fn check_path(path: &Path, want_dir: bool, expected: Ownership) -> Result<PathCheck> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(PathCheck::Missing),
        Err(err) => return Err(err).with_context(|| format!("failed to stat {}", path.display())),
    };
    let file_type = meta.file_type();
    if file_type.is_symlink() {
        return Ok(PathCheck::Symlink);
    }
    if (want_dir && !file_type.is_dir()) || (!want_dir && !file_type.is_file()) {
        return Ok(PathCheck::WrongType);
    }
    let drift = meta.mode() & 0o7777 != expected.mode
        || meta.uid() != expected.uid
        || meta.gid() != expected.gid;
    Ok(PathCheck::Present { drift })
}

pub fn repair_ownership(path: &Path, want_dir: bool, expected: Ownership) -> Result<()> {
    let kind = if want_dir {
        OFlags::DIRECTORY
    } else {
        OFlags::NONBLOCK
    };
    let fd = rustix::fs::open(
        path,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | kind,
        Mode::empty(),
    )
    .with_context(|| format!("failed to open {} without following links", path.display()))?;
    let stat = rustix::fs::fstat(&fd)?;
    let file_type = FileType::from_raw_mode(stat.st_mode);
    if (want_dir && !file_type.is_dir()) || (!want_dir && !file_type.is_file()) {
        bail!("{} changed type during repair", path.display());
    }
    rustix::fs::fchown(
        &fd,
        Some(Uid::from_raw(expected.uid)),
        Some(Gid::from_raw(expected.gid)),
    )
    .with_context(|| format!("failed to chown {}", path.display()))?;
    rustix::fs::fchmod(&fd, Mode::from_raw_mode(expected.mode))
        .with_context(|| format!("failed to chmod {}", path.display()))?;
    Ok(())
}

pub fn ensure_dir(path: &Path, expected: Ownership) -> Result<()> {
    match check_path(path, true, expected)? {
        PathCheck::Missing => {
            DirBuilder::new()
                .mode(expected.mode)
                .create(path)
                .with_context(|| format!("failed to create {}", path.display()))?;
            repair_ownership(path, true, expected)
        }
        PathCheck::Symlink => bail!("{} is a symlink; refusing to use it", path.display()),
        PathCheck::WrongType => bail!("{} is not a directory", path.display()),
        PathCheck::Present { drift: true } => repair_ownership(path, true, expected),
        PathCheck::Present { drift: false } => Ok(()),
    }
}

pub struct StagedFile {
    tmp: PathBuf,
    target: PathBuf,
    committed: bool,
}

impl StagedFile {
    pub fn create(target: &Path, bytes: &[u8], expected: Ownership) -> Result<Self> {
        let name = target
            .file_name()
            .and_then(|name| name.to_str())
            .with_context(|| format!("{} has no file name", target.display()))?;
        let tmp = target.with_file_name(format!(".{name}.{}.tmp", process::id()));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)
            .with_context(|| format!("failed to create {}", tmp.display()))?;
        let staged = Self {
            tmp,
            target: target.to_path_buf(),
            committed: false,
        };
        file.write_all(bytes)
            .with_context(|| format!("failed to write {}", staged.tmp.display()))?;
        rustix::fs::fchown(
            &file,
            Some(Uid::from_raw(expected.uid)),
            Some(Gid::from_raw(expected.gid)),
        )
        .with_context(|| format!("failed to chown {}", staged.tmp.display()))?;
        rustix::fs::fchmod(&file, Mode::from_raw_mode(expected.mode))
            .with_context(|| format!("failed to chmod {}", staged.tmp.display()))?;
        file.sync_data()
            .with_context(|| format!("failed to sync {}", staged.tmp.display()))?;
        Ok(staged)
    }

    pub fn commit(mut self) -> Result<()> {
        fs::rename(&self.tmp, &self.target)
            .with_context(|| format!("failed to rename into {}", self.target.display()))?;
        self.committed = true;
        if let Some(parent) = self.target.parent()
            && let Ok(dir) = File::open(parent)
        {
            let _ = dir.sync_all();
        }
        Ok(())
    }
}

impl Drop for StagedFile {
    fn drop(&mut self) {
        if !self.committed {
            let _ = fs::remove_file(&self.tmp);
        }
    }
}

pub fn read_pem_file(path: &Path) -> Result<Vec<u8>> {
    let fd = rustix::fs::open(
        path,
        OFlags::RDONLY | OFlags::NONBLOCK | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .with_context(|| format!("failed to open {}", path.display()))?;
    let file = File::from(fd);
    let meta = file.metadata()?;
    if !meta.is_file() {
        bail!("{} is not a regular file", path.display());
    }
    if meta.len() > MAX_PEM_BYTES {
        bail!("{} is larger than 64 KiB", path.display());
    }
    let mut bytes = Vec::new();
    file.take(MAX_PEM_BYTES + 1)
        .read_to_end(&mut bytes)
        .with_context(|| format!("failed to read {}", path.display()))?;
    if bytes.len() as u64 > MAX_PEM_BYTES {
        bail!("{} is larger than 64 KiB", path.display());
    }
    EncodingKey::from_rsa_pem(&bytes)
        .with_context(|| format!("{} is not an RSA private key PEM", path.display()))?;
    Ok(bytes)
}

#[must_use]
pub fn changed_between(paths: &[&Path], started: SystemTime, now: SystemTime) -> bool {
    paths
        .iter()
        .filter_map(|path| fs::symlink_metadata(path).ok()?.modified().ok())
        .any(|modified| modified > started && modified <= now)
}

#[must_use]
pub fn needs_forced_build(base_image: &Path) -> bool {
    fs::symlink_metadata(base_image).is_ok_and(|meta| !(meta.is_file() && meta.len() > 0))
}

pub fn remove_leftover_staged_files(target: &Path) -> Result<Vec<PathBuf>> {
    let (Some(dir), Some(name)) = (target.parent(), target.file_name().and_then(|n| n.to_str()))
    else {
        return Ok(Vec::new());
    };
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        Err(err) => return Err(err).with_context(|| format!("failed to list {}", dir.display())),
    };
    let prefix = format!(".{name}.");
    let mut removed = Vec::new();
    for entry in entries {
        let entry = entry.with_context(|| format!("failed to list {}", dir.display()))?;
        let file_name = entry.file_name();
        let is_staged = file_name
            .to_str()
            .and_then(|file| file.strip_prefix(&prefix)?.strip_suffix(".tmp"))
            .is_some_and(|pid| !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()));
        if is_staged && entry.file_type().is_ok_and(|kind| kind.is_file()) {
            let path = entry.path();
            fs::remove_file(&path)
                .with_context(|| format!("failed to remove {}", path.display()))?;
            removed.push(path);
        }
    }
    Ok(removed)
}

pub fn encrypt_credential(plaintext: &[u8]) -> Result<Vec<u8>> {
    let mut child = Command::new("systemd-creds")
        .arg("encrypt")
        .arg(format!("--name={DEFAULT_CREDENTIAL_NAME}"))
        .args(["-", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("failed to start systemd-creds encrypt")?;
    let mut stdin = child.stdin.take().context("systemd-creds has no stdin")?;
    let (output, written) = thread::scope(|scope| {
        let writer = scope.spawn(move || stdin.write_all(plaintext));
        let output = child.wait_with_output();
        let written = writer
            .join()
            .map_err(|_| anyhow::anyhow!("systemd-creds stdin writer failed"));
        (output, written)
    });
    let output = output.context("failed to wait for systemd-creds encrypt")?;
    if !output.status.success() {
        bail!(
            "systemd-creds encrypt failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    written?.context("failed to pass the key to systemd-creds encrypt")?;
    if output.stdout.is_empty() {
        bail!("systemd-creds encrypt wrote no output");
    }
    Ok(output.stdout)
}

pub fn decrypt_credential(path: &Path) -> Result<Vec<u8>> {
    let output = Command::new("systemd-creds")
        .arg("decrypt")
        .arg(format!("--name={DEFAULT_CREDENTIAL_NAME}"))
        .arg(path)
        .arg("-")
        .stdin(Stdio::null())
        .output()
        .context("failed to start systemd-creds decrypt")?;
    if !output.status.success() {
        bail!(
            "systemd-creds decrypt failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(output.stdout)
}

pub fn remove_plaintext_key(path: &Path) -> Result<String> {
    let meta =
        fs::symlink_metadata(path).with_context(|| format!("failed to stat {}", path.display()))?;
    if meta.file_type().is_symlink() {
        let target = fs::canonicalize(path).map_or_else(
            |_| "a target that does not resolve".to_owned(),
            |target| target.display().to_string(),
        );
        return Ok(format!(
            "{} is a symlink to {target}; it was not deleted. Delete the key file yourself.",
            path.display()
        ));
    }
    if !meta.is_file() {
        bail!("{} is not a regular file", path.display());
    }
    fs::remove_file(path).with_context(|| format!("failed to delete {}", path.display()))?;
    Ok(format!("deleted {}", path.display()))
}

fn getent(database: &str, key: &str) -> Result<Option<String>> {
    let output = Command::new("getent")
        .arg(database)
        .arg(key)
        .output()
        .with_context(|| format!("failed to run getent {database} {key}"))?;
    match output.status.code() {
        Some(0) => Ok(String::from_utf8_lossy(&output.stdout)
            .lines()
            .next()
            .map(ToOwned::to_owned)),
        Some(2) => Ok(None),
        _ => bail!("getent {database} {key} failed ({})", output.status),
    }
}

pub fn lookup_gid(group: &str) -> Result<Option<u32>> {
    let Some(line) = getent("group", group)? else {
        return Ok(None);
    };
    let gid = line
        .split(':')
        .nth(2)
        .and_then(|field| field.parse().ok())
        .with_context(|| format!("invalid getent group entry for {group}"))?;
    Ok(Some(gid))
}

pub fn lookup_home(user: &str) -> Result<Option<PathBuf>> {
    Ok(getent("passwd", user)?.and_then(|line| line.split(':').nth(5).map(PathBuf::from)))
}

pub fn user_exists(user: &str) -> Result<bool> {
    Ok(getent("passwd", user)?.is_some())
}

pub fn expand_user_path(input: &str) -> Result<PathBuf> {
    let trimmed = input.trim();
    let Some(rest) = trimmed.strip_prefix("~/") else {
        return Ok(PathBuf::from(trimmed));
    };
    let home = match env::var("SUDO_USER") {
        Ok(user) if !user.is_empty() && user != "root" => lookup_home(&user)?,
        _ => env::var_os("HOME").map(PathBuf::from),
    };
    Ok(home
        .context("cannot expand ~ without a home folder")?
        .join(rest))
}

pub fn read_defaults(path: &Path) -> Result<SetupDefaults> {
    match fs::read_to_string(path) {
        Ok(raw) => toml::from_str(&raw)
            .with_context(|| format!("failed to parse setup defaults {}", path.display())),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(SetupDefaults::default()),
        Err(err) => Err(err).with_context(|| format!("failed to read {}", path.display())),
    }
}

pub fn read_draft(path: &Path) -> Result<DraftFile> {
    let raw = match fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(DraftFile::Missing),
        Err(err) => return Err(err).with_context(|| format!("failed to read {}", path.display())),
    };
    match toml::from_str::<SetupDraft>(&raw) {
        Ok(draft) if draft.format_version == SetupDraft::default().format_version => {
            Ok(DraftFile::Valid(draft))
        }
        Ok(draft) => Ok(DraftFile::Corrupt(format!(
            "unsupported format_version {}",
            draft.format_version
        ))),
        Err(err) => Ok(DraftFile::Corrupt(err.to_string())),
    }
}

pub fn read_config_state(path: &Path, expected: Ownership) -> Result<(HostConfigState, bool)> {
    let drift = match check_path(path, false, expected)? {
        PathCheck::Missing => return Ok((HostConfigState::Missing, false)),
        PathCheck::Symlink => {
            return Ok((HostConfigState::Invalid("is a symlink".to_owned()), false));
        }
        PathCheck::WrongType => {
            return Ok((
                HostConfigState::Invalid("is not a regular file".to_owned()),
                false,
            ));
        }
        PathCheck::Present { drift } => drift,
    };
    let config = match Config::from_file(path) {
        Ok(config) => config,
        Err(err) => return Ok((HostConfigState::Invalid(format!("{err:#}")), drift)),
    };
    if config.auth.credential_name() != DEFAULT_CREDENTIAL_NAME {
        return Ok((
            HostConfigState::Invalid(format!(
                "auth.credential_name is '{}', but aegis-runner.service loads the credential \
                 as '{DEFAULT_CREDENTIAL_NAME}'",
                config.auth.credential_name()
            )),
            drift,
        ));
    }
    Ok((HostConfigState::Valid(config), drift))
}
