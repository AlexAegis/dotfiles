use std::{
    path::PathBuf,
    sync::{Mutex, atomic::AtomicBool},
    time::Duration,
};

use anyhow::Result;
use github_runner::{
    config::{RepoKey, VmSizing},
    github::{
        model::{GitHubRunner, JitConfigResponse, WorkflowJob},
        rest::{DeleteRunnerResult, GitHubApi, PollResult},
        visibility::RepoVisibility,
    },
    runtime_state::{StatusFile, StatusMode, StatusSnapshot, read_status},
    supervisor::{DrainSignals, Supervisor, SupervisorDeps, SupervisorSettings},
    systemd_units::{ServiceStatus, UnitControl, VM_SLICE_UNIT},
};
use tempfile::tempdir;

use crate::{
    idle_admission::supervisor,
    lifecycle::default_resources,
    mock_supervisor::{
        FakeClock, MockApi, MockApiState, MockStorage, MockUnitsState, RecordingUnits, SharedIdle,
        test_config,
    },
};

const CALL_DURATION: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StartupPhase {
    HostReconcile,
    Preflight,
    StaleScan,
}

struct PhaseRecorder<'a> {
    clock: &'a FakeClock,
    status_path: PathBuf,
    first_calls: Mutex<Vec<(StartupPhase, StatusFile)>>,
}

impl PhaseRecorder<'_> {
    fn call(&self) {
        self.clock.advance(CALL_DURATION);
    }

    fn call_in(&self, phase: StartupPhase) {
        let mut first_calls = self.first_calls.lock().unwrap();
        if first_calls.iter().all(|(seen, _)| *seen != phase) {
            first_calls.push((phase, read_status(&self.status_path).unwrap()));
        }
        self.call();
    }
}

fn not_a_startup_call(call: &str) -> ! {
    panic!("{call} is not a call of the startup")
}

struct PhaseUnits<'a>(&'a PhaseRecorder<'a>);

impl UnitControl for PhaseUnits<'_> {
    fn memory_max_bytes(&self, unit_name: &str) -> Result<u64> {
        self.0.call();
        let limits = MockUnitsState::default();
        Ok(if unit_name == VM_SLICE_UNIT {
            limits.slice_mem_bytes
        } else {
            limits.unit_mem_bytes
        })
    }

    fn list_active_vm_units(&self) -> Result<Vec<String>> {
        self.0.call_in(StartupPhase::HostReconcile);
        Ok(Vec::new())
    }

    fn unit_status(&self, _unit_name: &str) -> Result<ServiceStatus> {
        not_a_startup_call("unit_status")
    }

    fn start_unit(&self, _unit_name: &str) -> Result<()> {
        not_a_startup_call("start_unit")
    }

    fn stop_unit(&self, _unit_name: &str) -> Result<()> {
        not_a_startup_call("stop_unit")
    }

    fn kill_unit(&self, _unit_name: &str, _signal: i32) -> Result<()> {
        not_a_startup_call("kill_unit")
    }

    fn reset_failed_unit(&self, _unit_name: &str) -> Result<()> {
        not_a_startup_call("reset_failed_unit")
    }

    fn inhibit_sleep(&mut self, _why: &str) -> Result<()> {
        not_a_startup_call("inhibit_sleep")
    }

    fn release_sleep_inhibit(&mut self) {
        not_a_startup_call("release_sleep_inhibit")
    }
}

struct PhaseApi<'a>(&'a PhaseRecorder<'a>);

