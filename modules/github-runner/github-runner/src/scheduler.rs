use std::{
    collections::BTreeMap,
    time::{Duration, Instant},
};

use crate::{
    config::RepoKey,
    host_resources::ResourceSnapshot,
    slot::state::{SlotState, SupervisorMode},
};

pub const DEFAULT_LAG_GRACE: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AdmissionLimits {
    pub vm_ram_mib: u64,
    pub host_reserve_mib: u64,
    pub min_free_disk_gib: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdmissionDecision {
    Allowed,
    LowMemory {
        available_mib: u64,
        required_mib: u64,
    },
    LowDisk {
        free_gib: u64,
        required_gib: u64,
    },
}

#[must_use]
pub fn check_admission(resources: ResourceSnapshot, limits: AdmissionLimits) -> AdmissionDecision {
    let required_mib = limits.vm_ram_mib.saturating_add(limits.host_reserve_mib);
    if resources.mem_available_mib < required_mib {
        return AdmissionDecision::LowMemory {
            available_mib: resources.mem_available_mib,
            required_mib,
        };
    }
    if resources.free_disk_gib < limits.min_free_disk_gib {
        return AdmissionDecision::LowDisk {
            free_gib: resources.free_disk_gib,
            required_gib: limits.min_free_disk_gib,
        };
    }
    AdmissionDecision::Allowed
}

fn in_flight_counts(
    slots: &[SlotState],
    now: Instant,
    lag_grace: Duration,
) -> BTreeMap<RepoKey, usize> {
    let mut in_flight = BTreeMap::new();
    for slot in slots {
        if let Some(repo) = slot.counts_against_queued_demand(now, lag_grace) {
            *in_flight.entry(repo.clone()).or_insert(0) += 1;
        }
    }
    in_flight
}

#[must_use]
pub fn net_demand(
    repos: &[RepoKey],
    raw_queued: &BTreeMap<RepoKey, usize>,
    slots: &[SlotState],
    now: Instant,
    lag_grace: Duration,
) -> BTreeMap<RepoKey, usize> {
    let in_flight = in_flight_counts(slots, now, lag_grace);
    let mut demand = BTreeMap::new();
    for repo in repos {
        let queued = raw_queued.get(repo).copied().unwrap_or(0);
        let covered = in_flight.get(repo).copied().unwrap_or(0);
        let remaining = queued.saturating_sub(covered);
        if remaining > 0 {
            demand.insert(repo.clone(), remaining);
        }
    }
    demand
}

#[derive(Debug, Clone)]
pub struct Scheduler {
    cursor: usize,
    lag_grace: Duration,
}

impl Default for Scheduler {
    fn default() -> Self {
        Self::new(DEFAULT_LAG_GRACE)
    }
}

impl Scheduler {
    #[must_use]
    pub const fn new(lag_grace: Duration) -> Self {
        Self {
            cursor: 0,
            lag_grace,
        }
    }

    #[must_use]
    pub fn in_flight(&self, slots: &[SlotState], now: Instant) -> BTreeMap<RepoKey, usize> {
        in_flight_counts(slots, now, self.lag_grace)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "pure planning function takes explicit state slices"
    )]
    pub fn plan_assignments(
        &mut self,
        mode: SupervisorMode,
        repos: &[RepoKey],
        raw_queued: &BTreeMap<RepoKey, usize>,
        slots: &[SlotState],
        resources: ResourceSnapshot,
        limits: AdmissionLimits,
        now: Instant,
    ) -> Vec<(usize, RepoKey)> {
        if mode != SupervisorMode::Active || repos.is_empty() {
            return Vec::new();
        }
        let mut remaining = net_demand(repos, raw_queued, slots, now, self.lag_grace);
        if remaining.is_empty() {
            return Vec::new();
        }
        let mut projected = resources;
        for slot in slots {
            if matches!(
                slot,
                SlotState::Starting { .. } | SlotState::WaitingForPickup { .. }
            ) {
                projected.mem_available_mib = projected
                    .mem_available_mib
                    .saturating_sub(limits.vm_ram_mib);
            }
        }
        let mut assignments = Vec::new();
        for (slot_idx, slot) in slots.iter().enumerate() {
            if !matches!(slot, SlotState::Idle) {
                continue;
            }
            if check_admission(projected, limits) != AdmissionDecision::Allowed {
                break;
            }
            let Some(repo) = self.pick_next_repo(repos, &mut remaining) else {
                break;
            };
            projected.mem_available_mib = projected
                .mem_available_mib
                .saturating_sub(limits.vm_ram_mib);
            assignments.push((slot_idx, repo));
        }
        assignments
    }

    fn pick_next_repo(
        &mut self,
        repos: &[RepoKey],
        remaining: &mut BTreeMap<RepoKey, usize>,
    ) -> Option<RepoKey> {
        let len = repos.len();
        for offset in 0..len {
            let idx = (self.cursor + offset) % len;
            let repo = &repos[idx];
            if let Some(count) = remaining.get_mut(repo)
                && *count > 0
            {
                *count -= 1;
                self.cursor = (idx + 1) % len;
                return Some(repo.clone());
            }
        }
        None
    }
}
