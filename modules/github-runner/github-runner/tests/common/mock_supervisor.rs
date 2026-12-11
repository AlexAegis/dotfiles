#[path = "mock_api.rs"]
mod mock_api;

use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::{Duration, Instant},
};

use anyhow::{Result, bail};
use github_runner::{
    clock::Clock,
    config::{AuthConfig, Config, RepoKey},
    host_resources::{HostResources, ResourceSnapshot},
    idle::signal::{HostState, IdleReading, IdleSignal},
    slot_files::SlotStorage,
    systemd_units::{ServiceStatus, UnitActiveState, UnitControl},
};

pub use mock_api::{MockApi, MockApiState};

#[derive(Clone)]
pub struct FakeClock {
    now: Arc<Mutex<Instant>>,
    wall: Arc<Mutex<u64>>,
}

impl FakeClock {
    pub fn with_wall(wall_unix_secs: u64) -> Self {
        Self {
            now: Arc::new(Mutex::new(Instant::now())),
            wall: Arc::new(Mutex::new(wall_unix_secs)),
        }
    }

    pub fn advance(&self, delta: Duration) {
        *self.now.lock().unwrap() += delta;
        *self.wall.lock().unwrap() += delta.as_secs();
    }
}

impl Clock for FakeClock {
    fn now(&self) -> Instant {
        *self.now.lock().unwrap()
    }
    fn wall_unix_secs(&self) -> u64 {
        *self.wall.lock().unwrap()
    }
    fn sleep(&self, duration: Duration) {
        self.advance(duration);
    }
}

#[derive(Clone)]
pub struct SharedIdle {
    pub idle: Arc<AtomicBool>,
    pub observed: Arc<AtomicUsize>,
}

impl SharedIdle {
    pub fn new(idle: bool) -> Self {
        Self {
            idle: Arc::new(AtomicBool::new(idle)),
            observed: Arc::new(AtomicUsize::new(0)),
        }
    }

    pub fn idle() -> Self {
        Self::new(true)
    }
}

impl IdleSignal for SharedIdle {
    fn observe(&mut self) -> IdleReading {
        self.observed.fetch_add(1, Ordering::AcqRel);
        let idle = self.idle.load(Ordering::Acquire);
        IdleReading {
            state: if idle {
                HostState::Idle
            } else {
                HostState::Busy
            },
            busy_percent: Some(if idle { 0 } else { 100 }),
        }
    }
}

pub struct MockResources(pub ResourceSnapshot);

impl HostResources for MockResources {
    fn snapshot(&self) -> Result<ResourceSnapshot> {
        Ok(self.0)
    }
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "test harness toggles independent systemd behaviors"
)]
pub struct MockUnitsState {
    pub unit_mem_bytes: u64,
    pub slice_mem_bytes: u64,
    pub active_units: Vec<String>,
    pub states: BTreeMap<String, UnitActiveState>,
    pub pending_jobs: BTreeMap<String, bool>,
    pub start_override: Option<(UnitActiveState, bool)>,
    pub fail_start: bool,
    pub stop_clears_active: bool,
    pub kill_clears_active: bool,
    pub started: Vec<String>,
    pub stopped: Vec<String>,
    pub killed: Vec<String>,
    pub reset_failed: Vec<String>,
    pub inhibited: bool,
}

impl Default for MockUnitsState {
    fn default() -> Self {
        let gib = 1024_u64 * 1024 * 1024;
        Self {
            unit_mem_bytes: 11 * gib,
            slice_mem_bytes: 22 * gib,
            active_units: Vec::new(),
            states: BTreeMap::new(),
            pending_jobs: BTreeMap::new(),
            start_override: None,
            fail_start: false,
            stop_clears_active: true,
            kill_clears_active: true,
            started: Vec::new(),
            stopped: Vec::new(),
            killed: Vec::new(),
            reset_failed: Vec::new(),
            inhibited: false,
        }
    }
}

pub struct RecordingUnits {
    pub state: Arc<Mutex<MockUnitsState>>,
}

impl RecordingUnits {
    pub fn new(inner: MockUnitsState) -> Self {
        Self {
            state: Arc::new(Mutex::new(inner)),
        }
    }
}

impl UnitControl for RecordingUnits {
    fn memory_max_bytes(&self, unit_name: &str) -> Result<u64> {
        let guard = self.state.lock().unwrap();
        Ok(
            if unit_name
                .rsplit_once('.')
                .is_some_and(|(_, ext)| ext == "slice")
            {
                guard.slice_mem_bytes
            } else {
                guard.unit_mem_bytes
            },
        )
    }

    fn list_active_vm_units(&self) -> Result<Vec<String>> {
        Ok(self.state.lock().unwrap().active_units.clone())
    }

