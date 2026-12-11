use std::time::{Duration, Instant};

use github_runner::{
    config::RepoKey,
    slot::{
        state::{
            DeleteOutcome, RunnerRef, RunningJob, SlotAction, SlotDeadlines, SlotEvent, SlotState,
            SupervisorMode,
        },
        transition::transition,
    },
};

fn sample_runner() -> RunnerRef {
    RunnerRef {
        repo: RepoKey {
            owner: "example-org".to_owned(),
            name: "example-repo".to_owned(),
        },
        runner_id: 42,
        runner_name: "aegis-vm-host-s0-1-1".to_owned(),
    }
}

#[test]
fn force_killing_quarantine_backoff_and_shutdown_suppression() {
    let t0 = Instant::now();
    let deadlines = SlotDeadlines::default();

    let stopping = SlotState::Stopping {
        runner: Some(sample_runner()),
        queue_reaper_on_exit: true,
        deadline: t0 + deadlines.stop,
    };
    let (fk1, actions_fk1) = transition(
        SupervisorMode::Active,
        stopping,
        SlotEvent::Tick,
        t0 + deadlines.stop,
        &deadlines,
    );
    assert!(matches!(fk1, SlotState::ForceKilling { attempts: 1, .. }));
    assert_eq!(actions_fk1, vec![SlotAction::KillUnit]);

    let (exited_fk, exited_fk_actions) = transition(
        SupervisorMode::Active,
        fk1.clone(),
        SlotEvent::UnitExited,
        t0 + deadlines.stop + Duration::from_secs(1),
        &deadlines,
    );
    assert_eq!(exited_fk, SlotState::Cleaning { attempts: 0 });
    assert_eq!(
        exited_fk_actions,
        vec![
            SlotAction::QueueReaper {
                runner: sample_runner(),
                delay: Duration::ZERO,
            },
            SlotAction::CleanLocalFiles,
        ]
    );

    let (exited_fk_no_reap, exited_fk_no_reap_actions) = transition(
        SupervisorMode::Active,
        SlotState::ForceKilling {
            runner: Some(sample_runner()),
            queue_reaper_on_exit: false,
            deadline: t0 + deadlines.stop + deadlines.kill,
            attempts: 1,
        },
        SlotEvent::UnitExited,
        t0 + deadlines.stop + Duration::from_secs(1),
        &deadlines,
    );
    assert_eq!(exited_fk_no_reap, SlotState::Cleaning { attempts: 0 });
    assert_eq!(exited_fk_no_reap_actions, vec![SlotAction::CleanLocalFiles]);

    let t_q1 = t0 + deadlines.stop + deadlines.kill;
    let (q1, actions_q1) = transition(
        SupervisorMode::Active,
        fk1,
        SlotEvent::Tick,
        t_q1,
        &deadlines,
    );
    assert!(matches!(q1, SlotState::QuarantinedUnit { attempts: 1, .. }));
    assert_eq!(actions_q1, Vec::new());

    let (suppressed, suppressed_actions) = transition(
        SupervisorMode::ShuttingDown,
        q1.clone(),
        SlotEvent::Tick,
        t_q1 + Duration::from_secs(600),
        &deadlines,
    );
    assert_eq!(suppressed, q1);
    assert_eq!(suppressed_actions, Vec::new());

    let (fk2, actions_fk2) = transition(
        SupervisorMode::Active,
        q1,
        SlotEvent::Tick,
        t_q1 + Duration::from_secs(10),
        &deadlines,
    );
    assert!(matches!(fk2, SlotState::ForceKilling { attempts: 2, .. }));
    assert_eq!(actions_fk2, vec![SlotAction::KillUnit]);

    let t_stuck = t_q1 + Duration::from_secs(10) + deadlines.kill;
    let (stuck, stuck_actions) = transition(
        SupervisorMode::ShuttingDown,
        fk2,
        SlotEvent::Tick,
        t_stuck,
        &deadlines,
    );
    assert!(matches!(stuck, SlotState::ShutdownStuckUnit { .. }));
    assert!(stuck.is_exit_ready(SupervisorMode::ShuttingDown));
    assert!(!stuck.is_exit_ready(SupervisorMode::Draining));
    assert!(!stuck.is_exit_ready(SupervisorMode::Active));
    assert_eq!(stuck_actions, vec![SlotAction::LogStuckUnit]);
}

