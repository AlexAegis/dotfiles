use std::{
    collections::{BTreeSet, VecDeque},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

use anyhow::Result;

use crate::{
    config::{Config, VmSizing, validate_memory_limits},
    github::{
        poller::{RepoPoller, find_busy_slot_indices},
        rate_limit::RepoRateLimits,
    },
    reaper::ReaperQueue,
    reconcile::{BaseImageAgeMonitor, StaleRunnerScanner, reconcile_host_only, run_preflight},
    runtime_state::{StatusSnapshot, remove_status, write_status_atomic},
    scheduler::{AdmissionLimits, Scheduler},
    slot::{
        state::{SlotEvent, SlotState, SupervisorMode},
        transition::transition,
    },
    supervisor::actions::{
        ActionContext, ProvisionBackoff, SupervisorDeps, SupervisorSettings, execute_action,
        log_err,
    },
    systemd_units::{UnitActiveState, VM_SLICE_UNIT, vm_unit_name},
};

const RUNNER_POLL_INTERVAL: Duration = Duration::from_secs(3);

pub struct Supervisor<'a> {
    config: Config,
    sizing: VmSizing,
    settings: SupervisorSettings,
    deps: SupervisorDeps<'a>,
    mode: SupervisorMode,
    shutdown_broadcast: bool,
    slots: Vec<SlotState>,
    scheduler: Scheduler,
    poller: RepoPoller,
    reaper: ReaperQueue,
    stale_scanner: StaleRunnerScanner,
    rate_limits: RepoRateLimits,
    provision_backoff: ProvisionBackoff,
    launch_epoch: u64,
    next_runner_seq: u64,
    next_runner_poll: Instant,
    base_image_monitor: BaseImageAgeMonitor,
}

impl<'a> Supervisor<'a> {
    #[must_use]
    pub fn new(
        config: Config,
        sizing: VmSizing,
        settings: SupervisorSettings,
        deps: SupervisorDeps<'a>,
    ) -> Self {
        let now = deps.clock.now();
        let launch_epoch = deps.clock.wall_unix_secs();
        let slot_count = config.max_concurrent_vms;
        let lag_grace = settings
            .lag_grace
            .unwrap_or_else(|| Duration::from_secs(config.poll_interval_secs.saturating_mul(2)));
        let poller = RepoPoller::new(
            config.repos.clone(),
            config.poll_interval_secs,
            config.queued_fallback_secs,
            config.runner_labels.clone(),
            now,
        );
        let stale_scanner = StaleRunnerScanner::new(
            config.repos.clone(),
            config.hostname_tag.clone(),
            settings.stale_scan_interval,
        );
        let base_image_monitor = BaseImageAgeMonitor::new(settings.stale_scan_interval, now);
        Self {
            scheduler: Scheduler::new(lag_grace),
            config,
            sizing,
            settings,
            deps,
            mode: SupervisorMode::Active,
            shutdown_broadcast: false,
            slots: vec![SlotState::Idle; slot_count],
            poller,
            reaper: ReaperQueue::default(),
            stale_scanner,
            rate_limits: RepoRateLimits::default(),
            provision_backoff: ProvisionBackoff::default(),
            launch_epoch,
            next_runner_seq: 1,
            next_runner_poll: now,
            base_image_monitor,
        }
    }

    pub fn startup(&mut self, abort: &AtomicBool) -> Result<()> {
        let unit_mem = self.deps.units.memory_max_bytes(&vm_unit_name(0))?;
        let slice_mem = self.deps.units.memory_max_bytes(VM_SLICE_UNIT)?;
        validate_memory_limits(
            self.sizing,
            self.config.max_concurrent_vms,
            unit_mem,
            slice_mem,
        )?;
        self.base_image_monitor
            .check_initial(self.deps.storage, self.deps.clock);
        reconcile_host_only(self.deps.units, self.deps.storage, self.deps.clock, abort)?;
        run_preflight(&self.config, self.deps.api, abort)?;
        self.scan_stale_runners(abort);
        self.write_status();
        Ok(())
    }

    pub fn run(&mut self, sigterm: &AtomicBool, sigusr1: &AtomicBool) -> Result<()> {
        self.startup(sigterm)?;
        while !self.step(sigterm, sigusr1) {
            self.deps.clock.sleep(self.settings.loop_tick);
        }
        self.deps.units.release_sleep_inhibit();
        if let Some(path) = &self.settings.status_path {
            remove_status(path);
        }
        Ok(())
    }

    #[must_use]
    pub fn mode(&self) -> SupervisorMode {
        self.mode
    }

    #[must_use]
    pub fn slots(&self) -> &[SlotState] {
        &self.slots
    }

