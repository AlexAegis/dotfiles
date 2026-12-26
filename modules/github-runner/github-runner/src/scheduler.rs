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

/// The queued jobs of each repository, the overdue ones among them, the start of
/// the poll that read them and the number of VMs that the load of the host lets
/// start.
#[derive(Debug, Clone, Default)]
pub struct JobDemand {
    pub queued: BTreeMap<RepoKey, usize>,
    pub overdue: BTreeMap<RepoKey, usize>,
    pub read_at: BTreeMap<RepoKey, Instant>,
    pub free_vms: usize,
}

impl JobDemand {
    fn queued_overdue(&self) -> BTreeMap<RepoKey, usize> {
        self.queued
            .iter()
            .map(|(repo, queued)| {
                let overdue = self.overdue.get(repo).copied().unwrap_or(0);
                (repo.clone(), overdue.min(*queued))
            })
            .collect()
    }
}

fn in_flight_counts(
    slots: &[SlotState],
    read_at: &BTreeMap<RepoKey, Instant>,
    lag_grace: Duration,
) -> BTreeMap<RepoKey, usize> {
    let mut in_flight = BTreeMap::new();
    for slot in slots {
        if let Some(repo) = slot.counts_against_queued_demand(read_at, lag_grace) {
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
    read_at: &BTreeMap<RepoKey, Instant>,
    lag_grace: Duration,
) -> BTreeMap<RepoKey, usize> {
    let in_flight = in_flight_counts(slots, read_at, lag_grace);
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
    pub fn in_flight(
        &self,
        slots: &[SlotState],
        read_at: &BTreeMap<RepoKey, Instant>,
    ) -> BTreeMap<RepoKey, usize> {
        in_flight_counts(slots, read_at, self.lag_grace)
    }

    pub fn plan_assignments(
        &mut self,
        mode: SupervisorMode,
        repos: &[RepoKey],
        demand: &JobDemand,
        slots: &[SlotState],
        resources: ResourceSnapshot,
        limits: AdmissionLimits,
    ) -> Vec<(usize, RepoKey)> {
        if mode != SupervisorMode::Active || repos.is_empty() {
            return Vec::new();
        }
        let not_covered = |jobs| net_demand(repos, jobs, slots, &demand.read_at, self.lag_grace);
        let mut queued = not_covered(&demand.queued);
        if queued.is_empty() {
            return Vec::new();
        }
        let mut overdue = not_covered(&demand.queued_overdue());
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
            let load_allows = assignments.len() < demand.free_vms;
            let Some(repo) = self.pick_next_job(repos, &mut queued, &mut overdue, load_allows)
            else {
                break;
            };
            projected.mem_available_mib = projected
                .mem_available_mib
                .saturating_sub(limits.vm_ram_mib);
            assignments.push((slot_idx, repo));
        }
        assignments
    }

    fn pick_next_job(
        &mut self,
        repos: &[RepoKey],
        queued: &mut BTreeMap<RepoKey, usize>,
        overdue: &mut BTreeMap<RepoKey, usize>,
        load_allows: bool,
    ) -> Option<RepoKey> {
        if let Some(repo) = self.pick_next_repo(repos, overdue) {
            if let Some(count) = queued.get_mut(&repo) {
                *count = count.saturating_sub(1);
            }
            return Some(repo);
        }
        if load_allows {
            self.pick_next_repo(repos, queued)
        } else {
            None
        }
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
