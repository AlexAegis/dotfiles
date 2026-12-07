use std::time::{Duration, Instant};

use crate::slot::state::{
    DeleteOutcome, RunnerRef, SlotAction, SlotDeadlines, SlotEvent, SlotState, SupervisorMode,
};

const FAILED_DELETE_REAP_DELAY: Duration = Duration::from_secs(15);

#[must_use]
#[expect(
    clippy::too_many_lines,
    reason = "single exhaustive transition table for the closed state machine"
)]
pub fn transition(
    mode: SupervisorMode,
    state: SlotState,
    event: SlotEvent,
    now: Instant,
    deadlines: &SlotDeadlines,
) -> (SlotState, Vec<SlotAction>) {
    match (state, event) {
        (SlotState::Idle, SlotEvent::AssignJob { repo }) if mode == SupervisorMode::Active => (
            SlotState::Starting {
                repo: repo.clone(),
                runner: None,
                deadline: now + deadlines.start,
            },
            vec![SlotAction::ProvisionAndStart { repo }],
        ),
        (
            SlotState::Starting {
                repo,
                runner: None,
                deadline,
            },
            SlotEvent::StartDispatched { runner },
        ) => (
            SlotState::Starting {
                repo,
                runner: Some(runner),
                deadline,
            },
            Vec::new(),
        ),
        (
            SlotState::Starting {
                runner: Some(runner),
                ..
            },
            SlotEvent::UnitActive,
        ) => (
            SlotState::WaitingForPickup {
                runner,
                deadline: now + deadlines.pickup,
            },
            Vec::new(),
        ),
        (
            SlotState::Starting {
                runner: Some(runner),
                ..
            }
            | SlotState::WaitingForPickup { runner, .. },
            SlotEvent::RunnerBusy,
        )
        | (
            SlotState::DeletingRunner { runner, .. },
            SlotEvent::DeleteResult(DeleteOutcome::Busy422),
        ) => (
            SlotState::Running {
                runner,
                busy_since: now,
                observed_in_jobs: false,
                deadline: now + deadlines.run,
            },
            Vec::new(),
        ),
        (SlotState::Starting { runner, .. }, SlotEvent::StartFailed(failed)) => (
            SlotState::Cleaning { attempts: 0 },
            exit_cleanup_actions(failed.or(runner), true),
        ),
        (SlotState::Starting { runner, .. }, SlotEvent::UnitExited) => (
            SlotState::Cleaning { attempts: 0 },
            exit_cleanup_actions(runner, true),
        ),
        (
            SlotState::WaitingForPickup { runner, .. } | SlotState::DeletingRunner { runner, .. },
            SlotEvent::UnitExited,
        ) => (
            SlotState::Cleaning { attempts: 0 },
            exit_cleanup_actions(Some(runner), true),
        ),
        (
            SlotState::Running { .. } | SlotState::ShutdownStuckUnit { .. },
            SlotEvent::UnitExited,
        ) => (
            SlotState::Cleaning { attempts: 0 },
            vec![SlotAction::CleanLocalFiles],
        ),
        (
            SlotState::Stopping {
                runner,
                queue_reaper_on_exit,
                ..
            }
            | SlotState::ForceKilling {
                runner,
                queue_reaper_on_exit,
                ..
            }
            | SlotState::QuarantinedUnit {
                runner,
                queue_reaper_on_exit,
                ..
            },
            SlotEvent::UnitExited,
        ) => (
            SlotState::Cleaning { attempts: 0 },
            exit_cleanup_actions(runner, queue_reaper_on_exit),
        ),
        (SlotState::Starting { runner, .. }, SlotEvent::Shutdown) => {
            stop_state(runner, true, now, deadlines, Vec::new())
        }
        (
            SlotState::Starting {
                runner, deadline, ..
            },
            SlotEvent::Tick,
        ) if now >= deadline => stop_state(runner, true, now, deadlines, Vec::new()),
        (
            SlotState::WaitingForPickup { runner, .. }
            | SlotState::DeletingRunner { runner, .. }
            | SlotState::Running { runner, .. },
            SlotEvent::Shutdown,
        ) => stop_state(Some(runner), true, now, deadlines, Vec::new()),
        (SlotState::WaitingForPickup { runner, deadline }, SlotEvent::Tick) if now >= deadline => (
            SlotState::DeletingRunner {
                runner: runner.clone(),
                deadline: now + deadlines.delete,
            },
            vec![SlotAction::DeleteRunner(runner)],
        ),
        (
            SlotState::DeletingRunner { runner, .. },
            SlotEvent::DeleteResult(DeleteOutcome::Deleted | DeleteOutcome::NotFound),
        ) => stop_state(Some(runner), false, now, deadlines, Vec::new()),
        (
            SlotState::DeletingRunner { runner, .. },
            SlotEvent::DeleteResult(DeleteOutcome::RateLimited(retry_after)),
        ) => stop_state(
            Some(runner.clone()),
            false,
            now,
            deadlines,
            vec![SlotAction::QueueReaper {
                runner,
                delay: retry_after,
            }],
        ),
        (
            SlotState::DeletingRunner { runner, .. },
            SlotEvent::DeleteResult(DeleteOutcome::Failed),
        ) => stop_state(
            Some(runner.clone()),
            false,
            now,
            deadlines,
            vec![SlotAction::QueueReaper {
                runner,
                delay: FAILED_DELETE_REAP_DELAY,
            }],
        ),
        (SlotState::DeletingRunner { runner, deadline }, SlotEvent::Tick) if now >= deadline => {
            stop_state(
                Some(runner.clone()),
                false,
                now,
                deadlines,
                vec![SlotAction::QueueReaper {
                    runner,
                    delay: FAILED_DELETE_REAP_DELAY,
                }],
            )
        }
        (
            SlotState::Running {
                runner, deadline, ..
            },
            SlotEvent::Tick,
        ) if now >= deadline => stop_state(Some(runner), true, now, deadlines, Vec::new()),
        (
            SlotState::Stopping {
                runner,
                queue_reaper_on_exit,
                deadline,
            },
            SlotEvent::Tick,
        ) if now >= deadline => (
            SlotState::ForceKilling {
                runner,
                queue_reaper_on_exit,
                deadline: now + deadlines.kill,
                attempts: 1,
            },
            vec![SlotAction::KillUnit],
        ),
        (
            SlotState::ForceKilling {
                runner,
                queue_reaper_on_exit,
                deadline,
                attempts,
            },
            SlotEvent::Tick,
        ) if now >= deadline => {
            if mode == SupervisorMode::ShuttingDown {
                (
                    SlotState::ShutdownStuckUnit { runner },
                    vec![SlotAction::LogStuckUnit],
                )
            } else {
                (
                    SlotState::QuarantinedUnit {
                        runner,
                        queue_reaper_on_exit,
                        retry_at: now + deadlines.quarantine_backoff(attempts),
                        attempts,
                    },
                    Vec::new(),
                )
            }
        }
        (SlotState::Cleaning { .. }, SlotEvent::CleanDone) => {
            (SlotState::Idle, vec![SlotAction::ResetFailedUnit])
        }
        (SlotState::Cleaning { attempts }, SlotEvent::CleanFailed) => {
            let next_attempts = attempts.saturating_add(1);
            (
                SlotState::QuarantinedClean {
                    retry_at: now + deadlines.quarantine_backoff(next_attempts),
                    attempts: next_attempts,
                },
                Vec::new(),
            )
        }
        (
            SlotState::QuarantinedUnit {
                runner,
                queue_reaper_on_exit,
                attempts,
                ..
            },
            SlotEvent::Shutdown,
        ) => (
            SlotState::ForceKilling {
                runner,
                queue_reaper_on_exit,
                deadline: now + deadlines.kill,
                attempts: attempts.saturating_add(1),
            },
            vec![SlotAction::KillUnit],
        ),
        (
            SlotState::QuarantinedUnit {
                runner,
                queue_reaper_on_exit,
                retry_at,
                attempts,
            },
            SlotEvent::Tick,
        ) if now >= retry_at && mode != SupervisorMode::ShuttingDown => (
            SlotState::ForceKilling {
                runner,
                queue_reaper_on_exit,
                deadline: now + deadlines.kill,
                attempts: attempts.saturating_add(1),
            },
            vec![SlotAction::KillUnit],
        ),
        (SlotState::QuarantinedClean { retry_at, attempts }, SlotEvent::Tick)
            if now >= retry_at && mode != SupervisorMode::ShuttingDown =>
        {
            (
                SlotState::Cleaning { attempts },
                vec![SlotAction::CleanLocalFiles],
            )
        }
        (unchanged, _) => (unchanged, Vec::new()),
    }
}

fn stop_state(
    runner: Option<RunnerRef>,
    queue_reaper_on_exit: bool,
    now: Instant,
    deadlines: &SlotDeadlines,
    mut actions: Vec<SlotAction>,
) -> (SlotState, Vec<SlotAction>) {
    actions.push(SlotAction::StopUnit);
    (
        SlotState::Stopping {
            runner,
            queue_reaper_on_exit,
            deadline: now + deadlines.stop,
        },
        actions,
    )
}

fn exit_cleanup_actions(runner: Option<RunnerRef>, queue_reaper: bool) -> Vec<SlotAction> {
    let mut actions = Vec::new();
    if queue_reaper && let Some(target) = runner {
        actions.push(SlotAction::QueueReaper {
            runner: target,
            delay: Duration::ZERO,
        });
    }
    actions.push(SlotAction::CleanLocalFiles);
    actions
}
