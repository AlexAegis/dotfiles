use std::{
    fs::{self, OpenOptions},
    io::{ErrorKind, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Command,
    time::UNIX_EPOCH,
};

use anyhow::{Context, Result, bail};
use rustix::fs::{Mode, mkdir};

use crate::config::MIN_VM_DISK_GIB;

const SETGID_BIT: u32 = 0o2000;
const SECS_PER_DAY: u64 = 86_400;

#[derive(Debug, Clone)]
pub struct SlotPaths {
    pub run_slots_dir: PathBuf,
    pub var_slots_dir: PathBuf,
    pub base_image: PathBuf,
}

impl SlotPaths {
    #[must_use]
    pub fn system_default() -> Self {
        Self {
            run_slots_dir: PathBuf::from("/run/aegis-runner/slots"),
            var_slots_dir: PathBuf::from("/var/lib/aegis-runner/slots"),
            base_image: PathBuf::from("/var/lib/aegis-runner/images/base.qcow2"),
        }
    }
}

pub trait SlotStorage {
    fn prepare_slot(&self, slot: usize, jit_config: &str, disk_gib: u64) -> Result<()>;
    fn clean_slot(&self, slot: usize) -> Result<()>;
    fn sweep_all_slots(&self) -> Result<()>;
    fn base_image_age_days(&self, now_unix_secs: u64) -> Result<Option<u64>>;
}

#[derive(Debug, Clone)]
pub struct FsSlotStorage {
    paths: SlotPaths,
    qemu_img_bin: PathBuf,
    xorriso_bin: PathBuf,
}

impl FsSlotStorage {
    #[must_use]
    pub fn new(paths: SlotPaths) -> Self {
        Self {
            paths,
            qemu_img_bin: PathBuf::from("/usr/bin/qemu-img"),
            xorriso_bin: PathBuf::from("/usr/bin/xorriso"),
        }
    }

    #[must_use]
    pub fn with_tools(paths: SlotPaths, qemu_img_bin: PathBuf, xorriso_bin: PathBuf) -> Self {
        Self {
            paths,
            qemu_img_bin,
            xorriso_bin,
        }
    }

    fn create_overlay(&self, slot_dir: &Path, disk_gib: u64) -> Result<()> {
        if disk_gib < MIN_VM_DISK_GIB {
            bail!("disk_gib ({disk_gib}) must be at least {MIN_VM_DISK_GIB}");
        }
        if !self.paths.base_image.is_file() {
            bail!(
                "base image {} does not exist",
                self.paths.base_image.display()
            );
        }
        let overlay = slot_dir.join("overlay.qcow2");
        remove_if_exists(&overlay)?;
        let mut cmd = Command::new(&self.qemu_img_bin);
        cmd.arg("create")
            .arg("-f")
            .arg("qcow2")
            .arg("-F")
            .arg("qcow2")
            .arg("-b")
            .arg(&self.paths.base_image)
            .arg(&overlay);
        if disk_gib > MIN_VM_DISK_GIB {
            cmd.arg(format!("{disk_gib}G"));
        }
        let output = cmd
            .output()
            .with_context(|| format!("failed to execute {}", self.qemu_img_bin.display()))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            bail!(
                "qemu-img create failed ({}): {}",
                output.status,
                stderr.trim()
            );
        }
        fs::set_permissions(&overlay, fs::Permissions::from_mode(0o660))
            .with_context(|| format!("failed to chmod 0660 {}", overlay.display()))?;
        Ok(())
    }

    fn create_seed_iso(&self, slot_dir: &Path, jit_config: &str) -> Result<()> {
        if jit_config.trim().is_empty() {
            bail!("jit_config must not be empty");
        }
        let stage_dir = slot_dir.join(".stage-jit");
        remove_path_recursive(&stage_dir)?;
        mkdir(&stage_dir, Mode::from_raw_mode(0o700))
            .with_context(|| format!("failed to create staging dir {}", stage_dir.display()))?;
        let seed_tmp = slot_dir.join(".seed.iso.tmp");
        let seed_final = slot_dir.join("seed.iso");
        let build_result = (|| -> Result<()> {
            let jit_path = stage_dir.join("jitconfig");
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .mode(0o600)
                .open(&jit_path)
                .with_context(|| format!("failed to create {}", jit_path.display()))?;
            file.write_all(jit_config.as_bytes())?;
            file.write_all(b"\n")?;
            drop(file);
            remove_if_exists(&seed_tmp)?;
            let output = Command::new(&self.xorriso_bin)
                .arg("-as")
                .arg("mkisofs")
                .arg("-output")
                .arg(&seed_tmp)
                .arg("-volid")
                .arg("AEGISJIT")
                .arg("-joliet")
                .arg("-rock")
                .arg(&stage_dir)
                .output()
                .with_context(|| format!("failed to execute {}", self.xorriso_bin.display()))?;
            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                bail!("xorriso failed ({}): {}", output.status, stderr.trim());
            }
            fs::set_permissions(&seed_tmp, fs::Permissions::from_mode(0o440))
                .with_context(|| format!("failed to chmod 0440 {}", seed_tmp.display()))?;
            fs::rename(&seed_tmp, &seed_final)
                .with_context(|| format!("failed to rename {}", seed_final.display()))?;
            Ok(())
        })();
        let _ = remove_path_recursive(&stage_dir);
        if build_result.is_err() {
            let _ = remove_if_exists(&seed_tmp);
        }
        build_result
    }
}

