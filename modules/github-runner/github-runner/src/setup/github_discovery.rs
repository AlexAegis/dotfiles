use std::{collections::BTreeMap, fmt, num::NonZeroU64, sync::atomic::AtomicBool};

use anyhow::anyhow;
use serde::Deserialize;

use crate::{
    clock::SystemClock,
    config::{AuthConfig, Config, DEFAULT_CREDENTIAL_NAME, RepoKey},
    github::{
        auth::{GitHubAuth, TokenExchangeStatusError},
        http::{GitHubHttp, HttpMethod, RawResponse},
        rest::GitHubRestClient,
        visibility::{RepoVisibility, RepositoryNotPrivateError, parse_repo_visibility},
    },
    reconcile::run_preflight,
};

const MAX_DISCOVERY_PAGES: usize = 20;

#[derive(Debug)]
pub enum DiscoveryError {
    Rejected(String),
    Unavailable(anyhow::Error),
}

impl fmt::Display for DiscoveryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rejected(reason) => write!(f, "GitHub rejected the request: {reason}"),
            Self::Unavailable(err) => write!(f, "GitHub API unavailable: {err:#}"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installation {
    pub id: NonZeroU64,
    pub account: String,
    pub problem: Option<String>,
}

#[derive(Deserialize)]
struct RawAccount {
    login: String,
}

#[derive(Deserialize)]
struct RawInstallation {
    id: u64,
    account: Option<RawAccount>,
    suspended_at: Option<String>,
    #[serde(default)]
    permissions: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct RawRepoPage {
    repositories: Vec<RawRepo>,
}

#[derive(Deserialize)]
struct RawRepo {
    name: String,
    owner: RawAccount,
    private: bool,
}

pub struct GitHubDiscovery {
    api_base: String,
}

impl GitHubDiscovery {
    #[must_use]
    pub fn new(api_base: &str) -> Self {
        Self {
            api_base: api_base.trim_end_matches('/').to_owned(),
        }
    }

    pub fn list_installations(
        &self,
        app_id: NonZeroU64,
        pem: &[u8],
        abort: &AtomicBool,
    ) -> Result<Vec<Installation>, DiscoveryError> {
        let auth = GitHubAuth::from_app_jwt(app_id.get(), pem, &self.api_base)
            .map_err(|err| DiscoveryError::Rejected(format!("{err:#}")))?;
        let clock = SystemClock;
        let mut http = GitHubHttp::new(auth, &clock, &self.api_base);
        let first = format!("{}/app/installations?per_page=100", self.api_base);
        let mut installations = Vec::new();
        for body in get_pages(&mut http, &first, abort)? {
            let page: Vec<RawInstallation> = serde_json::from_str(&body)
                .map_err(|err| DiscoveryError::Unavailable(anyhow!("invalid JSON: {err}")))?;
            installations.extend(page.into_iter().filter_map(to_installation));
        }
        Ok(installations)
    }

    pub fn list_private_repos(
        &self,
        app_id: NonZeroU64,
        installation_id: NonZeroU64,
        pem: &[u8],
        abort: &AtomicBool,
    ) -> Result<Vec<RepoKey>, DiscoveryError> {
        let auth = AuthConfig::GithubApp {
            app_id: app_id.get(),
            installation_id: installation_id.get(),
            credential_name: DEFAULT_CREDENTIAL_NAME.to_owned(),
        };
        let auth = GitHubAuth::from_bytes(&auth, pem, &self.api_base)
            .map_err(|err| DiscoveryError::Rejected(format!("{err:#}")))?;
        let clock = SystemClock;
        let mut http = GitHubHttp::new(auth, &clock, &self.api_base);
        let first = format!("{}/installation/repositories?per_page=100", self.api_base);
        let mut repos = Vec::new();
        for body in get_pages(&mut http, &first, abort)? {
            let page: RawRepoPage = serde_json::from_str(&body)
                .map_err(|err| DiscoveryError::Unavailable(anyhow!("invalid JSON: {err}")))?;
            repos.extend(
                page.repositories
                    .into_iter()
                    .filter(|repo| repo.private)
                    .map(|repo| RepoKey {
                        owner: repo.owner.login,
                        name: repo.name,
                    }),
            );
        }
        Ok(repos)
    }

    pub fn verify_repos_and_preflight(
        &self,
        config: &Config,
        pem: &[u8],
        abort: &AtomicBool,
    ) -> Result<(), DiscoveryError> {
        let clock = SystemClock;
        let auth = GitHubAuth::from_bytes(&config.auth, pem, &self.api_base)
            .map_err(|err| DiscoveryError::Rejected(format!("{err:#}")))?;
        let mut http = GitHubHttp::new(auth, &clock, &self.api_base);
        for repo in &config.repos {
            let url = format!("{}/repos/{repo}", self.api_base);
            let res = http
                .request(HttpMethod::Get, &url, None, None, abort)
                .map_err(classify_error)?;
            check_status(&res, &format!("GET /repos/{repo}"))?;
            let visibility = parse_repo_visibility(&res.body)
                .map_err(|err| DiscoveryError::Unavailable(anyhow!("invalid JSON: {err}")))?;
            if visibility == RepoVisibility::Public {
                return Err(DiscoveryError::Rejected(
                    RepositoryNotPrivateError { repo: repo.clone() }.to_string(),
                ));
            }
        }
        let auth = GitHubAuth::from_bytes(&config.auth, pem, &self.api_base)
            .map_err(|err| DiscoveryError::Rejected(format!("{err:#}")))?;
        let mut api = GitHubRestClient::new(auth, &clock, &self.api_base);
        run_preflight(config, &mut api, abort)
            .map(drop)
            .map_err(classify_error)
    }
}

fn to_installation(raw: RawInstallation) -> Option<Installation> {
    let id = NonZeroU64::new(raw.id)?;
    let account = raw.account.map_or_else(|| "?".to_owned(), |a| a.login);
    let administration = raw.permissions.get("administration").map(String::as_str);
    let actions = raw.permissions.get("actions").map(String::as_str);
    let problem = if raw.suspended_at.is_some() {
        Some("suspended".to_owned())
    } else if administration != Some("write") {
        Some("missing Administration: Read and write".to_owned())
    } else if !matches!(actions, Some("read" | "write")) {
        Some("missing Actions: Read-only".to_owned())
    } else {
        None
    };
    Some(Installation {
        id,
        account,
        problem,
    })
}

fn get_pages(
    http: &mut GitHubHttp<'_>,
    first_url: &str,
    abort: &AtomicBool,
) -> Result<Vec<String>, DiscoveryError> {
    let mut bodies = Vec::new();
    let mut next = Some(first_url.to_owned());
    for _ in 0..MAX_DISCOVERY_PAGES {
        let Some(url) = next.take() else {
            break;
        };
        let res = http
            .request(HttpMethod::Get, &url, None, None, abort)
            .map_err(classify_error)?;
        let path = url.strip_prefix(http.api_base()).unwrap_or(&url).to_owned();
        check_status(&res, &format!("GET {path}"))?;
        next = http
            .verified_next_link(res.link.as_deref())
            .map_err(DiscoveryError::Unavailable)?;
        bodies.push(res.body);
    }
    if next.is_some() {
        return Err(DiscoveryError::Unavailable(anyhow!(
            "more than {MAX_DISCOVERY_PAGES} pages; refusing to continue"
        )));
    }
    Ok(bodies)
}

fn check_status(res: &RawResponse, what: &str) -> Result<(), DiscoveryError> {
    if res.is_rate_limited() {
        let secs = res.retry_after.map_or(60, |wait| wait.as_secs());
        return Err(DiscoveryError::Unavailable(anyhow!(
            "{what} rate limited; retry after {secs}s"
        )));
    }
    match res.status {
        200 => Ok(()),
        401 | 403 | 404 => Err(DiscoveryError::Rejected(format!(
            "{what} returned HTTP {}",
            res.status
        ))),
        status => Err(DiscoveryError::Unavailable(anyhow!(
            "{what} returned HTTP {status}"
        ))),
    }
}

fn classify_error(err: anyhow::Error) -> DiscoveryError {
    match err.downcast_ref::<TokenExchangeStatusError>() {
        Some(exchange) if matches!(exchange.status, 401 | 403 | 404) => {
            DiscoveryError::Rejected(exchange.to_string())
        }
        _ => DiscoveryError::Unavailable(err),
    }
}
