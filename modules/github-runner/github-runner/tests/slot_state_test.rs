use std::time::{Duration, Instant};

use github_runner::{
    config::RepoKey,
    slot::{
        state::{
            DeleteOutcome, RunnerRef, SlotAction, SlotDeadlines, SlotEvent, SlotState,
            SupervisorMode,
        },
        transition::transition,
    },
};

fn sample_repo() -> RepoKey {
    RepoKey {
        owner: "example-org".to_owned(),
        name: "example-repo".to_owned(),
    }
}

fn sample_runner() -> RunnerRef {
    RunnerRef {
        repo: sample_repo(),
        runner_id: 42,
        runner_name: "aegis-vm-host-s0-1-1".to_owned(),
    }
}

fn all_modes() -> [SupervisorMode; 3] {
    [
        SupervisorMode::Active,
        SupervisorMode::Draining,
        SupervisorMode::ShuttingDown,
    ]
}

fn all_states(t0: Instant) -> Vec<SlotState> {
    let r = sample_runner();
    vec![
        SlotState::Idle,
        SlotState::Starting {
            repo: sample_repo(),
            runner: None,
            deadline: t0 + Duration::from_secs(60),
        },
        SlotState::Starting {
            repo: sample_repo(),
            runner: Some(r.clone()),
            deadline: t0 + Duration::from_secs(60),
        },
        SlotState::WaitingForPickup {
            runner: r.clone(),
            deadline: t0 + Duration::from_secs(90),
        },
        SlotState::DeletingRunner {
            runner: r.clone(),
            deadline: t0 + Duration::from_secs(10),
        },
        SlotState::Running {
            runner: r.clone(),
            busy_since: t0,
            observed_in_jobs: false,
            deadline: t0 + Duration::from_mins(365),
        },
        SlotState::Stopping {
            runner: Some(r.clone()),
            queue_reaper_on_exit: true,
            deadline: t0 + Duration::from_secs(20),
        },
        SlotState::ForceKilling {
            runner: Some(r.clone()),
            queue_reaper_on_exit: true,
            deadline: t0 + Duration::from_secs(10),
            attempts: 1,
        },
        SlotState::Cleaning { attempts: 0 },
        SlotState::QuarantinedUnit {
            runner: Some(r.clone()),
            queue_reaper_on_exit: true,
            retry_at: t0 + Duration::from_secs(10),
            attempts: 1,
        },
        SlotState::QuarantinedClean {
            retry_at: t0 + Duration::from_secs(10),
            attempts: 1,
        },
        SlotState::ShutdownStuckUnit { runner: Some(r) },
    ]
}

fn all_events() -> Vec<SlotEvent> {
    let repo = sample_repo();
    let runner = sample_runner();
    vec![
        SlotEvent::AssignJob { repo },
        SlotEvent::StartDispatched {
            runner: runner.clone(),
        },
        SlotEvent::StartFailed(None),
        SlotEvent::StartFailed(Some(runner)),
        SlotEvent::UnitActive,
        SlotEvent::RunnerBusy,
        SlotEvent::DeleteResult(DeleteOutcome::Deleted),
        SlotEvent::DeleteResult(DeleteOutcome::NotFound),
        SlotEvent::DeleteResult(DeleteOutcome::Busy422),
        SlotEvent::DeleteResult(DeleteOutcome::RateLimited(Duration::from_secs(30))),
        SlotEvent::DeleteResult(DeleteOutcome::Failed),
        SlotEvent::UnitExited,
        SlotEvent::CleanDone,
        SlotEvent::CleanFailed,
        SlotEvent::Shutdown,
        SlotEvent::Tick,
    ]
}

