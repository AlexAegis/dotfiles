use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use zbus::{
    blocking::Connection,
    zvariant::{OwnedFd, OwnedObjectPath, OwnedValue},
};

pub const SUPERVISOR_SERVICE_UNIT: &str = "aegis-runner.service";
pub const FIREWALL_SERVICE_UNIT: &str = "aegis-runner-firewall.service";
pub const VM_SLICE_UNIT: &str = "aegis-runner-vm.slice";
pub const VM_UNIT_PATTERN: &str = "aegis-runner-vm@*.service";
pub const SIGKILL_NUM: i32 = 9;

#[must_use]
pub fn vm_unit_name(slot: usize) -> String {
    format!("aegis-runner-vm@{slot}.service")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnitActiveState {
    Active,
    Activating,
    Deactivating,
    Inactive,
    Failed,
    Other(String),
}

impl UnitActiveState {
    #[must_use]
    pub fn parse(raw: &str) -> Self {
        match raw {
            "active" => Self::Active,
            "activating" | "reloading" => Self::Activating,
            "deactivating" => Self::Deactivating,
            "inactive" => Self::Inactive,
            "failed" => Self::Failed,
            other => Self::Other(other.to_owned()),
        }
    }

    #[must_use]
    pub const fn is_exited(&self) -> bool {
        matches!(self, Self::Inactive | Self::Failed)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceStatus {
    pub active_state: UnitActiveState,
    pub main_pid: u32,
    pub has_pending_job: bool,
}

pub trait UnitControl {
    fn memory_max_bytes(&self, unit_name: &str) -> Result<u64>;
    fn list_active_vm_units(&self) -> Result<Vec<String>>;
    fn unit_status(&self, unit_name: &str) -> Result<ServiceStatus>;
    fn start_unit(&self, unit_name: &str) -> Result<()>;
    fn stop_unit(&self, unit_name: &str) -> Result<()>;
    fn kill_unit(&self, unit_name: &str, signal: i32) -> Result<()>;
    fn reset_failed_unit(&self, unit_name: &str) -> Result<()>;
    fn inhibit_sleep(&mut self, why: &str) -> Result<()>;
    fn release_sleep_inhibit(&mut self);
}

pub struct SystemdUnitControl {
    connection: Connection,
    inhibit_fd: Option<OwnedFd>,
}

type ListedUnitRow = (
    String,
    String,
    String,
    String,
    String,
    String,
    OwnedObjectPath,
    u32,
    String,
    OwnedObjectPath,
);

impl SystemdUnitControl {
    pub fn connect_system() -> Result<Self> {
        let connection =
            Connection::system().context("failed to connect to system D-Bus for systemd")?;
        Ok(Self {
            connection,
            inhibit_fd: None,
        })
    }

    pub fn main_start_time(&self, unit_name: &str) -> Result<Option<SystemTime>> {
        let path = self.load_unit(unit_name)?;
        let micros: u64 = self.get_property(
            &path,
            "org.freedesktop.systemd1.Service",
            "ExecMainStartTimestamp",
        )?;
        Ok((micros != 0).then(|| UNIX_EPOCH + Duration::from_micros(micros)))
    }

    fn load_unit(&self, unit_name: &str) -> Result<OwnedObjectPath> {
        let reply = self
            .connection
            .call_method(
                Some("org.freedesktop.systemd1"),
                "/org/freedesktop/systemd1",
                Some("org.freedesktop.systemd1.Manager"),
                "LoadUnit",
                &(unit_name,),
            )
            .with_context(|| format!("systemd LoadUnit({unit_name}) failed"))?;
        reply
            .body()
            .deserialize::<OwnedObjectPath>()
            .with_context(|| format!("invalid LoadUnit reply for {unit_name}"))
    }

    fn get_property<T>(&self, object_path: &OwnedObjectPath, iface: &str, prop: &str) -> Result<T>
    where
        T: TryFrom<OwnedValue>,
        T::Error: std::fmt::Display,
    {
        let reply = self
            .connection
            .call_method(
                Some("org.freedesktop.systemd1"),
                object_path.as_str(),
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &(iface, prop),
            )
            .with_context(|| format!("failed to read {iface}.{prop} on {object_path}"))?;
        let variant: OwnedValue = reply
            .body()
            .deserialize()
            .with_context(|| format!("invalid variant for {iface}.{prop}"))?;
        T::try_from(variant)
            .map_err(|err| anyhow::anyhow!("unexpected type for {iface}.{prop}: {err}"))
    }
}

impl UnitControl for SystemdUnitControl {
    fn memory_max_bytes(&self, unit_name: &str) -> Result<u64> {
        let path = self.load_unit(unit_name)?;
        let iface = if unit_name
            .rsplit_once('.')
            .is_some_and(|(_, ext)| ext == "slice")
        {
            "org.freedesktop.systemd1.Slice"
        } else {
            "org.freedesktop.systemd1.Service"
        };
        self.get_property(&path, iface, "MemoryMax")
    }

    fn list_active_vm_units(&self) -> Result<Vec<String>> {
        let states: &[&str] = &["activating", "active", "deactivating"];
        let patterns: &[&str] = &[VM_UNIT_PATTERN];
        let reply = self
            .connection
            .call_method(
                Some("org.freedesktop.systemd1"),
                "/org/freedesktop/systemd1",
                Some("org.freedesktop.systemd1.Manager"),
                "ListUnitsByPatterns",
                &(states, patterns),
            )
            .context("systemd ListUnitsByPatterns failed")?;
        let rows: Vec<ListedUnitRow> = reply
            .body()
            .deserialize()
            .context("invalid ListUnitsByPatterns reply")?;
        Ok(rows.into_iter().map(|row| row.0).collect())
    }

    fn unit_status(&self, unit_name: &str) -> Result<ServiceStatus> {
        let path = self.load_unit(unit_name)?;
        let active_raw: String =
            self.get_property(&path, "org.freedesktop.systemd1.Unit", "ActiveState")?;
        let (job_id, _): (u32, OwnedObjectPath) =
            self.get_property(&path, "org.freedesktop.systemd1.Unit", "Job")?;
        let main_pid: u32 =
            self.get_property(&path, "org.freedesktop.systemd1.Service", "MainPID")?;
        Ok(ServiceStatus {
            active_state: UnitActiveState::parse(&active_raw),
            main_pid,
            has_pending_job: job_id != 0,
        })
    }

    fn start_unit(&self, unit_name: &str) -> Result<()> {
        self.connection
            .call_method(
                Some("org.freedesktop.systemd1"),
                "/org/freedesktop/systemd1",
                Some("org.freedesktop.systemd1.Manager"),
                "StartUnit",
                &(unit_name, "replace"),
            )
            .with_context(|| format!("systemd StartUnit({unit_name}) failed"))?;
        Ok(())
    }

    fn stop_unit(&self, unit_name: &str) -> Result<()> {
        self.connection
            .call_method(
                Some("org.freedesktop.systemd1"),
                "/org/freedesktop/systemd1",
                Some("org.freedesktop.systemd1.Manager"),
                "StopUnit",
                &(unit_name, "replace"),
            )
            .with_context(|| format!("systemd StopUnit({unit_name}) failed"))?;
        Ok(())
    }

    fn kill_unit(&self, unit_name: &str, signal: i32) -> Result<()> {
        self.connection
            .call_method(
                Some("org.freedesktop.systemd1"),
                "/org/freedesktop/systemd1",
                Some("org.freedesktop.systemd1.Manager"),
                "KillUnit",
                &(unit_name, "all", signal),
            )
            .with_context(|| format!("systemd KillUnit({unit_name}, {signal}) failed"))?;
        Ok(())
    }

    fn reset_failed_unit(&self, unit_name: &str) -> Result<()> {
        self.connection
            .call_method(
                Some("org.freedesktop.systemd1"),
                "/org/freedesktop/systemd1",
                Some("org.freedesktop.systemd1.Manager"),
                "ResetFailedUnit",
                &(unit_name,),
            )
            .with_context(|| format!("systemd ResetFailedUnit({unit_name}) failed"))?;
        Ok(())
    }

    fn inhibit_sleep(&mut self, why: &str) -> Result<()> {
        if self.inhibit_fd.is_some() {
            return Ok(());
        }
        let reply = self
            .connection
            .call_method(
                Some("org.freedesktop.login1"),
                "/org/freedesktop/login1",
                Some("org.freedesktop.login1.Manager"),
                "Inhibit",
                &("sleep", "aegis-runner", why, "block"),
            )
            .context("login1 Inhibit(sleep) failed")?;
        let fd: OwnedFd = reply
            .body()
            .deserialize()
            .context("invalid login1 Inhibit fd reply")?;
        self.inhibit_fd = Some(fd);
        Ok(())
    }

    fn release_sleep_inhibit(&mut self) {
        self.inhibit_fd = None;
    }
}