#[test]
fn clean_failure_quarantines_retries_when_active_and_suppresses_in_shutdown() {
    let t0 = Instant::now();
    let deadlines = SlotDeadlines::default();

    let (quarantined, actions) = transition(
        SupervisorMode::Active,
        SlotState::Cleaning { attempts: 0 },
        SlotEvent::CleanFailed,
        t0,
        &deadlines,
    );
    assert_eq!(
        quarantined,
        SlotState::QuarantinedClean {
            retry_at: t0 + Duration::from_secs(10),
            attempts: 1,
        }
    );
    assert_eq!(actions, Vec::new());
    assert!(quarantined.is_exit_ready(SupervisorMode::ShuttingDown));
    assert!(quarantined.is_exit_ready(SupervisorMode::Draining));
    assert!(!quarantined.is_exit_ready(SupervisorMode::Active));
    assert!(!quarantined.requires_sleep_inhibit());

    let (suppressed, suppressed_actions) = transition(
        SupervisorMode::ShuttingDown,
        quarantined.clone(),
        SlotEvent::Tick,
        t0 + Duration::from_secs(600),
        &deadlines,
    );
    assert_eq!(suppressed, quarantined);
    assert_eq!(suppressed_actions, Vec::new());

    let (retrying, retry_actions) = transition(
        SupervisorMode::Active,
        quarantined,
        SlotEvent::Tick,
        t0 + Duration::from_secs(10),
        &deadlines,
    );
    assert_eq!(retrying, SlotState::Cleaning { attempts: 1 });
    assert_eq!(retry_actions, vec![SlotAction::CleanLocalFiles]);

    let (idle, idle_actions) = transition(
        SupervisorMode::Active,
        retrying,
        SlotEvent::CleanDone,
        t0 + Duration::from_secs(11),
        &deadlines,
    );
    assert_eq!(idle, SlotState::Idle);
    assert_eq!(idle_actions, vec![SlotAction::ResetFailedUnit]);
}

#[test]
fn shutdown_with_idle_slot0_and_stopping_slot1_preserves_stopping_deadline() {
    let t0 = Instant::now();
    let deadlines = SlotDeadlines::default();
    let slot1 = SlotState::Stopping {
        runner: Some(sample_runner()),
        queue_reaper_on_exit: true,
        deadline: t0 + Duration::from_secs(5),
    };

    let (next0, act0) = transition(
        SupervisorMode::ShuttingDown,
        SlotState::Idle,
        SlotEvent::Shutdown,
        t0,
        &deadlines,
    );
    assert_eq!(next0, SlotState::Idle);
    assert_eq!(act0, Vec::new());

    let (next1, act1) = transition(
        SupervisorMode::ShuttingDown,
        slot1.clone(),
        SlotEvent::Shutdown,
        t0 + Duration::from_secs(1),
        &deadlines,
    );
    assert_eq!(next1, slot1);
    assert_eq!(act1, Vec::new());
}

#[test]
fn deleting_runner_rate_limit_queues_reaper_with_retry_after() {
    let t0 = Instant::now();
    let deadlines = SlotDeadlines::default();
    let deleting = SlotState::DeletingRunner {
        runner: sample_runner(),
        deadline: t0 + deadlines.delete,
    };
    let (stopping_rl, actions_rl) = transition(
        SupervisorMode::Active,
        deleting,
        SlotEvent::DeleteResult(DeleteOutcome::RateLimited(Duration::from_secs(45))),
        t0 + Duration::from_secs(1),
        &deadlines,
    );
    assert!(matches!(stopping_rl, SlotState::Stopping { .. }));
    assert_eq!(
        actions_rl,
        vec![
            SlotAction::QueueReaper {
                runner: sample_runner(),
                delay: Duration::from_secs(45),
            },
            SlotAction::StopUnit,
        ]
    );
}

