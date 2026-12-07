use std::{env, fs, path::Path};

use anyhow::{Context, Result, bail};

pub const MIN_VM_DISK_GIB: u64 = 40;
pub const MIN_VM_RAM_MIB: u64 = 512;
pub const VM_MEMORY_OVERHEAD_MIB: u64 = 1024;
pub const DEFAULT_VCPUS: u32 = 8;
pub const DEFAULT_RAM_MIB: u64 = 10_240;
pub const DEFAULT_DISK_GIB: u64 = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VmSizing {
    pub vcpus: u32,
    pub ram_mib: u64,
    pub disk_gib: u64,
}

impl Default for VmSizing {
    fn default() -> Self {
        Self {
            vcpus: DEFAULT_VCPUS,
            ram_mib: DEFAULT_RAM_MIB,
            disk_gib: DEFAULT_DISK_GIB,
        }
    }
}

impl VmSizing {
    pub fn from_env() -> Result<Self> {
        let vcpus = read_env_opt("AEGIS_VM_VCPUS")?;
        let ram_mib = read_env_opt("AEGIS_VM_RAM_MIB")?;
        let disk_gib = read_env_opt("AEGIS_VM_DISK_GIB")?;
        Self::from_raw_fields(vcpus.as_deref(), ram_mib.as_deref(), disk_gib.as_deref())
    }

    pub fn from_env_file(path: &Path) -> Result<Self> {
        let content = fs::read_to_string(path)
            .with_context(|| format!("failed to read vm sizing file {}", path.display()))?;
        Self::from_env_str(&content)
    }

    pub fn from_env_str(content: &str) -> Result<Self> {
        let mut vcpus = None;
        let mut ram_mib = None;
        let mut disk_gib = None;
        for (line_idx, raw_line) in content.lines().enumerate() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, val)) = line.split_once('=') else {
                bail!("invalid vm.env line {}: missing '='", line_idx + 1);
            };
            let key = key.trim();
            let value = unquote_env_value(val.trim());
            match key {
                "AEGIS_VM_VCPUS" => vcpus = Some(value),
                "AEGIS_VM_RAM_MIB" => ram_mib = Some(value),
                "AEGIS_VM_DISK_GIB" => disk_gib = Some(value),
                _ => bail!("unknown key '{key}' in vm.env line {}", line_idx + 1),
            }
        }
        Self::from_raw_fields(vcpus.as_deref(), ram_mib.as_deref(), disk_gib.as_deref())
    }

    fn from_raw_fields(
        vcpus: Option<&str>,
        ram_mib: Option<&str>,
        disk_gib: Option<&str>,
    ) -> Result<Self> {
        let vcpus = match vcpus {
            Some(v) => v
                .parse::<u32>()
                .with_context(|| format!("invalid AEGIS_VM_VCPUS '{v}'"))?,
            None => DEFAULT_VCPUS,
        };
        let ram_mib = match ram_mib {
            Some(v) => v
                .parse::<u64>()
                .with_context(|| format!("invalid AEGIS_VM_RAM_MIB '{v}'"))?,
            None => DEFAULT_RAM_MIB,
        };
        let disk_gib = match disk_gib {
            Some(v) => v
                .parse::<u64>()
                .with_context(|| format!("invalid AEGIS_VM_DISK_GIB '{v}'"))?,
            None => DEFAULT_DISK_GIB,
        };
        let sizing = Self {
            vcpus,
            ram_mib,
            disk_gib,
        };
        sizing.validate()?;
        Ok(sizing)
    }

    pub fn validate(self) -> Result<()> {
        if self.vcpus == 0 || self.vcpus > 64 {
            bail!("AEGIS_VM_VCPUS must be between 1 and 64");
        }
        if self.ram_mib < MIN_VM_RAM_MIB {
            bail!("AEGIS_VM_RAM_MIB must be at least {MIN_VM_RAM_MIB}");
        }
        if self.disk_gib < MIN_VM_DISK_GIB {
            bail!(
                "AEGIS_VM_DISK_GIB ({}) must be at least {MIN_VM_DISK_GIB} to avoid truncating base.qcow2",
                self.disk_gib
            );
        }
        Ok(())
    }
}

fn read_env_opt(key: &str) -> Result<Option<String>> {
    match env::var(key) {
        Ok(value) => Ok(Some(value)),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(env::VarError::NotUnicode(_)) => bail!("{key} is not valid UTF-8"),
    }
}

fn unquote_env_value(value: &str) -> String {
    if value.len() >= 2
        && ((value.starts_with('"') && value.ends_with('"'))
            || (value.starts_with('\'') && value.ends_with('\'')))
    {
        return value[1..value.len() - 1].to_owned();
    }
    value.to_owned()
}

pub fn validate_memory_limits(
    sizing: VmSizing,
    max_concurrent_vms: usize,
    unit_memory_max_bytes: u64,
    slice_memory_max_bytes: u64,
) -> Result<()> {
    if unit_memory_max_bytes == u64::MAX {
        bail!("aegis-runner-vm@0.service has unbounded MemoryMax");
    }
    if slice_memory_max_bytes == u64::MAX {
        bail!("aegis-runner-vm.slice has unbounded MemoryMax");
    }
    let bytes_per_mib = 1024_u64 * 1024_u64;
    let unit_memory_max_mib = unit_memory_max_bytes / bytes_per_mib;
    let slice_memory_max_mib = slice_memory_max_bytes / bytes_per_mib;
    let required_unit_mib = sizing
        .ram_mib
        .checked_add(VM_MEMORY_OVERHEAD_MIB)
        .context("AEGIS_VM_RAM_MIB overflow")?;
    if required_unit_mib > unit_memory_max_mib {
        bail!(
            "AEGIS_VM_RAM_MIB ({}) + {VM_MEMORY_OVERHEAD_MIB} MiB overhead exceeds unit MemoryMax ({unit_memory_max_mib} MiB)",
            sizing.ram_mib
        );
    }
    let slots = u128::try_from(max_concurrent_vms).context("slot count conversion failed")?;
    let required_slice_mib = slots
        .checked_mul(u128::from(unit_memory_max_mib))
        .context("slice MemoryMax multiplication overflow")?;
    if required_slice_mib > u128::from(slice_memory_max_mib) {
        bail!(
            "max_concurrent_vms ({max_concurrent_vms}) * unit MemoryMax ({unit_memory_max_mib} MiB) exceeds slice MemoryMax ({slice_memory_max_mib} MiB)"
        );
    }
    Ok(())
}