    pub fn step(&mut self, sigterm: &AtomicBool, sigusr1: &AtomicBool) -> bool {
        self.process_signals(sigterm, sigusr1);
        self.rate_limits.prune(self.deps.clock.now());
        self.poll_vm_units(sigterm);
        for slot in 0..self.slots.len() {
            self.dispatch_slot_event(slot, SlotEvent::Tick, sigterm);
        }
        self.sync_sleep_inhibit();
        if self.is_exit_ready() {
            self.write_status();
            return true;
        }
        if self.mode != SupervisorMode::ShuttingDown && !sigterm.load(Ordering::Acquire) {
            self.base_image_monitor
                .refresh_if_due(self.deps.storage, self.deps.clock);
            self.poll_starting_runners(sigterm);
            if !sigterm.load(Ordering::Acquire) {
                self.scan_stale_runners(sigterm);
            }
            if !sigterm.load(Ordering::Acquire) {
                self.reaper.process_due(
                    self.deps.api,
                    &mut self.rate_limits,
                    self.deps.clock,
                    sigterm,
                );
            }
            if self.mode == SupervisorMode::Active && !sigterm.load(Ordering::Acquire) {
                self.poller.poll_due(
                    self.deps.api,
                    &mut self.slots,
                    &mut self.rate_limits,
                    self.deps.clock,
                    sigterm,
                );
                self.process_signals(sigterm, sigusr1);
                if self.mode == SupervisorMode::Active && !sigterm.load(Ordering::Acquire) {
                    self.schedule_idle_slots(sigterm);
                }
            }
        }
        if sigterm.load(Ordering::Acquire) || sigusr1.load(Ordering::Acquire) {
            self.process_signals(sigterm, sigusr1);
        }
        self.sync_sleep_inhibit();
        self.write_status();
        self.is_exit_ready()
    }

    fn process_signals(&mut self, sigterm: &AtomicBool, sigusr1: &AtomicBool) {
        if sigterm.load(Ordering::Acquire) {
            self.mode = SupervisorMode::ShuttingDown;
        } else if sigusr1.swap(false, Ordering::AcqRel) {
            self.mode = self.mode.on_drain_requested();
        }
        if self.mode == SupervisorMode::ShuttingDown && !self.shutdown_broadcast {
            self.shutdown_broadcast = true;
            for slot in 0..self.slots.len() {
                self.dispatch_slot_event(slot, SlotEvent::Shutdown, sigterm);
            }
        }
    }

    fn poll_vm_units(&mut self, abort: &AtomicBool) {
        for slot in 0..self.slots.len() {
            if matches!(
                self.slots[slot],
                SlotState::Idle | SlotState::Cleaning { .. } | SlotState::QuarantinedClean { .. }
            ) {
                continue;
            }
            let unit = vm_unit_name(slot);
            let status = match self.deps.units.unit_status(&unit) {
                Ok(status) => status,
                Err(err) => {
                    eprintln!("aegis-runner: unit_status({unit}) failed: {err}");
                    continue;
                }
            };
            match (&self.slots[slot], status.active_state) {
                (SlotState::Starting { .. }, UnitActiveState::Active) => {
                    self.dispatch_slot_event(slot, SlotEvent::UnitActive, abort);
                }
                (_, state) if state.is_exited() && !status.has_pending_job => {
                    let now = self.deps.clock.now();
                    match &self.slots[slot] {
                        SlotState::Starting { repo, .. } => {
                            let retry_at = self
                                .provision_backoff
                                .record_host_failure(now, &self.settings.deadlines);
                            self.poller.request_refresh(repo, retry_at);
                        }
                        SlotState::WaitingForPickup { runner, .. } => {
                            let retry_at = self
                                .provision_backoff
                                .record_host_failure(now, &self.settings.deadlines);
                            self.poller.request_refresh(&runner.repo, retry_at);
                        }
                        SlotState::Running {
                            runner,
                            observed_in_jobs: false,
                            ..
                        } => self.poller.note_unobserved_job_finished(&runner.repo, now),
                        SlotState::Stopping {
                            runner: Some(runner),
                            ..
                        }
                        | SlotState::ForceKilling {
                            runner: Some(runner),
                            ..
                        }
                        | SlotState::QuarantinedUnit {
                            runner: Some(runner),
                            ..
                        } => self.poller.request_refresh(&runner.repo, now),
                        _ => {}
                    }
                    self.dispatch_slot_event(slot, SlotEvent::UnitExited, abort);
                }
                _ => {}
            }
        }
    }

