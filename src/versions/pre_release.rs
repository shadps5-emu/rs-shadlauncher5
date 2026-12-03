use super::{
    InstalledVersion, SHADPS5, VersionType, github_client, github_runtime, published_releases, version_label,
};
use crate::github::{self, MergedPullRequest};
use octocrab::Octocrab;
use octocrab::models::commits::GithubCommitStatus;
use std::time::Duration;

pub struct Comparison {
    pub installed: String,
    pub latest: String,
    pub latest_tag: String,
    pub status: GithubCommitStatus,
    pub pull_requests: Result<Vec<MergedPullRequest>, String>,
}

pub fn check(installed: &InstalledVersion) -> Result<Comparison, String> {
    if installed.version_type == VersionType::Custom.label() {
        return Err("Choose an installed GitHub release or pre-release as the default first.".into());
    }
    github_runtime()?.block_on(async {
        let client = github_client()?;
        tokio::time::timeout(Duration::from_secs(90), compare(&client, &installed.name))
            .await
            .map_err(|_| "Checking for pre-release updates timed out. Try again.".to_owned())?
    })
}

async fn compare(client: &Octocrab, installed_tag: &str) -> Result<Comparison, String> {
    let latest_tag = published_releases(client)
        .await
        .map_err(|error| format!("Could not fetch shadPS5 releases: {error}"))?
        .into_iter()
        .filter(|release| release.prerelease)
        .max_by_key(|release| release.published_at.or(release.created_at))
        .ok_or("GitHub has no published shadPS5 pre-release.")?
        .tag_name;
    let installed = resolve_commit(client, installed_tag).await?;
    let latest = resolve_commit(client, &latest_tag).await?;
    let comparison = github::compare(client, SHADPS5, &installed, &latest)
        .await
        .map_err(|error| {
            format!("Could not compare the GitHub commits: {}", github::error_message(&error))
        })?;
    Ok(Comparison {
        installed,
        latest,
        latest_tag,
        status: comparison.status,
        pull_requests: comparison.pull_requests,
    })
}

async fn resolve_commit(client: &Octocrab, tag: &str) -> Result<String, String> {
    // Installation names come from GitHub release tags and are also used as directory names.
    if tag.is_empty()
        || !tag
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
        || matches!(tag, "." | "..")
    {
        return Err(format!("Invalid shadPS5 release tag: {tag}"));
    }
    // Older pre-releases can be removed from GitHub after the next one is published.
    let revision = if version_label(tag) == VersionType::Prerelease.label() {
        tag.rsplit_once('-')
            .map(|(_, sha)| sha)
            .filter(|sha| (7..=40).contains(&sha.len()) && sha.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .unwrap_or(tag)
    } else {
        tag
    };
    github::resolve_commit(client, SHADPS5, revision).await
}
