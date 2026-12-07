use std::{
    fmt,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use anyhow::{Result, bail};
use ureq::Agent;

use crate::{
    clock::Clock,
    github::{
        auth::{AbortedError, GitHubAuth, SecretString, build_http_agent, redact_secrets},
        model::{MAX_RETRY_AFTER_SECS, parse_next_link, parse_retry_after_secs},
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RateLimitedError {
    pub retry_after: Duration,
}

impl fmt::Display for RateLimitedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "GitHub API rate limited, retry after {}s",
            self.retry_after.as_secs()
        )
    }
}

impl std::error::Error for RateLimitedError {}

#[derive(Clone, Copy)]
pub enum HttpMethod {
    Get,
    Post,
    Delete,
}

impl HttpMethod {
    const fn label(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Delete => "DELETE",
        }
    }
}

pub struct RawResponse {
    pub status: u16,
    pub etag: Option<String>,
    pub link: Option<String>,
    pub retry_after: Option<Duration>,
    pub body: String,
}

impl RawResponse {
    #[must_use]
    pub fn is_rate_limited(&self) -> bool {
        self.status == 429 || (self.status == 403 && self.retry_after.is_some())
    }
}

pub struct GitHubHttp<'a> {
    api_base: String,
    agent: Agent,
    auth: GitHubAuth,
    clock: &'a dyn Clock,
}

impl<'a> GitHubHttp<'a> {
    #[must_use]
    pub fn new(auth: GitHubAuth, clock: &'a dyn Clock, api_base: &str) -> Self {
        Self {
            api_base: api_base.trim_end_matches('/').to_owned(),
            agent: build_http_agent(),
            auth,
            clock,
        }
    }

    #[must_use]
    pub fn api_base(&self) -> &str {
        &self.api_base
    }

    pub fn request(
        &mut self,
        method: HttpMethod,
        url: &str,
        if_none_match: Option<&str>,
        json_body: Option<&str>,
        abort: &AtomicBool,
    ) -> Result<RawResponse> {
        let token = self.token_checked(abort)?;
        let res = self.send_once(method, url, if_none_match, json_body, &token, abort)?;
        if res.status == 401 && self.auth.invalidate_cached_token() {
            let refreshed = self.token_checked(abort)?;
            return self.send_once(method, url, if_none_match, json_body, &refreshed, abort);
        }
        Ok(res)
    }

    pub fn verified_next_link(&self, link_header: Option<&str>) -> Result<Option<String>> {
        let Some(next) = link_header.and_then(parse_next_link) else {
            return Ok(None);
        };
        let Some(rest) = next.strip_prefix(&self.api_base) else {
            bail!("refusing pagination Link outside configured API base");
        };
        if !rest.starts_with('/') || rest.starts_with("//") || rest.contains('\\') {
            bail!("refusing pagination Link outside configured API base");
        }
        Ok(Some(next))
    }

    fn token_checked(&mut self, abort: &AtomicBool) -> Result<SecretString> {
        check_not_aborted(abort)?;
        let token = self.auth.bearer_token(self.clock, abort)?;
        check_not_aborted(abort)?;
        Ok(token)
    }

    fn send_once(
        &self,
        method: HttpMethod,
        url: &str,
        if_none_match: Option<&str>,
        json_body: Option<&str>,
        token: &SecretString,
        abort: &AtomicBool,
    ) -> Result<RawResponse> {
        check_not_aborted(abort)?;
        let auth_header = format!("Bearer {}", token.expose());
        let response = match method {
            HttpMethod::Get => {
                let mut req = self
                    .agent
                    .get(url)
                    .header("Accept", "application/vnd.github+json")
                    .header("X-GitHub-Api-Version", "2022-11-28")
                    .header("User-Agent", "aegis-github-runner")
                    .header("Authorization", &auth_header);
                if let Some(etag) = if_none_match {
                    req = req.header("If-None-Match", etag);
                }
                req.call()
            }
            HttpMethod::Post => self
                .agent
                .post(url)
                .header("Accept", "application/vnd.github+json")
                .header("X-GitHub-Api-Version", "2022-11-28")
                .header("User-Agent", "aegis-github-runner")
                .header("Content-Type", "application/json")
                .header("Authorization", &auth_header)
                .send(json_body.unwrap_or("")),
            HttpMethod::Delete => self
                .agent
                .delete(url)
                .header("Accept", "application/vnd.github+json")
                .header("X-GitHub-Api-Version", "2022-11-28")
                .header("User-Agent", "aegis-github-runner")
                .header("Authorization", &auth_header)
                .call(),
        }
        .map_err(|err| {
            let clean = redact_secrets(&err.to_string(), &[token.expose()]);
            anyhow::anyhow!("{} {url} failed: {clean}", method.label())
        })?;
        self.decode_response(response, url, token)
    }

    fn decode_response(
        &self,
        mut response: ureq::http::Response<ureq::Body>,
        url: &str,
        token: &SecretString,
    ) -> Result<RawResponse> {
        let status = response.status().as_u16();
        let etag = header_str(&response, "etag");
        let link = header_str(&response, "link");
        let retry_after = extract_retry_after(&response, self.clock.wall_unix_secs());
        let body = if status == 204 || status == 304 {
            String::new()
        } else {
            response.body_mut().read_to_string().map_err(|err| {
                let clean = redact_secrets(&err.to_string(), &[token.expose()]);
                anyhow::anyhow!("failed to read HTTP body from {url}: {clean}")
            })?
        };
        Ok(RawResponse {
            status,
            etag,
            link,
            retry_after,
            body,
        })
    }
}

pub fn check_not_aborted(abort: &AtomicBool) -> Result<()> {
    if abort.load(Ordering::Acquire) {
        return Err(AbortedError.into());
    }
    Ok(())
}

fn header_str(response: &ureq::http::Response<ureq::Body>, name: &str) -> Option<String> {
    response
        .headers()
        .get(name)
        .and_then(|val| val.to_str().ok())
        .map(ToOwned::to_owned)
}

fn extract_retry_after(
    response: &ureq::http::Response<ureq::Body>,
    now_unix_secs: u64,
) -> Option<Duration> {
    if let Some(secs) = header_str(response, "retry-after")
        .as_deref()
        .and_then(parse_retry_after_secs)
    {
        return Some(Duration::from_secs(secs.max(1)));
    }
    if header_str(response, "x-ratelimit-remaining").as_deref() == Some("0")
        && let Some(reset_str) = header_str(response, "x-ratelimit-reset")
        && let Ok(reset_secs) = reset_str.trim().parse::<u64>()
    {
        let wait = reset_secs
            .saturating_sub(now_unix_secs)
            .clamp(1, MAX_RETRY_AFTER_SECS);
        return Some(Duration::from_secs(wait));
    }
    None
}
