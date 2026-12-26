use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use anyhow::{Result, bail};

use crate::{
    clock::Clock,
    config::{Config, RepoKey},
    github::{
        auth::AbortedError, http::RateLimitedError, model::is_managed_runner_name,
        rate_limit::RepoRateLimits, rest::GitHubApi, visibility::RepoVisibility,
    },
    reaper::ReaperQueue,
    slot::state::RunnerRef,
    slot_files::SlotStorage,
    systemd_units::{SIGKILL_NUM, UnitControl},
};

const STARTUP_STOP_WAIT_SECS: u64 = 20;
const STARTUP_KILL_WAIT_SECS: u64 = 10;
const RECONCILE_POLL_STEP: Duration = Duration::from_millis(250);
const SCAN_TIME_PER_STEP: Duration = Duration::from_secs(1);
pub const BASE_IMAGE_WARN_DAYS: u64 = 45;

pub fn reconcile_host_only(
    units: &mut dyn UnitControl,
    storage: &dyn SlotStorage,
    clock: &dyn Clock,
    abort: &AtomicBool,
) -> Result<()> {
    let active_units = units.list_active_vm_units()?;
    for unit in &active_units {
        if abort.load(Ordering::Acquire) {
            return Err(AbortedError.into());
        }
        if let Err(err) = units.stop_unit(unit) {
            eprintln!("aegis-runner: reconcile stop_unit({unit}) failed: {err}");
        }
    }
    if !active_units.is_empty() {
        let remaining = wait_for_units_exit(
            units,
            clock,
            Duration::from_secs(STARTUP_STOP_WAIT_SECS),
            abort,
        )?;
        if !remaining.is_empty() {
            for unit in &remaining {
                if let Err(err) = units.kill_unit(unit, SIGKILL_NUM) {
                    eprintln!("aegis-runner: reconcile kill_unit({unit}) failed: {err}");
                }
            }
            let stuck = wait_for_units_exit(
                units,
                clock,
                Duration::from_secs(STARTUP_KILL_WAIT_SECS),
                abort,
            )?;
            if !stuck.is_empty() {
                bail!(
                    "reconciliation aborted: VM unit(s) stayed active after SIGKILL: {}",
                    stuck.join(", ")
                );
            }
        }
        for unit in &active_units {
            let _ = units.reset_failed_unit(unit);
        }
    }
    if abort.load(Ordering::Acquire) {
        return Err(AbortedError.into());
    }
    storage.sweep_all_slots()?;
    Ok(())
}

fn wait_for_units_exit(
    units: &dyn UnitControl,
    clock: &dyn Clock,
    timeout: Duration,
    abort: &AtomicBool,
) -> Result<Vec<String>> {
    let deadline = clock.now() + timeout;
    loop {
        if abort.load(Ordering::Acquire) {
            return Err(AbortedError.into());
        }
        let remaining = units.list_active_vm_units()?;
        if remaining.is_empty() || clock.now() >= deadline {
            return Ok(remaining);
        }
        clock.sleep(RECONCILE_POLL_STEP);
    }
}

#[derive(Debug)]
pub struct StaleRunnerScanner {
    repos: Vec<RepoKey>,
    hostname_tag: String,
    interval: Duration,
    next_scan: BTreeMap<RepoKey, Instant>,
}

impl StaleRunnerScanner {
    #[must_use]
    pub fn new(repos: Vec<RepoKey>, hostname_tag: String, interval: Duration) -> Self {
        Self {
            repos,
            hostname_tag,
            interval,
            next_scan: BTreeMap::new(),
        }
    }

    /// Scans the due repositories until `SCAN_TIME_PER_STEP` is over, longest due first.
    pub fn scan_due(
        &mut self,
        api: &mut dyn GitHubApi,
        reaper: &mut ReaperQueue,
        active_runner_ids: &BTreeSet<u64>,
        rate_limits: &mut RepoRateLimits,
        clock: &dyn Clock,
        abort: &AtomicBool,
    ) -> usize {
        self.scan_with_budget(
            api,
            reaper,
            active_runner_ids,
            rate_limits,
            clock,
            abort,
            Some(SCAN_TIME_PER_STEP),
        )
    }

