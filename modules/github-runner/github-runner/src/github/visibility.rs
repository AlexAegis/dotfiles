use std::fmt;

use serde::Deserialize;

use crate::config::RepoKey;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepoVisibility {
    Private,
    Public,
}

#[derive(Deserialize)]
struct RawRepoVisibility {
    private: bool,
}

pub fn parse_repo_visibility(body: &str) -> serde_json::Result<RepoVisibility> {
    let raw: RawRepoVisibility = serde_json::from_str(body)?;
    Ok(if raw.private {
        RepoVisibility::Private
    } else {
        RepoVisibility::Public
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepositoryNotPrivateError {
    pub repo: RepoKey,
}

impl fmt::Display for RepositoryNotPrivateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} is public. aegis-runner serves only private repositories",
            self.repo
        )
    }
}

impl std::error::Error for RepositoryNotPrivateError {}