    fn poll_starting_runners(&mut self, abort: &AtomicBool) {
        if self.deps.clock.now() < self.next_runner_poll {
            return;
        }
        if let Some(busy_slots) = find_busy_slot_indices(
            &self.slots,
            self.deps.api,
            &mut self.rate_limits,
            self.deps.clock,
            abort,
        ) {
            self.next_runner_poll = self.deps.clock.now() + RUNNER_POLL_INTERVAL;
            for slot in busy_slots {
                self.dispatch_slot_event(slot, SlotEvent::RunnerBusy, abort);
            }
        }
    }

    fn scan_stale_runners(&mut self, abort: &AtomicBool) {
        let active: BTreeSet<u64> = self
            .slots
            .iter()
            .filter_map(|s| s.runner().map(|r| r.runner_id))
            .collect();
        self.stale_scanner.scan_due(
            self.deps.api,
            &mut self.reaper,
            &active,
            &mut self.rate_limits,
            self.deps.clock,
            abort,
        );
    }

    fn schedule_idle_slots(&mut self, abort: &AtomicBool) {
        if abort.load(Ordering::Acquire) || self.mode != SupervisorMode::Active {
            return;
        }
        let resources = match self.deps.resources.snapshot() {
            Ok(resources) => resources,
            Err(err) => {
                eprintln!("aegis-runner: host resource snapshot failed: {err}");
                return;
            }
        };
        let now = self.deps.clock.now();
        let mut queued_counts = self.poller.queued_counts(&self.rate_limits, now);
        self.provision_backoff
            .filter_queued(&mut queued_counts, now, &self.rate_limits);
        let limits = AdmissionLimits {
            vm_ram_mib: self.sizing.ram_mib,
            host_reserve_mib: self.config.host_reserve_mib,
            min_free_disk_gib: self.config.min_free_disk_gib,
        };
        let assignments = self.scheduler.plan_assignments(
            self.mode,
            &self.config.repos,
            &queued_counts,
            &self.slots,
            resources,
            limits,
            now,
        );
        for (slot, repo) in assignments {
            if abort.load(Ordering::Acquire) {
                break;
            }
            if self
                .provision_backoff
                .is_backed_off(&repo, self.deps.clock.now(), &self.rate_limits)
            {
                continue;
            }
            self.dispatch_slot_event(slot, SlotEvent::AssignJob { repo }, abort);
        }
    }

    fn dispatch_slot_event(&mut self, slot: usize, initial: SlotEvent, abort: &AtomicBool) {
        let mut pending = VecDeque::from([initial]);
        while let Some(event) = pending.pop_front() {
            let was_running = matches!(self.slots[slot], SlotState::Running { .. });
            let prev = std::mem::replace(&mut self.slots[slot], SlotState::Idle);
            let (next, actions) = transition(
                self.mode,
                prev,
                event,
                self.deps.clock.now(),
                &self.settings.deadlines,
            );
            self.slots[slot] = next;
            if !was_running && let SlotState::Running { runner, .. } = &self.slots[slot] {
                self.provision_backoff.record_running(&runner.repo);
            }
            for action in actions {
                let mut ctx = ActionContext {
                    config: &self.config,
                    sizing: self.sizing,
                    launch_epoch: self.launch_epoch,
                    next_runner_seq: &mut self.next_runner_seq,
                    clock: self.deps.clock,
                    api: self.deps.api,
                    units: self.deps.units,
                    storage: self.deps.storage,
                    reaper: &mut self.reaper,
                    rate_limits: &mut self.rate_limits,
                };
                let outcome = execute_action(&mut ctx, slot, action, abort);
                if let Some(provision) = outcome.provision {
                    self.provision_backoff.record(
                        provision,
                        self.deps.clock.now(),
                        &self.settings.deadlines,
                    );
                }
                if let Some(follow_up) = outcome.follow_up {
                    pending.push_back(follow_up);
                }
            }
        }
    }

    fn sync_sleep_inhibit(&mut self) {
        if self.slots.iter().any(SlotState::requires_sleep_inhibit) {
            let res = self
                .deps
                .units
                .inhibit_sleep("GitHub Actions VM slot active");
            log_err("inhibit_sleep", res);
        } else {
            self.deps.units.release_sleep_inhibit();
        }
    }

    fn is_exit_ready(&self) -> bool {
        self.mode != SupervisorMode::Active
            && self.slots.iter().all(|slot| slot.is_exit_ready(self.mode))
    }

    fn write_status(&self) {
        if let Some(path) = &self.settings.status_path {
            let snapshot = StatusSnapshot::from_supervisor(
                self.mode,
                &self.slots,
                self.deps.clock.wall_unix_secs(),
                self.base_image_monitor.warning(),
            );
            log_err("write_status", write_status_atomic(path, &snapshot));
        }
    }
}
