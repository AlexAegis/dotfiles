use crate::config::{RepoKey, is_valid_slug};

pub fn parse_repo_selection(input: &str, available: &[RepoKey]) -> Result<Vec<RepoKey>, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("all") {
        if available.is_empty() {
            return Err("no repository to select; enter owner/name".to_owned());
        }
        return Ok(available.to_vec());
    }
    let mut selected: Vec<RepoKey> = Vec::new();
    for part in trimmed.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let repo = if let Ok(index) = part.parse::<usize>() {
            index
                .checked_sub(1)
                .and_then(|i| available.get(i))
                .cloned()
                .ok_or_else(|| format!("no repository with number {part}"))?
        } else {
            parse_repo_slug(part)?
        };
        if !selected.iter().any(|known| same_repo(known, &repo)) {
            selected.push(repo);
        }
    }
    if selected.is_empty() {
        return Err("select at least one repository".to_owned());
    }
    Ok(selected)
}

pub fn parse_repo_slug(input: &str) -> Result<RepoKey, String> {
    let Some((owner, name)) = input.split_once('/') else {
        return Err(format!("'{input}' is not owner/name"));
    };
    if !is_valid_slug(owner) || !is_valid_slug(name) {
        return Err(format!("'{input}' is not a valid owner/name"));
    }
    Ok(RepoKey {
        owner: owner.to_owned(),
        name: name.to_owned(),
    })
}

fn same_repo(left: &RepoKey, right: &RepoKey) -> bool {
    left.owner.eq_ignore_ascii_case(&right.owner) && left.name.eq_ignore_ascii_case(&right.name)
}

#[must_use]
pub fn sanitize_hostname_tag(raw: &str) -> String {
    let short = raw.trim().split('.').next().unwrap_or_default();
    let tag: String = short
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(32)
        .collect();
    if tag.is_empty() {
        "workstation".to_owned()
    } else {
        tag
    }
}
