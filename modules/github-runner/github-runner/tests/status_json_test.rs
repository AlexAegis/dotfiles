use std::{process, time::Instant};

use github_runner::{
    config::RepoKey,
    runtime_state::{IdleStatus, StatusMode, StatusSnapshot},
    slot::state::{RunnerRef, RunningJob, SlotState, SupervisorMode},
};
use serde_json::{Value, json};

#[test]
fn should_write_the_status_file_with_its_field_names_and_mode_strings() {
    let now = Instant::now();
    let running = SlotState::Running {
        runner: RunnerRef {
            repo: RepoKey {
                owner: "example-org".to_owned(),
                name: "example-repo".to_owned(),
            },
            runner_id: 42,
            runner_name: "aegis-vm-box-s0-1-1".to_owned(),
        },
        busy_since: now,
        job: Some(RunningJob {
            job_id: 100,
            run_id: Some(7),
            name: "build".to_owned(),
        }),
        deadline: now,
    };
    let quarantined = SlotState::QuarantinedClean {
        retry_at: now,
        attempts: 1,
    };
    let snapshot = StatusSnapshot::from_supervisor(
        SupervisorMode::ShuttingDown.into(),
        &[running, quarantined],
        1_700_000_000,
        false,
        IdleStatus::default(),
    );

    assert_eq!(
        serde_json::to_value(&snapshot).unwrap(),
        json!({
            "format_version": 1,
            "pid": process::id(),
            "mode": "shutting_down",
            "updated_unix_secs": 1_700_000_000,
            "base_image_age_warning": false,
            "drain_only_signal": true,
            "idle": {
                "host_state": "",
                "host_busy_percent": null,
                "waiting_jobs": 0,
                "oldest_waiting_job_age_secs": null
            },
            "slots": [
                {
                    "slot": 0,
                    "state": "running",
                    "repo": "example-org/example-repo",
                    "runner_name": "aegis-vm-box-s0-1-1",
                    "job": { "job_id": 100, "run_id": 7, "name": "build" }
                },
                {
                    "slot": 1,
                    "state": "quarantined_clean",
                    "repo": null,
                    "runner_name": null,
                    "failures": 1
                }
            ]
        })
    );
}

#[test]
fn should_write_and_print_each_status_mode_as_its_string() {
    let modes = [
        (StatusMode::Starting, "starting"),
        (StatusMode::Active, "active"),
        (StatusMode::Draining, "draining"),
        (StatusMode::ShuttingDown, "shutting_down"),
    ];
    for (mode, text) in modes {
        assert_eq!(mode.as_str(), text);
        assert_eq!(
            serde_json::to_value(mode).unwrap(),
            Value::String(mode.as_str().to_owned())
        );
        assert_eq!(format!("{mode}"), mode.as_str());
        assert_eq!(
            serde_json::from_value::<StatusMode>(Value::String(text.to_owned())).unwrap(),
            mode
        );
    }
}

#[test]
fn should_read_a_status_file_without_the_drain_only_signal_as_false() {
    let snapshot = StatusSnapshot::from_supervisor(
        SupervisorMode::Active.into(),
        &[SlotState::Idle],
        1_700_000_000,
        false,
        IdleStatus::default(),
    );
    let mut older = serde_json::to_value(&snapshot).unwrap();
    older
        .as_object_mut()
        .unwrap()
        .remove("drain_only_signal")
        .unwrap();
    let read: StatusSnapshot = serde_json::from_value(older).unwrap();
    assert!(!read.drain_only_signal);
}
