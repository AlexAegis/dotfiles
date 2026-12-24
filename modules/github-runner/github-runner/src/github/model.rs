use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

use serde::{Deserialize, Serialize};

use crate::{
    config::is_standard_label,
    github::queued_demand::{QueuedDemand, parse_created_at},
    job_page::display_name,
    slot::state::RunningJob,
};

pub const RUNNER_NAME_PREFIX: &str = "aegis-vm-";
pub const MAX_RETRY_AFTER_SECS: u64 = 3600;

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct WorkflowRunsResponse {
    #[serde(default)]
    pub workflow_runs: Vec<WorkflowRun>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct WorkflowRun {
    pub id: u64,
    #[serde(default)]
    pub status: Option<String>,
}

impl WorkflowRun {
    #[must_use]
    pub fn is_active(&self) -> bool {
        self.status.as_deref().is_some_and(|status| {
            matches!(
                status.to_ascii_lowercase().as_str(),
                "queued" | "in_progress" | "waiting" | "pending" | "requested"
            )
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct JobsResponse {
    #[serde(default)]
    pub jobs: Vec<WorkflowJob>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct WorkflowJob {
    pub id: u64,
    pub status: String,
    #[serde(default)]
    pub labels: Vec<String>,
    #[serde(default)]
    pub runner_name: Option<String>,
    #[serde(default)]
    pub created_at: Option<String>,
    #[serde(default)]
    pub run_id: Option<u64>,
    #[serde(default)]
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct RunnersResponse {
    #[serde(default)]
    pub runners: Vec<GitHubRunner>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct GitHubRunner {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub busy: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct JitConfigRequest {
    pub name: String,
    pub runner_group_id: u64,
    pub labels: Vec<String>,
    pub work_folder: String,
}

#[derive(Clone, PartialEq, Eq, Deserialize)]
pub struct JitConfigResponse {
    pub runner: GitHubRunner,
    pub encoded_jit_config: String,
}

impl fmt::Debug for JitConfigResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JitConfigResponse")
            .field("runner", &self.runner)
            .field("encoded_jit_config", &"<redacted>")
            .finish()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RepoJobSnapshot {
    pub queued: QueuedDemand,
    pub jobs_without_created_at: BTreeSet<u64>,
    pub non_queued_jobs: BTreeMap<String, RunningJob>,
}

#[must_use]
pub fn labels_match(job_labels: &[String], runner_labels: &[String]) -> bool {
    if job_labels.is_empty() || runner_labels.is_empty() {
        return false;
    }
    let mut has_self_hosted = false;
    let mut has_custom = false;
    for job_label in job_labels {
        if !runner_labels
            .iter()
            .any(|candidate| candidate.eq_ignore_ascii_case(job_label))
        {
            return false;
        }
        if job_label.eq_ignore_ascii_case("self-hosted") {
            has_self_hosted = true;
        }
        if !is_standard_label(job_label) {
            has_custom = true;
        }
    }
    has_self_hosted && has_custom
}

#[must_use]
pub fn aggregate_jobs<'a>(
    jobs: impl IntoIterator<Item = &'a WorkflowJob>,
    runner_labels: &[String],
) -> RepoJobSnapshot {
    let mut seen_ids = BTreeSet::new();
    let mut snapshot = RepoJobSnapshot::default();
    let mut queued_created_at = Vec::new();
    for job in jobs {
        if !seen_ids.insert(job.id) {
            continue;
        }
        if job.status.eq_ignore_ascii_case("queued") {
            if labels_match(&job.labels, runner_labels) {
                let created = job.created_at.as_deref().and_then(parse_created_at);
                if created.is_none() {
                    snapshot.jobs_without_created_at.insert(job.id);
                }
                queued_created_at.push(created);
            }
        } else if let Some(runner_name) = &job.runner_name
            && !runner_name.is_empty()
        {
            snapshot.non_queued_jobs.insert(
                runner_name.clone(),
                RunningJob {
                    job_id: job.id,
                    run_id: job.run_id,
                    name: display_name(job.name.as_deref().unwrap_or_default()),
                },
            );
        }
    }
    snapshot.queued = QueuedDemand::new(queued_created_at);
    snapshot
}

#[must_use]
pub fn parse_next_link(header: &str) -> Option<String> {
    for part in header.split(',') {
        let mut segments = part.split(';');
        let Some(url_segment) = segments.next() else {
            continue;
        };
        let trimmed = url_segment.trim();
        let Some(url) = trimmed.strip_prefix('<').and_then(|s| s.strip_suffix('>')) else {
            continue;
        };
        let is_next = segments.any(|param| {
            let Some((key, value)) = param.trim().split_once('=') else {
                return false;
            };
            if !key.trim().eq_ignore_ascii_case("rel") {
                return false;
            }
            let unquoted = value.trim().trim_matches('"');
            unquoted
                .split_whitespace()
                .any(|token| token.eq_ignore_ascii_case("next"))
        });
        if is_next && !url.is_empty() {
            return Some(url.to_owned());
        }
    }
    None
}

#[must_use]
pub fn parse_retry_after_secs(header: &str) -> Option<u64> {
    let secs = header.trim().parse::<u64>().ok()?;
    Some(secs.min(MAX_RETRY_AFTER_SECS))
}

#[must_use]
pub fn format_runner_name(hostname_tag: &str, slot: usize, launch_epoch: u64, seq: u64) -> String {
    format!("{RUNNER_NAME_PREFIX}{hostname_tag}-s{slot}-{launch_epoch:x}-{seq}")
}

#[must_use]
pub fn is_managed_runner_name(name: &str, hostname_tag: &str) -> bool {
    let prefix = format!("{RUNNER_NAME_PREFIX}{hostname_tag}-s");
    let Some(rest) = name.strip_prefix(&prefix) else {
        return false;
    };
    let Some((slot_part, suffix)) = rest.split_once('-') else {
        return false;
    };
    let Some((epoch_hex, seq_part)) = suffix.split_once('-') else {
        return false;
    };
    !slot_part.is_empty()
        && slot_part.bytes().all(|b| b.is_ascii_digit())
        && !epoch_hex.is_empty()
        && epoch_hex.bytes().all(|b| b.is_ascii_hexdigit())
        && !seq_part.is_empty()
        && seq_part.bytes().all(|b| b.is_ascii_digit())
}