fn is_handled_before_deadline(mode: SupervisorMode, state: &SlotState, event: &SlotEvent) -> bool {
    matches!(
        (mode, state, event),
        (
            SupervisorMode::Active,
            SlotState::Idle,
            SlotEvent::AssignJob { .. }
        ) | (
            _,
            SlotState::Starting { runner: None, .. },
            SlotEvent::StartDispatched { .. }
        ) | (
            _,
            SlotState::Starting { .. },
            SlotEvent::StartFailed(_) | SlotEvent::UnitExited | SlotEvent::Shutdown
        ) | (
            _,
            SlotState::Starting {
                runner: Some(_),
                ..
            },
            SlotEvent::UnitActive | SlotEvent::RunnerBusy
        ) | (
            _,
            SlotState::WaitingForPickup { .. },
            SlotEvent::RunnerBusy | SlotEvent::UnitExited | SlotEvent::Shutdown
        ) | (
            _,
            SlotState::DeletingRunner { .. },
            SlotEvent::DeleteResult(_) | SlotEvent::UnitExited | SlotEvent::Shutdown
        ) | (
            _,
            SlotState::Running { .. } | SlotState::QuarantinedUnit { .. },
            SlotEvent::UnitExited | SlotEvent::Shutdown
        ) | (
            _,
            SlotState::Stopping { .. }
                | SlotState::ForceKilling { .. }
                | SlotState::ShutdownStuckUnit { .. },
            SlotEvent::UnitExited
        ) | (
            _,
            SlotState::Cleaning { .. },
            SlotEvent::CleanDone | SlotEvent::CleanFailed
        )
    )
}

#[test]
fn mode_transitions_cover_drain_and_double_drain() {
    assert_eq!(
        SupervisorMode::Active.on_drain_requested(),
        SupervisorMode::Draining
    );
    assert_eq!(
        SupervisorMode::Draining.on_drain_requested(),
        SupervisorMode::ShuttingDown
    );
    assert_eq!(
        SupervisorMode::ShuttingDown.on_drain_requested(),
        SupervisorMode::ShuttingDown
    );
}

#[test]
fn exhaustive_transition_matrix_is_total_and_invalid_triples_are_noops() {
    let t0 = Instant::now();
    let deadlines = SlotDeadlines::default();
    let mut visited = 0usize;
    let empty: Vec<SlotAction> = Vec::new();

    for mode in all_modes() {
        for state in all_states(t0) {
            for event in all_events() {
                visited += 1;
                let (next, actions) =
                    transition(mode, state.clone(), event.clone(), t0, &deadlines);
                if is_handled_before_deadline(mode, &state, &event) {
                    assert!(
                        next != state || !actions.is_empty(),
                        "handled triple ({mode:?}, {state:?}, {event:?}) produced a no-op"
                    );
                } else {
                    assert_eq!(
                        next, state,
                        "invalid triple ({mode:?}, {state:?}, {event:?}) mutated state"
                    );
                    assert_eq!(
                        actions, empty,
                        "invalid triple ({mode:?}, {state:?}, {event:?}) emitted actions"
                    );
                }
            }
        }
    }
    assert_eq!(visited, 3 * 12 * 16);
}

#[test]
fn starting_handles_start_failed_runner_busy_and_unit_active() {
    let t0 = Instant::now();
    let deadlines = SlotDeadlines::default();

    let (starting, actions) = transition(
        SupervisorMode::Active,
        SlotState::Idle,
        SlotEvent::AssignJob {
            repo: sample_repo(),
        },
        t0,
        &deadlines,
    );
    assert_eq!(
        actions,
        vec![SlotAction::ProvisionAndStart {
            repo: sample_repo()
        }]
    );

    let (c_none, a_none) = transition(
        SupervisorMode::Active,
        starting.clone(),
        SlotEvent::StartFailed(None),
        t0,
        &deadlines,
    );
    assert_eq!(c_none, SlotState::Cleaning { attempts: 0 });
    assert_eq!(a_none, vec![SlotAction::CleanLocalFiles]);

    let (c_some, a_some) = transition(
        SupervisorMode::Active,
        starting.clone(),
        SlotEvent::StartFailed(Some(sample_runner())),
        t0,
        &deadlines,
    );
    assert_eq!(c_some, SlotState::Cleaning { attempts: 0 });
    assert_eq!(
        a_some,
        vec![
            SlotAction::QueueReaper {
                runner: sample_runner(),
                delay: Duration::ZERO,
            },
            SlotAction::CleanLocalFiles
        ]
    );

    let (dispatched, _) = transition(
        SupervisorMode::Active,
        starting,
        SlotEvent::StartDispatched {
            runner: sample_runner(),
        },
        t0,
        &deadlines,
    );
    let (waiting, wait_actions) = transition(
        SupervisorMode::Active,
        dispatched.clone(),
        SlotEvent::UnitActive,
        t0 + Duration::from_secs(1),
        &deadlines,
    );
    assert!(matches!(waiting, SlotState::WaitingForPickup { .. }));
    assert_eq!(wait_actions, Vec::new());

    let (running, running_actions) = transition(
        SupervisorMode::Active,
        dispatched,
        SlotEvent::RunnerBusy,
        t0 + Duration::from_secs(2),
        &deadlines,
    );
    assert!(matches!(running, SlotState::Running { .. }));
    assert_eq!(running_actions, Vec::new());
}

