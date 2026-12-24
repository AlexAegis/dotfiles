use std::{collections::BTreeMap, fmt, sync::atomic::AtomicBool, time::Duration};

use anyhow::{Context, Result, bail};
use serde::de::DeserializeOwned;

use crate::{
    clock::Clock,
    config::RepoKey,
    github::{
        auth::GitHubAuth,
        http::{GitHubHttp, HttpMethod, RateLimitedError, RawResponse, check_not_aborted},
        model::{
            GitHubRunner, JitConfigRequest, JitConfigResponse, JobsResponse, RunnersResponse,
            WorkflowJob, WorkflowRun, WorkflowRunsResponse,
        },
        visibility::{RepoVisibility, RepositoryNotPrivateError, parse_repo_visibility},
    },
};

pub const DEFAULT_GITHUB_API_BASE: &str = "https://api.github.com";
const MAX_CACHE_ENTRIES: usize = 512;
const MAX_PAGES: usize = 50;
const DEFAULT_RATE_LIMIT_RETRY_SECS: u64 = 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PollResult {
    NotModified,
    Runs(Vec<WorkflowRun>),
    RateLimited { retry_after: Duration },
}

/// A list of runs with a failed page. The runs are those of the pages before it.
#[derive(Debug)]
pub struct IncompleteRunsError {
    pub runs: Vec<WorkflowRun>,
    pub cause: anyhow::Error,
}

impl fmt::Display for IncompleteRunsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:#} after {} runs", self.cause, self.runs.len())
    }
}

impl std::error::Error for IncompleteRunsError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteRunnerResult {
    Deleted,
    NotFound,
    Busy422,
    RateLimited { retry_after: Duration },
}

pub trait GitHubApi {
    fn preflight(&mut self, repo: &RepoKey, abort: &AtomicBool) -> Result<RepoVisibility>;
    fn poll_runs(
        &mut self,
        repo: &RepoKey,
        status_filter: Option<&str>,
        abort: &AtomicBool,
    ) -> Result<PollResult>;
    fn list_run_jobs(
        &mut self,
        repo: &RepoKey,
        run_id: u64,
        abort: &AtomicBool,
    ) -> Result<Vec<WorkflowJob>>;
    fn list_runners(&mut self, repo: &RepoKey, abort: &AtomicBool) -> Result<Vec<GitHubRunner>>;
    fn generate_jitconfig(
        &mut self,
        repo: &RepoKey,
        runner_name: &str,
        labels: &[String],
        abort: &AtomicBool,
    ) -> Result<JitConfigResponse>;
    fn delete_runner(
        &mut self,
        repo: &RepoKey,
        runner_id: u64,
        abort: &AtomicBool,
    ) -> Result<DeleteRunnerResult>;
}

#[derive(Clone)]
struct CachedJobPage {
    etag: String,
    next_url: Option<String>,
    jobs: Vec<WorkflowJob>,
}

pub struct GitHubRestClient<'a> {
    http: GitHubHttp<'a>,
    run_etags: BTreeMap<String, String>,
    job_pages: BTreeMap<String, CachedJobPage>,
}

impl<'a> GitHubRestClient<'a> {
    #[must_use]
    pub fn new(auth: GitHubAuth, clock: &'a dyn Clock, api_base: &str) -> Self {
        Self {
            http: GitHubHttp::new(auth, clock, api_base),
            run_etags: BTreeMap::new(),
            job_pages: BTreeMap::new(),
        }
    }

    fn read_visibility(&mut self, repo: &RepoKey, abort: &AtomicBool) -> Result<RepoVisibility> {
        let url = format!("{}/repos/{repo}", self.http.api_base());
        let res = self
            .http
            .request(HttpMethod::Get, &url, None, None, abort)?;
        if let Some(err) = rate_limited_error(&res) {
            return Err(err);
        }
        if res.status != 200 {
            bail!("GET /repos/{repo} returned HTTP {}", res.status);
        }
        parse_repo_visibility(&res.body)
            .with_context(|| format!("failed to parse the visibility of {repo}"))
    }

    fn list_runs_with_status(
        &mut self,
        repo: &RepoKey,
        status: &str,
        abort: &AtomicBool,
    ) -> Result<PollResult> {
        let url = format!(
            "{}/repos/{repo}/actions/runs?status={status}&per_page=100",
            self.http.api_base()
        );
        let mut runs = Vec::new();
        let read = self.read_pages(
            &format!("poll_runs for {repo}"),
            url,
            |page: WorkflowRunsResponse| runs.extend(page.workflow_runs),
            abort,
        );
        let Err(cause) = read else {
            return Ok(PollResult::Runs(runs));
        };
        match cause.downcast_ref::<RateLimitedError>() {
            Some(limit) => Ok(PollResult::RateLimited {
                retry_after: limit.retry_after,
            }),
            None => Err(IncompleteRunsError { runs, cause }.into()),
        }
    }

