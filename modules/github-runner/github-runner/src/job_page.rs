use crate::{config::RepoKey, slot::state::RunningJob};

const DISPLAY_NAME_MAX_CHARS: usize = 80;

#[derive(Clone, Copy, PartialEq, Eq)]
enum NamePiece {
    Graphic(char),
    Space,
    Other,
}

impl NamePiece {
    const fn of(character: char) -> Self {
        if character.is_ascii_graphic() {
            Self::Graphic(character)
        } else if character == ' ' {
            Self::Space
        } else {
            Self::Other
        }
    }
}

/// A job name as plain text for the status file: ASCII graphic characters and
/// single spaces, each run of other characters as one `?`, cut at 80
/// characters, without a space at either end.
#[must_use]
pub fn display_name(raw: &str) -> String {
    let mut cleaned = String::new();
    let mut previous = None;
    for piece in raw.chars().map(NamePiece::of) {
        match piece {
            NamePiece::Graphic(character) => cleaned.push(character),
            NamePiece::Space | NamePiece::Other if previous == Some(piece) => {}
            NamePiece::Space => cleaned.push(' '),
            NamePiece::Other => cleaned.push('?'),
        }
        previous = Some(piece);
    }
    let cut: String = cleaned
        .trim()
        .chars()
        .take(DISPLAY_NAME_MAX_CHARS)
        .collect();
    cut.trim_end().to_owned()
}

/// A page on `https://github.com/`, made only by [`job_url`] and
/// [`actions_url`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GitHubPageUrl(String);

impl GitHubPageUrl {
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// The page of the job, or the Actions page of the repository for a job
/// whose run is unknown.
#[must_use]
pub fn job_url(repo: &RepoKey, job: &RunningJob) -> GitHubPageUrl {
    match job.run_id {
        Some(run_id) => GitHubPageUrl(format!(
            "https://github.com/{}/{}/actions/runs/{run_id}/job/{}",
            repo.owner, repo.name, job.job_id
        )),
        None => actions_url(repo),
    }
}

#[must_use]
pub fn actions_url(repo: &RepoKey) -> GitHubPageUrl {
    GitHubPageUrl(format!(
        "https://github.com/{}/{}/actions",
        repo.owner, repo.name
    ))
}