#[test]
fn deleting_runner_handles_204_404_422_503_and_timeout_decoupled_from_local_clean() {
    let t0 = Instant::now();
    let deadlines = SlotDeadlines::default();
    let waiting = SlotState::WaitingForPickup {
        runner: sample_runner(),
        deadline: t0 + deadlines.pickup,
    };

    let (deleting, del_actions) = transition(
        SupervisorMode::Active,
        waiting,
        SlotEvent::Tick,
        t0 + deadlines.pickup,
        &deadlines,
    );
    assert!(matches!(deleting, SlotState::DeletingRunner { .. }));
    assert_eq!(del_actions, vec![SlotAction::DeleteRunner(sample_runner())]);

    let (running_422, actions_422) = transition(
        SupervisorMode::Active,
        deleting.clone(),
        SlotEvent::DeleteResult(DeleteOutcome::Busy422),
        t0 + deadlines.pickup + Duration::from_secs(1),
        &deadlines,
    );
    assert!(matches!(running_422, SlotState::Running { .. }));
    assert_eq!(actions_422, Vec::new());

    for ok_outcome in [DeleteOutcome::Deleted, DeleteOutcome::NotFound] {
        let (stopping, actions) = transition(
            SupervisorMode::Active,
            deleting.clone(),
            SlotEvent::DeleteResult(ok_outcome),
            t0 + deadlines.pickup + Duration::from_secs(1),
            &deadlines,
        );
        assert!(matches!(stopping, SlotState::Stopping { .. }));
        assert_eq!(actions, vec![SlotAction::StopUnit]);
    }

    let (stopping_fail, actions_fail) = transition(
        SupervisorMode::Active,
        deleting.clone(),
        SlotEvent::DeleteResult(DeleteOutcome::Failed),
        t0 + deadlines.pickup + Duration::from_secs(1),
        &deadlines,
    );
    assert_eq!(
        actions_fail,
        vec![
            SlotAction::QueueReaper {
                runner: sample_runner(),
                delay: Duration::from_secs(15),
            },
            SlotAction::StopUnit,
        ]
    );
    let (cleaning, clean_actions) = transition(
        SupervisorMode::Active,
        stopping_fail,
        SlotEvent::UnitExited,
        t0 + deadlines.pickup + Duration::from_secs(2),
        &deadlines,
    );
    assert_eq!(cleaning, SlotState::Cleaning { attempts: 0 });
    assert_eq!(clean_actions, vec![SlotAction::CleanLocalFiles]);
    let (idle, idle_actions) = transition(
        SupervisorMode::Active,
        cleaning,
        SlotEvent::CleanDone,
        t0 + deadlines.pickup + Duration::from_secs(2),
        &deadlines,
    );
    assert_eq!(idle, SlotState::Idle);
    assert_eq!(idle_actions, vec![SlotAction::ResetFailedUnit]);

    let (stopping_timeout, timeout_actions) = transition(
        SupervisorMode::Active,
        deleting,
        SlotEvent::Tick,
        t0 + deadlines.pickup + deadlines.delete,
        &deadlines,
    );
    assert!(matches!(stopping_timeout, SlotState::Stopping { .. }));
    assert_eq!(
        timeout_actions,
        vec![
            SlotAction::QueueReaper {
                runner: sample_runner(),
                delay: Duration::from_secs(15),
            },
            SlotAction::StopUnit,
        ]
    );
}
