use std::time::{Duration, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result};
use serde::Serialize;
use zbus::{
    Message,
    blocking::{Connection, connection},
    zvariant::{DynamicType, OwnedFd, OwnedObjectPath, OwnedValue},
};

pub const SUPERVISOR_SERVICE_UNIT: &str = "aegis-runner.service";
pub const FIREWALL_SERVICE_UNIT: &str = "aegis-runner-firewall.service";
pub const VM_SLICE_UNIT: &str = "aegis-runner-vm.slice";
pub const VM_UNIT_PATTERN: &str = "aegis-runner-vm@*.service";
pub const SIGKILL_NUM: i32 = 9;
/// The method timeout of the system connection of the tray.
pub const SYSTEMD_ANSWER_TIME: Duration = Duration::from_secs(2);

const SYSTEMD_BUS_NAME: &str = "org.freedesktop.systemd1";
const SYSTEMD_SERVICE_INTERFACE: &str = "org.freedesktop.systemd1.Service";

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

/// The state of a loaded service unit. The process fields are 0 for a unit
/// that is `inactive` or `failed`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceReading {
    pub status: ServiceStatus,
    pub load_state: String,
    pub sub_state: String,
    pub n_restarts: u32,
    pub main_start_monotonic_micros: u64,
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
        Self::connect(connection::Builder::system())
    }

    /// A connection whose method calls fail with an I/O error of kind
    /// `TimedOut` after `timeout`. The connect itself has no time limit.
    pub fn connect_system_with_method_timeout(timeout: Duration) -> Result<Self> {
        Self::connect(connection::Builder::system().map(|builder| builder.method_timeout(timeout)))
    }

    fn connect(builder: zbus::Result<connection::Builder<'static>>) -> Result<Self> {
        let connection = builder
            .and_then(connection::Builder::build)
            .context("failed to connect to system D-Bus for systemd")?;
        Ok(Self {
            connection,
            inhibit_fd: None,
        })
    }

    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.connection.is_closed()
    }

    pub fn main_start_time(&self, unit_name: &str) -> Result<Option<SystemTime>> {
        let path = self.load_unit(unit_name)?;
        let micros: u64 =
            self.get_property(&path, SYSTEMD_SERVICE_INTERFACE, "ExecMainStartTimestamp")?;
        Ok((micros != 0).then(|| UNIX_EPOCH + Duration::from_micros(micros)))
    }

    fn load_unit(&self, unit_name: &str) -> Result<OwnedObjectPath> {
        let reply = self.call_manager("LoadUnit", &(unit_name,), Some(unit_name))?;
        reply
            .body()
            .deserialize::<OwnedObjectPath>()
            .with_context(|| format!("invalid LoadUnit reply for {unit_name}"))
    }

    /// The unit's state from the list of loaded units. `None` for a unit that
    /// systemd has not loaded. Loads no unit: the `Get` calls go only to a unit
    /// that is not `inactive` or `failed`, which systemd keeps loaded.
    pub fn service_reading(&self, unit_name: &str) -> Result<Option<ServiceReading>> {
        let any_state: &[&str] = &[];
        let patterns: &[&str] = &[unit_name];
        let reply = self.call_manager(
            "ListUnitsByPatterns",
            &(any_state, patterns),
            Some(unit_name),
        )?;
        let rows: Vec<ListedUnitRow> = reply
            .body()
            .deserialize()
            .context("invalid ListUnitsByPatterns reply")?;
        let Some((_, _, load_state, active_raw, sub_state, _, path, job_id, _, _)) =
            rows.into_iter().find(|row| row.0 == unit_name)
        else {
            return Ok(None);
        };
        let active_state = UnitActiveState::parse(&active_raw);
        let (main_pid, n_restarts, main_start_monotonic_micros) = if active_state.is_exited() {
            (0, 0, 0)
        } else {
            (
                self.get_property(&path, SYSTEMD_SERVICE_INTERFACE, "MainPID")?,
                self.get_property(&path, SYSTEMD_SERVICE_INTERFACE, "NRestarts")?,
                self.get_property(
                    &path,
                    SYSTEMD_SERVICE_INTERFACE,
                    "ExecMainStartTimestampMonotonic",
                )?,
            )
        };
        Ok(Some(ServiceReading {
            status: ServiceStatus {
                active_state,
                main_pid,
                has_pending_job: job_id != 0,
            },
            load_state,
            sub_state,
            n_restarts,
            main_start_monotonic_micros,
        }))
    }

    pub fn restart_unit(&self, unit_name: &str) -> Result<()> {
        self.call_manager("RestartUnit", &(unit_name, "replace"), Some(unit_name))?;
        Ok(())
    }

    pub fn signal_main_process(&self, unit_name: &str, signal: i32) -> Result<()> {
        self.kill(unit_name, "main", signal)
    }

    fn kill(&self, unit_name: &str, whom: &str, signal: i32) -> Result<()> {
        self.call_manager(
            "KillUnit",
            &(unit_name, whom, signal),
            Some(&format!("{unit_name}, {signal}")),
        )?;
        Ok(())
    }

    fn call_manager<B>(&self, method: &str, body: &B, detail: Option<&str>) -> Result<Message>
    where
        B: Serialize + DynamicType,
    {
        self.connection
            .call_method(
                Some(SYSTEMD_BUS_NAME),
                "/org/freedesktop/systemd1",
                Some("org.freedesktop.systemd1.Manager"),
                method,
                body,
            )
            .with_context(|| match detail {
                Some(detail) => format!("systemd {method}({detail}) failed"),
                None => format!("systemd {method} failed"),
            })
    }

    fn get_property<T>(&self, object_path: &OwnedObjectPath, iface: &str, prop: &str) -> Result<T>
    where
        T: TryFrom<OwnedValue>,
        T::Error: std::fmt::Display,
    {
        let reply = self
            .connection
            .call_method(
                Some(SYSTEMD_BUS_NAME),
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
            SYSTEMD_SERVICE_INTERFACE
        };
        self.get_property(&path, iface, "MemoryMax")
    }

    fn list_active_vm_units(&self) -> Result<Vec<String>> {
        let states: &[&str] = &["activating", "active", "deactivating"];
        let patterns: &[&str] = &[VM_UNIT_PATTERN];
        let reply = self.call_manager("ListUnitsByPatterns", &(states, patterns), None)?;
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
        let main_pid: u32 = self.get_property(&path, SYSTEMD_SERVICE_INTERFACE, "MainPID")?;
        Ok(ServiceStatus {
            active_state: UnitActiveState::parse(&active_raw),
            main_pid,
            has_pending_job: job_id != 0,
        })
    }

    fn start_unit(&self, unit_name: &str) -> Result<()> {
        self.call_manager("StartUnit", &(unit_name, "replace"), Some(unit_name))?;
        Ok(())
    }

    fn stop_unit(&self, unit_name: &str) -> Result<()> {
        self.call_manager("StopUnit", &(unit_name, "replace"), Some(unit_name))?;
        Ok(())
    }

    fn kill_unit(&self, unit_name: &str, signal: i32) -> Result<()> {
        self.kill(unit_name, "all", signal)
    }

    fn reset_failed_unit(&self, unit_name: &str) -> Result<()> {
        self.call_manager("ResetFailedUnit", &(unit_name,), Some(unit_name))?;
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