    /// Scans every due repository without a per-step time limit.
    pub fn scan_all(
        &mut self,
        api: &mut dyn GitHubApi,
        reaper: &mut ReaperQueue,
        active_runner_ids: &BTreeSet<u64>,
        rate_limits: &mut RepoRateLimits,
        clock: &dyn Clock,
        abort: &AtomicBool,
    ) -> usize {
        self.scan_with_budget(
            api,
            reaper,
            active_runner_ids,
            rate_limits,
            clock,
            abort,
            None,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn scan_with_budget(
        &mut self,
        api: &mut dyn GitHubApi,
        reaper: &mut ReaperQueue,
        active_runner_ids: &BTreeSet<u64>,
        rate_limits: &mut RepoRateLimits,
        clock: &dyn Clock,
        abort: &AtomicBool,
        budget: Option<Duration>,
    ) -> usize {
        let mut failures = 0;
        let started = clock.now();
        let mut due_repos: Vec<(Option<Instant>, usize, RepoKey)> = Vec::new();
        for (idx, repo) in self.repos.iter().enumerate() {
            let next = self.next_scan.get(repo).copied();
            if next.is_some_and(|due| started < due) {
                continue;
            }
            if let Some(until) = rate_limits.deadline(repo, started) {
                self.next_scan.insert(repo.clone(), until);
                continue;
            }
            due_repos.push((next, idx, repo.clone()));
        }
        due_repos.sort_unstable_by_key(|(next, idx, _)| (*next, *idx));
        for (_, _, repo) in due_repos {
            let now = clock.now();
            if abort.load(Ordering::Acquire) || budget.is_some_and(|limit| now >= started + limit) {
                break;
            }
            if let Some(until) = rate_limits.deadline(&repo, now) {
                self.next_scan.insert(repo, until);
                continue;
            }
            match api.list_runners(&repo, abort) {
                Ok(runners) => {
                    let done = clock.now();
                    for runner in runners {
                        if !runner.busy
                            && !active_runner_ids.contains(&runner.id)
                            && is_managed_runner_name(&runner.name, &self.hostname_tag)
                        {
                            reaper.enqueue(
                                RunnerRef {
                                    repo: repo.clone(),
                                    runner_id: runner.id,
                                    runner_name: runner.name,
                                },
                                done,
                            );
                        }
                    }
                    self.next_scan.insert(repo, done + self.interval);
                }
                Err(err) => {
                    if abort.load(Ordering::Acquire) {
                        break;
                    }
                    failures += 1;
                    let done = clock.now();
                    if let Some(rl) = err.downcast_ref::<RateLimitedError>() {
                        let until = rate_limits.record(&repo, done, rl.retry_after);
                        self.next_scan.insert(repo.clone(), until);
                    } else {
                        self.next_scan.insert(repo.clone(), done + self.interval);
                    }
                    eprintln!("aegis-runner: list_runners failed for {repo}: {err}");
                }
            }
        }
        failures
    }
}

pub fn run_preflight(
    config: &Config,
    api: &mut dyn GitHubApi,
    abort: &AtomicBool,
) -> Result<Vec<RepoKey>> {
    let mut public_repos = Vec::new();
    for repo in &config.repos {
        if abort.load(Ordering::Acquire) {
            return Err(AbortedError.into());
        }
        if api.preflight(repo, abort)? == RepoVisibility::Public {
            public_repos.push(repo.clone());
        }
    }
    Ok(public_repos)
}

#[derive(Debug)]
pub struct BaseImageAgeMonitor {
    interval: Duration,
    next_check: Instant,
    warning_active: bool,
}

impl BaseImageAgeMonitor {
    #[must_use]
    pub fn new(interval: Duration, now: Instant) -> Self {
        Self {
            interval,
            next_check: now + interval,
            warning_active: false,
        }
    }

    pub fn check_initial(&mut self, storage: &dyn SlotStorage, clock: &dyn Clock) -> bool {
        let warning = check_base_image_warning(storage, clock);
        self.warning_active = warning;
        self.next_check = clock.now() + self.interval;
        warning
    }

    pub fn refresh_if_due(&mut self, storage: &dyn SlotStorage, clock: &dyn Clock) -> bool {
        let now = clock.now();
        if now < self.next_check {
            return self.warning_active;
        }
        self.next_check = now + self.interval;
        let msg = base_image_warning_message(storage, clock);
        let active = msg.is_some();
        if active
            && !self.warning_active
            && let Some(text) = msg
        {
            eprintln!("aegis-runner: warning: {text}");
        }
        self.warning_active = active;
        active
    }

    #[must_use]
    pub const fn warning(&self) -> bool {
        self.warning_active
    }
}

fn base_image_warning_message(storage: &dyn SlotStorage, clock: &dyn Clock) -> Option<String> {
    match storage.base_image_age_days(clock.wall_unix_secs()) {
        Ok(Some(days)) if days > BASE_IMAGE_WARN_DAYS => Some(format!(
            "base.qcow2 is {days} days old (threshold {BASE_IMAGE_WARN_DAYS} days)"
        )),
        Ok(Some(_)) => None,
        Ok(None) => Some("base.qcow2 is missing".to_owned()),
        Err(err) => Some(format!("failed to stat base.qcow2: {err}")),
    }
}

pub fn check_base_image_warning(storage: &dyn SlotStorage, clock: &dyn Clock) -> bool {
    if let Some(msg) = base_image_warning_message(storage, clock) {
        eprintln!("aegis-runner: warning: {msg}");
        true
    } else {
        false
    }
}
