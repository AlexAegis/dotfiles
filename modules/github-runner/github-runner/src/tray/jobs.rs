use crate::{
    config::RepoKey,
    job_page::{GitHubPageUrl, actions_url, display_name, job_url},
    runtime_state::SlotStatusSummary,
    slot::state::RunningJob,
    tray::{observation::RunnerObservation, slot_phase::SlotPhase},
};

/// The menu entry of a slot that waits for a job or runs one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobEntry {
    pub label: String,
    pub url: Option<GitHubPageUrl>,
}

/// The entry of slot `slot` in a trusted status file.
#[must_use]
pub fn job_entry(observation: &RunnerObservation, slot: usize) -> Option<JobEntry> {
    let summary = observation
        .snapshot()?
        .slots
        .iter()
        .find(|summary| summary.slot == slot)?;
    SlotPhase::of(&summary.state)
        .has_job_entry()
        .then(|| entry_of(summary))
}

fn entry_of(summary: &SlotStatusSummary) -> JobEntry {
    let raw_repo = summary.repo.as_deref().unwrap_or_default();
    let Ok(repo) = RepoKey::parse(raw_repo) else {
        return JobEntry {
            label: display_name(&format!("{raw_repo}: {}", summary.state)),
            url: None,
        };
    };
    match &summary.job {
        Some(job) => JobEntry {
            label: format!("{repo}: {}", job_name(job)),
            url: Some(job_url(&repo, job)),
        },
        None => JobEntry {
            label: format!("{repo}: {}", summary.state),
            url: Some(actions_url(&repo)),
        },
    }
}

fn job_name(job: &RunningJob) -> String {
    let name = display_name(&job.name);
    if name.is_empty() {
        format!("job {}", job.job_id)
    } else {
        name
    }
}

/// The slots with an entry.
#[must_use]
pub fn job_count(observation: &RunnerObservation) -> usize {
    count_slots(observation, SlotPhase::has_job_entry)
}

/// The running jobs, which a restart or a stop of the supervisor cancels.
#[must_use]
pub fn running_jobs(observation: &RunnerObservation) -> usize {
    count_slots(observation, |phase| phase == SlotPhase::Running)
}

fn count_slots(observation: &RunnerObservation, counts: impl Fn(SlotPhase) -> bool) -> usize {
    observation.snapshot().map_or(0, |snapshot| {
        snapshot
            .slots
            .iter()
            .filter(|summary| counts(SlotPhase::of(&summary.state)))
            .count()
    })
}