impl SlotStorage for FsSlotStorage {
    fn prepare_slot(&self, slot: usize, jit_config: &str, disk_gib: u64) -> Result<()> {
        let run_dir = ensure_slot_dir(&self.paths.run_slots_dir, slot)?;
        let var_dir = ensure_slot_dir(&self.paths.var_slots_dir, slot)?;
        if let Err(err) = self.create_overlay(&var_dir, disk_gib) {
            let _ = self.clean_slot(slot);
            return Err(err);
        }
        if let Err(err) = self.create_seed_iso(&run_dir, jit_config) {
            let _ = self.clean_slot(slot);
            return Err(err);
        }
        Ok(())
    }

    fn clean_slot(&self, slot: usize) -> Result<()> {
        let slot_name = slot.to_string();
        let run_dir = self.paths.run_slots_dir.join(&slot_name);
        let var_dir = self.paths.var_slots_dir.join(&slot_name);
        remove_path_recursive(&run_dir)?;
        remove_path_recursive(&var_dir)?;
        Ok(())
    }

    fn sweep_all_slots(&self) -> Result<()> {
        sweep_dir_entries(&self.paths.run_slots_dir)?;
        sweep_dir_entries(&self.paths.var_slots_dir)?;
        Ok(())
    }

    fn base_image_age_days(&self, now_unix_secs: u64) -> Result<Option<u64>> {
        let meta = match fs::metadata(&self.paths.base_image) {
            Ok(meta) => meta,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(None),
            Err(err) => {
                return Err(err).with_context(|| {
                    format!("failed to stat {}", self.paths.base_image.display())
                });
            }
        };
        let modified = meta
            .modified()
            .context("base image mtime unavailable")?
            .duration_since(UNIX_EPOCH)
            .map_or(0, |dur| dur.as_secs());
        Ok(Some(now_unix_secs.saturating_sub(modified) / SECS_PER_DAY))
    }
}

pub fn ensure_slot_dir(parent: &Path, slot: usize) -> Result<PathBuf> {
    let parent_meta = fs::symlink_metadata(parent)
        .with_context(|| format!("failed to stat slots parent {}", parent.display()))?;
    if !parent_meta.file_type().is_dir() {
        bail!("slots parent {} is not a directory", parent.display());
    }
    if parent_meta.mode() & SETGID_BIT == 0 {
        bail!(
            "slots parent {} must have S_ISGID (2750) set",
            parent.display()
        );
    }
    let expected_gid = parent_meta.gid();
    let slot_dir = parent.join(slot.to_string());
    match mkdir(&slot_dir, Mode::from_raw_mode(0o750)) {
        Ok(()) | Err(rustix::io::Errno::EXIST) => {}
        Err(err) => {
            return Err(err).with_context(|| format!("mkdir failed for {}", slot_dir.display()));
        }
    }
    let slot_meta = fs::symlink_metadata(&slot_dir)
        .with_context(|| format!("failed to stat slot dir {}", slot_dir.display()))?;
    if !slot_meta.file_type().is_dir() {
        bail!("slot path {} is not a directory", slot_dir.display());
    }
    if slot_meta.gid() != expected_gid {
        bail!(
            "slot dir {} gid {} does not match parent gid {expected_gid}",
            slot_dir.display(),
            slot_meta.gid()
        );
    }
    if slot_meta.mode() & SETGID_BIT == 0 {
        bail!("slot dir {} lost S_ISGID bit", slot_dir.display());
    }
    Ok(slot_dir)
}

fn sweep_dir_entries(dir: &Path) -> Result<()> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(()),
        Err(err) => {
            return Err(err).with_context(|| format!("failed to read {}", dir.display()));
        }
    };
    for entry in entries {
        let entry = entry.with_context(|| format!("failed reading entry in {}", dir.display()))?;
        remove_path_recursive(&entry.path())?;
    }
    Ok(())
}

fn remove_if_exists(path: &Path) -> Result<()> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err).with_context(|| format!("failed to remove {}", path.display())),
    }
}

fn remove_path_recursive(path: &Path) -> Result<()> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err).with_context(|| format!("failed to stat {}", path.display())),
    };
    if meta.file_type().is_dir() {
        fs::remove_dir_all(path)
            .with_context(|| format!("failed to remove directory {}", path.display()))
    } else {
        fs::remove_file(path).with_context(|| format!("failed to remove file {}", path.display()))
    }
}