impl GitHubApi for PhaseApi<'_> {
    fn preflight(&mut self, _repo: &RepoKey, _abort: &AtomicBool) -> Result<RepoVisibility> {
        self.0.call_in(StartupPhase::Preflight);
        Ok(RepoVisibility::Private)
    }

    fn poll_runs(
        &mut self,
        _repo: &RepoKey,
        _status_filter: Option<&str>,
        _abort: &AtomicBool,
    ) -> Result<PollResult> {
        not_a_startup_call("poll_runs")
    }

    fn list_run_jobs(
        &mut self,
        _repo: &RepoKey,
        _run_id: u64,
        _abort: &AtomicBool,
    ) -> Result<Vec<WorkflowJob>> {
        not_a_startup_call("list_run_jobs")
    }

    fn list_runners(&mut self, _repo: &RepoKey, _abort: &AtomicBool) -> Result<Vec<GitHubRunner>> {
        self.0.call_in(StartupPhase::StaleScan);
        Ok(Vec::new())
    }

    fn generate_jitconfig(
        &mut self,
        _repo: &RepoKey,
        _runner_name: &str,
        _labels: &[String],
        _abort: &AtomicBool,
    ) -> Result<JitConfigResponse> {
        not_a_startup_call("generate_jitconfig")
    }

    fn delete_runner(
        &mut self,
        _repo: &RepoKey,
        _runner_id: u64,
        _abort: &AtomicBool,
    ) -> Result<DeleteRunnerResult> {
        not_a_startup_call("delete_runner")
    }
}

fn valid(file: &StatusFile) -> &StatusSnapshot {
    let StatusFile::Valid(snapshot) = file else {
        panic!("no valid status file: {file:?}");
    };
    snapshot
}

#[test]
fn should_write_the_starting_mode_before_each_startup_phase_and_the_active_mode_after_it() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let status_dir = tempdir().unwrap();
    let status_path = status_dir.path().join("status.json");
    let recorder = PhaseRecorder {
        clock: &clock,
        status_path: status_path.clone(),
        first_calls: Mutex::new(Vec::new()),
    };
    let mut api = PhaseApi(&recorder);
    let mut units = PhaseUnits(&recorder);
    let resources = default_resources();
    let storage = MockStorage::default();
    let mut sup = Supervisor::new(
        test_config(&["repo-1", "repo-2"]),
        VmSizing::default(),
        SupervisorSettings {
            status_path: Some(status_path.clone()),
            ..SupervisorSettings::default()
        },
        SupervisorDeps {
            clock: &clock,
            api: &mut api,
            resources: &resources,
            units: &mut units,
            storage: &storage,
            idle: Box::new(SharedIdle::idle()),
        },
    );

    sup.startup(&AtomicBool::new(false)).unwrap();

    let first_calls = recorder.first_calls.lock().unwrap();
    let phases: Vec<StartupPhase> = first_calls.iter().map(|(phase, _)| *phase).collect();
    assert_eq!(
        phases,
        [
            StartupPhase::HostReconcile,
            StartupPhase::Preflight,
            StartupPhase::StaleScan
        ]
    );
    let after_startup = read_status(&status_path).unwrap();
    let mut written: Vec<&StatusSnapshot> =
        first_calls.iter().map(|(_, file)| valid(file)).collect();
    assert!(
        written
            .iter()
            .all(|snapshot| snapshot.mode == StatusMode::Starting)
    );
    written.push(valid(&after_startup));
    assert_eq!(written[3].mode, StatusMode::Active);
    assert!(
        written
            .windows(2)
            .all(|pair| pair[0].updated_unix_secs < pair[1].updated_unix_secs),
        "{written:?}"
    );
}

#[test]
fn should_leave_no_status_file_after_a_failed_preflight() {
    let clock = FakeClock::with_wall(1_700_000_000);
    let (sigterm, drain) = (AtomicBool::new(false), DrainSignals::default());
    let mut api = MockApi::new(MockApiState {
        preflight_fail: true,
        ..MockApiState::default()
    });
    let resources = default_resources();
    let mut units = RecordingUnits::new(MockUnitsState::default());
    let storage = MockStorage::default();
    let status_dir = tempdir().unwrap();
    let status_path = status_dir.path().join("status.json");
    let mut sup = supervisor(
        &clock,
        &mut api,
        &resources,
        &mut units,
        &storage,
        &SharedIdle::idle(),
        Some(status_path.clone()),
    );

    assert!(sup.run(&sigterm, &drain).is_err());
    assert_eq!(read_status(&status_path).unwrap(), StatusFile::Missing);
}
