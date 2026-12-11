use std::time::Instant;

use github_runner::{
    config::RepoKey,
    slot::state::{RunnerRef, SlotState},
};

fn repo() -> RepoKey {
    RepoKey {
        owner: "example-org".to_owned(),
        name: "example-repo".to_owned(),
    }
}

fn runner() -> RunnerRef {
    RunnerRef {
        repo: repo(),
        runner_id: 42,
        runner_name: "aegis-vm-box-s0-1-1".to_owned(),
    }
}

#[test]
fn should_count_the_failed_tries_of_the_clean_and_the_kill_of_each_state() {
    let now = Instant::now();
    let rows = [
        (SlotState::Idle, None),
        (
            SlotState::Starting {
                repo: repo(),
                runner: Some(runner()),
                deadline: now,
            },
            None,
        ),
        (
            SlotState::WaitingForPickup {
                runner: runner(),
                deadline: now,
            },
            None,
        ),
        (
            SlotState::DeletingRunner {
                runner: runner(),
                deadline: now,
            },
            None,
        ),
        (
            SlotState::Running {
                runner: runner(),
                busy_since: now,
                job: None,
                deadline: now,
            },
            None,
        ),
        (
            SlotState::Stopping {
                runner: Some(runner()),
                queue_reaper_on_exit: true,
                deadline: now,
            },
            None,
        ),
        (
            SlotState::ForceKilling {
                runner: Some(runner()),
                queue_reaper_on_exit: true,
                deadline: now,
                attempts: 1,
            },
            Some(0),
        ),
        (
            SlotState::ForceKilling {
                runner: Some(runner()),
                queue_reaper_on_exit: true,
                deadline: now,
                attempts: 3,
            },
            Some(2),
        ),
        (SlotState::Cleaning { attempts: 0 }, Some(0)),
        (SlotState::Cleaning { attempts: 2 }, Some(2)),
        (
            SlotState::QuarantinedUnit {
                runner: Some(runner()),
                queue_reaper_on_exit: true,
                retry_at: now,
                attempts: 1,
            },
            Some(1),
        ),
        (
            SlotState::QuarantinedClean {
                retry_at: now,
                attempts: 1,
            },
            Some(1),
        ),
        (
            SlotState::ShutdownStuckUnit {
                runner: Some(runner()),
            },
            None,
        ),
    ];
    for (state, expected) in rows {
        assert_eq!(state.failures(), expected, "{state:?}");
    }
}