    fn read_pages<Page: DeserializeOwned>(
        &mut self,
        request_name: &str,
        first_url: String,
        mut take_page: impl FnMut(Page),
        abort: &AtomicBool,
    ) -> Result<()> {
        let mut next_url = Some(first_url);
        let mut page = 0;
        while let Some(url) = next_url.take() {
            check_not_aborted(abort)?;
            page += 1;
            if page > MAX_PAGES {
                bail!("{request_name} exceeded the pagination limit");
            }
            let res = self
                .http
                .request(HttpMethod::Get, &url, None, None, abort)?;
            if let Some(err) = rate_limited_error(&res) {
                return Err(err);
            }
            if res.status != 200 {
                bail!("{request_name} returned HTTP {}", res.status);
            }
            take_page(
                serde_json::from_str(&res.body)
                    .with_context(|| format!("failed to parse the reply to {request_name}"))?,
            );
            next_url = self.http.verified_next_link(res.link.as_deref())?;
        }
        Ok(())
    }
}

fn retry_after(res: &RawResponse) -> Duration {
    res.retry_after
        .unwrap_or(Duration::from_secs(DEFAULT_RATE_LIMIT_RETRY_SECS))
}

fn rate_limited_error(res: &RawResponse) -> Option<anyhow::Error> {
    res.is_rate_limited().then(|| {
        RateLimitedError {
            retry_after: retry_after(res),
        }
        .into()
    })
}