#[test]
fn starting_deadline_transitions_to_stopping_and_reaps_minted_runner() {
    let t0 = Instant::now();
    let deadlines = SlotDeadlines::default();
    let runner = sample_runner();

    let starting_no_runner = SlotState::Starting {
        repo: runner.repo.clone(),
        runner: None,
        deadline: t0 + deadlines.start,
    };
    let (still_starting, before_actions) = transition(
        SupervisorMode::Active,
        starting_no_runner.clone(),
        SlotEvent::Tick,
        t0 + deadlines.start.saturating_sub(Duration::from_secs(1)),
        &deadlines,
    );
    assert_eq!(still_starting, starting_no_runner);
    assert_eq!(before_actions, Vec::new());

    let (stop_no_runner, stop_no_runner_actions) = transition(
        SupervisorMode::Active,
        starting_no_runner,
        SlotEvent::Tick,
        t0 + deadlines.start,
        &deadlines,
    );
    assert_eq!(
        stop_no_runner,
        SlotState::Stopping {
            runner: None,
            queue_reaper_on_exit: true,
            deadline: t0 + deadlines.start + deadlines.stop,
        }
    );
    assert_eq!(stop_no_runner_actions, vec![SlotAction::StopUnit]);

    let starting_with_runner = SlotState::Starting {
        repo: runner.repo.clone(),
        runner: Some(runner.clone()),
        deadline: t0 + deadlines.start,
    };
    let (stop_with_runner, stop_with_runner_actions) = transition(
        SupervisorMode::Active,
        starting_with_runner,
        SlotEvent::Tick,
        t0 + deadlines.start,
        &deadlines,
    );
    assert_eq!(
        stop_with_runner,
        SlotState::Stopping {
            runner: Some(runner.clone()),
            queue_reaper_on_exit: true,
            deadline: t0 + deadlines.start + deadlines.stop,
        }
    );
    assert_eq!(stop_with_runner_actions, vec![SlotAction::StopUnit]);

    let (clean_after_start_timeout, clean_actions) = transition(
        SupervisorMode::Active,
        stop_with_runner,
        SlotEvent::UnitExited,
        t0 + deadlines.start + Duration::from_secs(2),
        &deadlines,
    );
    assert_eq!(
        clean_after_start_timeout,
        SlotState::Cleaning { attempts: 0 }
    );
    assert_eq!(
        clean_actions,
        vec![
            SlotAction::QueueReaper {
                runner,
                delay: Duration::ZERO,
            },
            SlotAction::CleanLocalFiles,
        ]
    );
}

#[test]
fn running_deadline_transitions_to_stopping_and_reaps_on_exit() {
    let t0 = Instant::now();
    let deadlines = SlotDeadlines::default();
    let runner = sample_runner();

    let running = SlotState::Running {
        runner: runner.clone(),
        busy_since: t0,
        job: Some(RunningJob {
            job_id: 100,
            run_id: Some(1),
            name: "build".to_owned(),
        }),
        deadline: t0 + deadlines.run,
    };
    let (still_running, run_before_actions) = transition(
        SupervisorMode::Active,
        running.clone(),
        SlotEvent::Tick,
        t0 + deadlines.run.saturating_sub(Duration::from_secs(1)),
        &deadlines,
    );
    assert_eq!(still_running, running);
    assert_eq!(run_before_actions, Vec::new());

    let (stop_running, stop_running_actions) = transition(
        SupervisorMode::Active,
        running,
        SlotEvent::Tick,
        t0 + deadlines.run,
        &deadlines,
    );
    assert_eq!(
        stop_running,
        SlotState::Stopping {
            runner: Some(runner.clone()),
            queue_reaper_on_exit: true,
            deadline: t0 + deadlines.run + deadlines.stop,
        }
    );
    assert_eq!(stop_running_actions, vec![SlotAction::StopUnit]);

    let (clean_running, clean_actions) = transition(
        SupervisorMode::Active,
        stop_running,
        SlotEvent::UnitExited,
        t0 + deadlines.run + Duration::from_secs(2),
        &deadlines,
    );
    assert_eq!(clean_running, SlotState::Cleaning { attempts: 0 });
    assert_eq!(
        clean_actions,
        vec![
            SlotAction::QueueReaper {
                runner,
                delay: Duration::ZERO,
            },
            SlotAction::CleanLocalFiles,
        ]
    );
}
