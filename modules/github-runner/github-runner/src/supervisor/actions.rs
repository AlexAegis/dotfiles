use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use crate::{
    clock::Clock,
    config::{Config, RepoKey, VmSizing},
    github::{
        http::RateLimitedError,
        model::format_runner_name,
        rate_limit::RepoRateLimits,
        rest::{DeleteRunnerResult, GitHubApi},
        visibility::RepositoryNotPrivateError,
    },
    host_resources::HostResources,
    idle::signal::IdleSignal,
    reaper::ReaperQueue,
    slot::state::{DeleteOutcome, RunnerRef, SlotAction, SlotDeadlines, SlotEvent},
    slot_files::SlotStorage,
    systemd_units::{SIGKILL_NUM, UnitControl, vm_unit_name},
};

const LOOP_TICK: Duration = Duration::from_secs(1);
const DEFAULT_STALE_SCAN_INTERVAL: Duration = Duration::from_mins(10);

#[derive(Debug, Clone)]
pub struct SupervisorSettings {
    pub deadlines: SlotDeadlines,
    pub lag_grace: Option<Duration>,
    pub loop_tick: Duration,
    pub stale_scan_interval: Duration,
    pub status_path: Option<PathBuf>,
}

impl Default for SupervisorSettings {
    fn default() -> Self {
        Self {
            deadlines: SlotDeadlines::default(),
            lag_grace: None,
            loop_tick: LOOP_TICK,
            stale_scan_interval: DEFAULT_STALE_SCAN_INTERVAL,
            status_path: None,
        }
    }
}

pub struct SupervisorDeps<'a> {
    pub clock: &'a dyn Clock,
    pub api: &'a mut dyn GitHubApi,
    pub resources: &'a dyn HostResources,
    pub units: &'a mut dyn UnitControl,
    pub storage: &'a dyn SlotStorage,
    pub idle: Box<dyn IdleSignal>,
}

pub(super) enum ProvisionOutcome {
    RepoFailed(RepoKey),
    HostFailed,
}

#[derive(Default)]
pub(super) struct ProvisionBackoff {
    host: Option<(u32, Instant)>,
    repos: BTreeMap<RepoKey, (u32, Instant)>,
}

impl ProvisionBackoff {
    pub(super) fn is_backed_off(
        &self,
        repo: &RepoKey,
        now: Instant,
        rate_limits: &RepoRateLimits,
    ) -> bool {
        self.host.is_some_and(|(_, retry_at)| now < retry_at)
            || self
                .repos
                .get(repo)
                .is_some_and(|(_, retry_at)| now < *retry_at)
            || rate_limits.is_limited(repo, now)
    }

    pub(super) fn filter_queued(
        &self,
        counts: &mut BTreeMap<RepoKey, usize>,
        now: Instant,
        rate_limits: &RepoRateLimits,
    ) {
        for (repo, count) in counts {
            if self.is_backed_off(repo, now, rate_limits) {
                *count = 0;
            }
        }
    }

    pub(super) fn record_running(&mut self, repo: &RepoKey) {
        self.host = None;
        self.repos.remove(repo);
    }

    pub(super) fn record_host_failure(
        &mut self,
        now: Instant,
        deadlines: &SlotDeadlines,
    ) -> Instant {
        let (attempts, prev_until) = self
            .host
            .map_or((1, now), |(prev, until)| (prev.saturating_add(1), until));
        let until = prev_until.max(now + deadlines.quarantine_backoff(attempts));
        self.host = Some((attempts, until));
        until
    }

    pub(super) fn record(
        &mut self,
        outcome: ProvisionOutcome,
        now: Instant,
        deadlines: &SlotDeadlines,
    ) {
        match outcome {
            ProvisionOutcome::RepoFailed(repo) => {
                let (attempts, prev_until) = self
                    .repos
                    .get(&repo)
                    .map_or((1, now), |&(prev, until)| (prev.saturating_add(1), until));
                let until = prev_until.max(now + deadlines.quarantine_backoff(attempts));
                self.repos.insert(repo, (attempts, until));
            }
            ProvisionOutcome::HostFailed => {
                self.record_host_failure(now, deadlines);
            }
        }
    }
}

#[derive(Default)]
pub(super) struct ActionOutcome {
    pub follow_up: Option<SlotEvent>,
    pub provision: Option<ProvisionOutcome>,
    pub not_private: Option<RepoKey>,
}

pub(super) struct ActionContext<'a> {
    pub config: &'a Config,
    pub sizing: VmSizing,
    pub launch_epoch: u64,
    pub next_runner_seq: &'a mut u64,
    pub clock: &'a dyn Clock,
    pub api: &'a mut dyn GitHubApi,
    pub units: &'a mut dyn UnitControl,
    pub storage: &'a dyn SlotStorage,
    pub reaper: &'a mut ReaperQueue,
    pub rate_limits: &'a mut RepoRateLimits,
}