impl GitHubApi for GitHubRestClient<'_> {
    fn preflight(&mut self, repo: &RepoKey, abort: &AtomicBool) -> Result<RepoVisibility> {
        let base = self.http.api_base().to_owned();
        let runs_url = format!("{base}/repos/{repo}/actions/runs?per_page=1");
        let runs_res = self
            .http
            .request(HttpMethod::Get, &runs_url, None, None, abort)?;
        if runs_res.status != 200 && runs_res.status != 304 {
            bail!(
                "preflight GET actions/runs for {repo} failed with HTTP {}",
                runs_res.status
            );
        }
        let runners_url = format!("{base}/repos/{repo}/actions/runners?per_page=1");
        let runners_res = self
            .http
            .request(HttpMethod::Get, &runners_url, None, None, abort)?;
        if runners_res.status != 200 && runners_res.status != 304 {
            bail!(
                "preflight GET actions/runners for {repo} failed with HTTP {}",
                runners_res.status
            );
        }
        self.read_visibility(repo, abort)
    }

    fn poll_runs(
        &mut self,
        repo: &RepoKey,
        status_filter: Option<&str>,
        abort: &AtomicBool,
    ) -> Result<PollResult> {
        if let Some(status) = status_filter {
            return self.list_runs_with_status(repo, status, abort);
        }
        let url = format!(
            "{}/repos/{repo}/actions/runs?per_page=30",
            self.http.api_base()
        );
        let cached_etag = self.run_etags.get(&url).cloned();
        let res = self
            .http
            .request(HttpMethod::Get, &url, cached_etag.as_deref(), None, abort)?;
        if res.status == 304 {
            return Ok(PollResult::NotModified);
        }
        if res.is_rate_limited() {
            return Ok(PollResult::RateLimited {
                retry_after: retry_after(&res),
            });
        }
        if res.status != 200 {
            bail!("poll_runs for {repo} returned HTTP {}", res.status);
        }
        let parsed: WorkflowRunsResponse = serde_json::from_str(&res.body)
            .with_context(|| format!("failed to parse workflow runs for {repo}"))?;
        if let Some(tag) = res.etag {
            if self.run_etags.len() >= MAX_CACHE_ENTRIES && !self.run_etags.contains_key(&url) {
                self.run_etags.clear();
            }
            self.run_etags.insert(url, tag);
        } else {
            self.run_etags.remove(&url);
        }
        Ok(PollResult::Runs(parsed.workflow_runs))
    }

    fn list_run_jobs(
        &mut self,
        repo: &RepoKey,
        run_id: u64,
        abort: &AtomicBool,
    ) -> Result<Vec<WorkflowJob>> {
        let mut next_url = Some(format!(
            "{}/repos/{repo}/actions/runs/{run_id}/jobs?filter=latest&per_page=100",
            self.http.api_base()
        ));
        let mut all_jobs = Vec::new();
        let mut page = 0;
        while let Some(url) = next_url.take() {
            check_not_aborted(abort)?;
            page += 1;
            if page > MAX_PAGES {
                bail!("exceeded pagination limit for {repo} run {run_id}");
            }
            let cached = self.job_pages.get(&url).cloned();
            let res = self.http.request(
                HttpMethod::Get,
                &url,
                cached.as_ref().map(|entry| entry.etag.as_str()),
                None,
                abort,
            )?;
            if res.status == 304
                && let Some(entry) = cached
            {
                all_jobs.extend(entry.jobs);
                next_url = entry.next_url;
                continue;
            }
            if let Some(err) = rate_limited_error(&res) {
                return Err(err);
            }
            if res.status != 200 {
                bail!(
                    "list_run_jobs for {repo} run {run_id} returned HTTP {}",
                    res.status
                );
            }
            let parsed: JobsResponse = serde_json::from_str(&res.body)
                .with_context(|| format!("failed to parse jobs for {repo} run {run_id}"))?;
            let page_next = self.http.verified_next_link(res.link.as_deref())?;
            if let Some(etag) = res.etag {
                if self.job_pages.len() >= MAX_CACHE_ENTRIES && !self.job_pages.contains_key(&url) {
                    self.job_pages.clear();
                }
                self.job_pages.insert(
                    url,
                    CachedJobPage {
                        etag,
                        next_url: page_next.clone(),
                        jobs: parsed.jobs.clone(),
                    },
                );
            } else {
                self.job_pages.remove(&url);
            }
            all_jobs.extend(parsed.jobs);
            next_url = page_next;
        }
        Ok(all_jobs)
    }

    fn list_runners(&mut self, repo: &RepoKey, abort: &AtomicBool) -> Result<Vec<GitHubRunner>> {
        let url = format!(
            "{}/repos/{repo}/actions/runners?per_page=100",
            self.http.api_base()
        );
        let mut runners = Vec::new();
        self.read_pages(
            &format!("list_runners for {repo}"),
            url,
            |page: RunnersResponse| runners.extend(page.runners),
            abort,
        )?;
        Ok(runners)
    }

    fn generate_jitconfig(
        &mut self,
        repo: &RepoKey,
        runner_name: &str,
        labels: &[String],
        abort: &AtomicBool,
    ) -> Result<JitConfigResponse> {
        if self.read_visibility(repo, abort)? == RepoVisibility::Public {
            return Err(RepositoryNotPrivateError { repo: repo.clone() }.into());
        }
        let url = format!(
            "{}/repos/{repo}/actions/runners/generate-jitconfig",
            self.http.api_base()
        );
        let payload = serde_json::to_string(&JitConfigRequest {
            name: runner_name.to_owned(),
            runner_group_id: 1,
            labels: labels.to_vec(),
            work_folder: "_work".to_owned(),
        })?;
        let res = self
            .http
            .request(HttpMethod::Post, &url, None, Some(&payload), abort)?;
        if let Some(err) = rate_limited_error(&res) {
            return Err(err);
        }
        if res.status != 201 && res.status != 200 {
            bail!("generate_jitconfig for {repo} returned HTTP {}", res.status);
        }
        let parsed: JitConfigResponse = serde_json::from_str(&res.body)
            .with_context(|| format!("failed to parse generate-jitconfig response for {repo}"))?;
        if parsed.encoded_jit_config.is_empty() {
            bail!("generate_jitconfig returned empty encoded_jit_config");
        }
        Ok(parsed)
    }

    fn delete_runner(
        &mut self,
        repo: &RepoKey,
        runner_id: u64,
        abort: &AtomicBool,
    ) -> Result<DeleteRunnerResult> {
        let url = format!(
            "{}/repos/{repo}/actions/runners/{runner_id}",
            self.http.api_base()
        );
        let res = self
            .http
            .request(HttpMethod::Delete, &url, None, None, abort)?;
        match res.status {
            204 | 200 => Ok(DeleteRunnerResult::Deleted),
            404 => Ok(DeleteRunnerResult::NotFound),
            422 => Ok(DeleteRunnerResult::Busy422),
            _ if res.is_rate_limited() => Ok(DeleteRunnerResult::RateLimited {
                retry_after: retry_after(&res),
            }),
            status => bail!("delete_runner {runner_id} for {repo} returned HTTP {status}"),
        }
    }
}
