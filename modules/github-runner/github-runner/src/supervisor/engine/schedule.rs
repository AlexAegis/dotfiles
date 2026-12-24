use std::sync::atomic::{AtomicBool, Ordering};

use super::Supervisor;
use crate::{
    scheduler::AdmissionLimits,
    slot::state::{SlotEvent, SupervisorMode},
};

impl Supervisor<'_> {
    pub(super) fn schedule_idle_slots(&mut self, abort: &AtomicBool) {
        if abort.load(Ordering::Acquire) || self.mode != SupervisorMode::Active {
            return;
        }
        let now = self.deps.clock.now();
        let mut queued_counts = self.poller.queued_counts(&self.rate_limits, now);
        self.provision_backoff
            .filter_queued(&mut queued_counts, now, &self.rate_limits);
        let demand = self.poller.queued_demand();
        let host_idle = self.idle_reading.is_idle();
        let now_unix = self.deps.clock.wall_unix_secs();
        self.idle_gate
            .filter_queued(&mut queued_counts, &demand, host_idle, now_unix);
        self.queue_wait = self.idle_gate.queue_wait(
            &self.poller.known_demand(),
            &self.scheduler.in_flight(&self.slots, now),
            host_idle,
            now_unix,
        );
        let resources = match self.deps.resources.snapshot() {
            Ok(resources) => resources,
            Err(err) => {
                eprintln!("aegis-runner: host resource snapshot failed: {err}");
                return;
            }
        };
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
            if !self.poller.serves(&repo)
                || self.provision_backoff.is_backed_off(
                    &repo,
                    self.deps.clock.now(),
                    &self.rate_limits,
                )
            {
                continue;
            }
            self.dispatch_slot_event(slot, SlotEvent::AssignJob { repo }, abort);
        }
    }
}