pub(super) fn execute_action(
    ctx: &mut ActionContext<'_>,
    slot: usize,
    action: SlotAction,
    abort: &AtomicBool,
) -> ActionOutcome {
    let unit = vm_unit_name(slot);
    match action {
        SlotAction::ProvisionAndStart { repo } => provision_and_start(ctx, slot, repo, abort),
        SlotAction::DeleteRunner(runner) => {
            if abort.load(Ordering::Acquire) {
                return ActionOutcome::default();
            }
            let outcome = match ctx.api.delete_runner(&runner.repo, runner.runner_id, abort) {
                Ok(DeleteRunnerResult::Deleted) => DeleteOutcome::Deleted,
                Ok(DeleteRunnerResult::NotFound) => DeleteOutcome::NotFound,
                Ok(DeleteRunnerResult::Busy422) => DeleteOutcome::Busy422,
                Ok(DeleteRunnerResult::RateLimited { retry_after }) => {
                    let done = ctx.clock.now();
                    eprintln!(
                        "aegis-runner: delete_runner {} for {} rate limited, retry after {}s",
                        runner.runner_id,
                        runner.repo,
                        retry_after.as_secs()
                    );
                    ctx.rate_limits.record(&runner.repo, done, retry_after);
                    DeleteOutcome::RateLimited(retry_after)
                }
                Err(err) => {
                    if !abort.load(Ordering::Acquire) {
                        eprintln!(
                            "aegis-runner: delete_runner {} for {} failed: {err}",
                            runner.runner_id, runner.repo
                        );
                    }
                    DeleteOutcome::Failed
                }
            };
            ActionOutcome {
                follow_up: Some(SlotEvent::DeleteResult(outcome)),
                provision: None,
                not_private: None,
            }
        }
        SlotAction::QueueReaper { runner, delay } => {
            ctx.reaper.enqueue(runner, ctx.clock.now() + delay);
            ActionOutcome::default()
        }
        SlotAction::StopUnit => {
            log_err(&format!("stop_unit({unit})"), ctx.units.stop_unit(&unit));
            ActionOutcome::default()
        }
        SlotAction::KillUnit => {
            log_err(
                &format!("kill_unit({unit})"),
                ctx.units.kill_unit(&unit, SIGKILL_NUM),
            );
            ActionOutcome::default()
        }
        SlotAction::CleanLocalFiles => match ctx.storage.clean_slot(slot) {
            Ok(()) => ActionOutcome {
                follow_up: Some(SlotEvent::CleanDone),
                provision: None,
                not_private: None,
            },
            Err(err) => {
                eprintln!("aegis-runner: clean_slot({slot}) failed: {err}");
                ActionOutcome {
                    follow_up: Some(SlotEvent::CleanFailed),
                    provision: None,
                    not_private: None,
                }
            }
        },
        SlotAction::ResetFailedUnit => {
            let _ = ctx.units.reset_failed_unit(&unit);
            ActionOutcome::default()
        }
        SlotAction::LogStuckUnit => {
            eprintln!("aegis-runner: shutdown leaving stuck VM unit {unit}");
            ActionOutcome::default()
        }
    }
}

fn provision_and_start(
    ctx: &mut ActionContext<'_>,
    slot: usize,
    repo: RepoKey,
    abort: &AtomicBool,
) -> ActionOutcome {
    if abort.load(Ordering::Acquire) {
        return ActionOutcome {
            follow_up: Some(SlotEvent::StartFailed(None)),
            provision: None,
            not_private: None,
        };
    }
    let seq = *ctx.next_runner_seq;
    *ctx.next_runner_seq = ctx.next_runner_seq.saturating_add(1);
    let runner_name = format_runner_name(&ctx.config.hostname_tag, slot, ctx.launch_epoch, seq);
    let jit =
        match ctx
            .api
            .generate_jitconfig(&repo, &runner_name, &ctx.config.runner_labels, abort)
        {
            Ok(jit) => jit,
            Err(err) => {
                if let Some(not_private) = err.downcast_ref::<RepositoryNotPrivateError>() {
                    return ActionOutcome {
                        follow_up: Some(SlotEvent::StartFailed(None)),
                        provision: None,
                        not_private: Some(not_private.repo.clone()),
                    };
                }
                let provision = if abort.load(Ordering::Acquire) {
                    None
                } else {
                    let done = ctx.clock.now();
                    eprintln!(
                        "aegis-runner: slot {slot} generate_jitconfig for {repo} failed: {err}"
                    );
                    if let Some(rl) = err.downcast_ref::<RateLimitedError>() {
                        ctx.rate_limits.record(&repo, done, rl.retry_after);
                        None
                    } else {
                        Some(ProvisionOutcome::RepoFailed(repo))
                    }
                };
                return ActionOutcome {
                    follow_up: Some(SlotEvent::StartFailed(None)),
                    provision,
                    not_private: None,
                };
            }
        };
    let runner = RunnerRef {
        repo: repo.clone(),
        runner_id: jit.runner.id,
        runner_name: jit.runner.name,
    };
    if abort.load(Ordering::Acquire) {
        return ActionOutcome {
            follow_up: Some(SlotEvent::StartFailed(Some(runner))),
            provision: None,
            not_private: None,
        };
    }
    if let Err(err) = ctx
        .storage
        .prepare_slot(slot, &jit.encoded_jit_config, ctx.sizing.disk_gib)
    {
        eprintln!("aegis-runner: slot {slot} prepare failed: {err}");
        return ActionOutcome {
            follow_up: Some(SlotEvent::StartFailed(Some(runner))),
            provision: Some(ProvisionOutcome::HostFailed),
            not_private: None,
        };
    }
    if abort.load(Ordering::Acquire) {
        return ActionOutcome {
            follow_up: Some(SlotEvent::StartFailed(Some(runner))),
            provision: None,
            not_private: None,
        };
    }
    let unit = vm_unit_name(slot);
    let _ = ctx.units.reset_failed_unit(&unit);
    if let Err(err) = ctx.units.start_unit(&unit) {
        eprintln!("aegis-runner: slot {slot} start failed: {err}");
        return ActionOutcome {
            follow_up: Some(SlotEvent::StartFailed(Some(runner))),
            provision: Some(ProvisionOutcome::HostFailed),
            not_private: None,
        };
    }
    ActionOutcome {
        follow_up: Some(SlotEvent::StartDispatched { runner }),
        provision: None,
        not_private: None,
    }
}

pub(super) fn log_err(context: &str, result: anyhow::Result<()>) {
    if let Err(err) = result {
        eprintln!("aegis-runner: {context} failed: {err}");
    }
}
