use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
};

use crate::github::model::{WorkflowJob, aggregate_jobs};

const RUNS_READ_PER_POLL: usize = 30;
const RUNS_OF_OLDEST_JOBS: usize = 10;

#[derive(Debug, Default)]
struct RunRead {
    poll: u64,
    failures: u32,
    jobs: Vec<WorkflowJob>,
    oldest_queued: Option<u64>,
}

/// The jobs of the active runs of a repository, each run as last read.
#[derive(Debug, Default)]
pub struct KnownJobs {
    polls: u64,
    reads: BTreeMap<u64, RunRead>,
}

impl KnownJobs {
    /// Forgets the runs that are not active and returns the runs to read in this poll. The runs of
    /// the oldest jobs alternate with those that take turns, so a poll that ends early reads both.
    pub fn start_poll(&mut self, active: &BTreeSet<u64>) -> Vec<u64> {
        self.polls += 1;
        self.reads.retain(|run_id, _| active.contains(run_id));
        let oldest = self.runs_of_oldest_jobs();
        let mut in_turns: Vec<u64> = active.iter().copied().collect();
        in_turns.retain(|run_id| !oldest.contains(run_id));
        in_turns.sort_by_key(|run_id| (self.last_poll(*run_id), Reverse(*run_id)));
        in_turns.truncate(RUNS_READ_PER_POLL - oldest.len());
        let mut in_turns = in_turns.into_iter();
        let mut chosen = Vec::new();
        for run_id in oldest {
            chosen.push(run_id);
            chosen.extend(in_turns.next());
        }
        chosen.extend(in_turns);
        chosen
    }

    pub fn record(&mut self, run_id: u64, jobs: Vec<WorkflowJob>, runner_labels: &[String]) {
        let read = RunRead {
            poll: self.polls,
            failures: 0,
            oldest_queued: aggregate_jobs(&jobs, runner_labels).queued.oldest(),
            jobs,
        };
        self.reads.insert(run_id, read);
    }

    /// Keeps the jobs of the last good read.
    pub fn record_failure(&mut self, run_id: u64) {
        let read = self.reads.entry(run_id).or_default();
        read.poll = self.polls;
        read.failures = read.failures.saturating_add(1);
    }

    /// Whether a read of this poll failed for a run whose read before did not.
    #[must_use]
    pub fn has_new_failure(&self) -> bool {
        self.reads_of_this_poll().any(|read| read.failures == 1)
    }

    pub fn jobs(&self) -> impl Iterator<Item = &WorkflowJob> {
        self.reads.values().flat_map(|read| &read.jobs)
    }

    pub fn jobs_read_in_this_poll(&self) -> impl Iterator<Item = &WorkflowJob> {
        self.reads_of_this_poll()
            .filter(|read| read.failures == 0)
            .flat_map(|read| &read.jobs)
    }

    fn reads_of_this_poll(&self) -> impl Iterator<Item = &RunRead> {
        self.reads.values().filter(|read| read.poll == self.polls)
    }

    fn last_poll(&self, run_id: u64) -> u64 {
        self.reads.get(&run_id).map_or(0, |read| read.poll)
    }

    fn runs_of_oldest_jobs(&self) -> Vec<u64> {
        let mut by_oldest_job: Vec<(u64, u64, u64)> = self
            .reads
            .iter()
            .filter(|(_, read)| read.failures <= 1)
            .filter_map(|(run_id, read)| Some((read.oldest_queued?, *run_id, read.poll)))
            .collect();
        by_oldest_job.sort_unstable();
        by_oldest_job.truncate(RUNS_OF_OLDEST_JOBS);
        by_oldest_job
            .sort_unstable_by_key(|&(oldest_queued, run_id, poll)| (poll, oldest_queued, run_id));
        by_oldest_job
            .into_iter()
            .map(|(_, run_id, _)| run_id)
            .collect()
    }
}