    fn unit_status(&self, unit_name: &str) -> Result<ServiceStatus> {
        let guard = self.state.lock().unwrap();
        let active_state = guard
            .states
            .get(unit_name)
            .cloned()
            .unwrap_or(UnitActiveState::Inactive);
        let has_pending_job = guard.pending_jobs.get(unit_name).copied().unwrap_or(false);
        Ok(ServiceStatus {
            active_state,
            main_pid: 100,
            has_pending_job,
        })
    }

    fn start_unit(&self, unit_name: &str) -> Result<()> {
        let mut guard = self.state.lock().unwrap();
        if guard.fail_start {
            bail!("injected start_unit failure");
        }
        guard.started.push(unit_name.to_owned());
        if let Some((state, has_pending)) = guard.start_override.clone() {
            guard.states.insert(unit_name.to_owned(), state);
            guard.pending_jobs.insert(unit_name.to_owned(), has_pending);
        } else {
            guard
                .states
                .insert(unit_name.to_owned(), UnitActiveState::Active);
            guard.pending_jobs.insert(unit_name.to_owned(), false);
        }
        Ok(())
    }

    fn stop_unit(&self, unit_name: &str) -> Result<()> {
        let mut guard = self.state.lock().unwrap();
        guard.stopped.push(unit_name.to_owned());
        if guard.stop_clears_active {
            guard.active_units.retain(|u| u != unit_name);
        }
        Ok(())
    }

    fn kill_unit(&self, unit_name: &str, _signal: i32) -> Result<()> {
        let mut guard = self.state.lock().unwrap();
        guard.killed.push(unit_name.to_owned());
        if guard.kill_clears_active {
            guard.active_units.retain(|u| u != unit_name);
        }
        Ok(())
    }

    fn reset_failed_unit(&self, unit_name: &str) -> Result<()> {
        self.state
            .lock()
            .unwrap()
            .reset_failed
            .push(unit_name.to_owned());
        Ok(())
    }

    fn inhibit_sleep(&mut self, _why: &str) -> Result<()> {
        self.state.lock().unwrap().inhibited = true;
        Ok(())
    }

    fn release_sleep_inhibit(&mut self) {
        self.state.lock().unwrap().inhibited = false;
    }
}

pub struct MockStorage {
    pub prepared: Mutex<Vec<usize>>,
    pub cleaned: Mutex<Vec<usize>>,
    pub swept: AtomicBool,
    pub fail_prepare: AtomicBool,
    pub base_image_age: Mutex<Result<Option<u64>, String>>,
}

impl Default for MockStorage {
    fn default() -> Self {
        Self {
            prepared: Mutex::new(Vec::new()),
            cleaned: Mutex::new(Vec::new()),
            swept: AtomicBool::new(false),
            fail_prepare: AtomicBool::new(false),
            base_image_age: Mutex::new(Ok(Some(5))),
        }
    }
}

impl SlotStorage for MockStorage {
    fn prepare_slot(&self, slot: usize, _jit: &str, _disk: u64) -> Result<()> {
        if self.fail_prepare.load(Ordering::Acquire) {
            bail!("injected prepare failure");
        }
        self.prepared.lock().unwrap().push(slot);
        Ok(())
    }

    fn clean_slot(&self, slot: usize) -> Result<()> {
        self.cleaned.lock().unwrap().push(slot);
        Ok(())
    }

    fn sweep_all_slots(&self) -> Result<()> {
        self.swept.store(true, Ordering::Release);
        Ok(())
    }

    fn base_image_age_days(&self, _now: u64) -> Result<Option<u64>> {
        match &*self.base_image_age.lock().unwrap() {
            Ok(days) => Ok(*days),
            Err(msg) => bail!("{msg}"),
        }
    }
}

pub fn test_config(repo_names: &[&str]) -> Config {
    Config {
        hostname_tag: "box".to_owned(),
        max_concurrent_vms: 2,
        poll_interval_secs: 15,
        queued_fallback_secs: 90,
        host_reserve_mib: 4096,
        min_free_disk_gib: 25,
        runner_labels: ["self-hosted", "linux", "x64", "aegis-vm"]
            .into_iter()
            .map(str::to_owned)
            .collect(),
        idle_cpu_percent: 25,
        idle_cpu_peak_percent: 50,
        idle_window_secs: 300,
        queue_deadline_secs: 72_000,
        auth: AuthConfig::Pat {
            credential_name: "github-auth".to_owned(),
        },
        repos: repo_names
            .iter()
            .map(|name| RepoKey {
                owner: "example-org".to_owned(),
                name: (*name).to_owned(),
            })
            .collect(),
    }
}
