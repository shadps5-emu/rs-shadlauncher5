use super::{
    InstalledVersion, OWNER, REPOSITORY, VersionType, github_client, github_runtime, published_releases,
    version_label,
};
use octocrab::Octocrab;
use octocrab::models::commits::{Commit, GithubCommitStatus};
use octocrab::params::{Direction, State, pulls::Sort};
use serde::Deserialize;
use std::collections::{BTreeMap, HashSet};
use std::time::Duration;

pub struct Comparison {
    pub installed: String,
    pub latest: String,
    pub latest_tag: String,
    pub status: GithubCommitStatus,
    pub pull_requests: Result<Vec<MergedPullRequest>, String>,
}

pub struct MergedPullRequest {
    pub number: u64,
    pub title: String,
    pub merge_commit: String,
}

impl MergedPullRequest {
    pub fn url(&self) -> String {
        format!("https://github.com/{OWNER}/{REPOSITORY}/pull/{}", self.number)
    }
}

pub fn commit_url(sha: &str) -> String {
    format!("https://github.com/{OWNER}/{REPOSITORY}/commit/{sha}")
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
        .map_err(|error| format!("Could not fetch shadPS4 releases: {error}"))?
        .into_iter()
        .filter(|release| release.prerelease)
        .max_by_key(|release| release.published_at.or(release.created_at))
        .ok_or("GitHub has no published shadPS4 pre-release.")?
        .tag_name;
    let installed = resolve_commit(client, installed_tag).await?;
    let latest = resolve_commit(client, &latest_tag).await?;
    let (status, pull_requests) = if installed == latest {
        (GithubCommitStatus::Identical, Ok(Vec::new()))
    } else {
        let repo = client.repos(OWNER, REPOSITORY);
        let mut comparison = repo
            .compare_commits(&installed, &latest)
            .per_page(100)
            .page(1u32)
            .send()
            .await
            .map_err(|error| format!("Could not compare the installed build and pre-release: {error}"))?;

        let pull_requests = match comparison.status {
            GithubCommitStatus::Ahead | GithubCommitStatus::Diverged => {
                let expected = comparison.total_commits as usize;
                let commits = std::mem::take(&mut comparison.commits);
                load_changelog(client, &installed, &latest, commits, expected).await
            }
            _ => Ok(Vec::new()),
        };
        (comparison.status, pull_requests)
    };
    Ok(Comparison {
        installed,
        latest,
        latest_tag,
        status,
        pull_requests,
    })
}

async fn resolve_commit(client: &Octocrab, tag: &str) -> Result<String, String> {
    #[derive(Deserialize)]
    struct CommitRef {
        sha: String,
    }

    // Installation names come from GitHub release tags and are also used as directory names.
    if tag.is_empty()
        || !tag
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
        || matches!(tag, "." | "..")
    {
        return Err(format!("Invalid shadPS4 release tag: {tag}"));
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
    let commit: CommitRef = client
        .get(format!("/repos/{OWNER}/{REPOSITORY}/commits/{revision}"), None::<&()>)
        .await
        .map_err(|error| format!("Could not resolve the commit for {tag}: {error}"))?;
    Ok(commit.sha)
}

async fn load_changelog(
    client: &Octocrab,
    installed: &str,
    latest: &str,
    mut commits: Vec<Commit>,
    expected: usize,
) -> Result<Vec<MergedPullRequest>, String> {
    let repo = client.repos(OWNER, REPOSITORY);
    for page in 2u32.. {
        if commits.len() >= expected {
            break;
        }
        let comparison = repo
            .compare_commits(installed, latest)
            .per_page(100)
            .page(page)
            .send()
            .await
            .map_err(|error| format!("Could not fetch the remaining commits: {error}"))?;
        if comparison.commits.is_empty() {
            return Err("GitHub returned an incomplete commit comparison. Try again.".into());
        }
        commits.extend(comparison.commits);
    }
    merged_pull_requests(client, &commits).await
}

async fn merged_pull_requests(
    client: &Octocrab,
    commits: &[Commit],
) -> Result<Vec<MergedPullRequest>, String> {
    if commits.is_empty() {
        return Ok(Vec::new());
    }
    let shas: HashSet<_> = commits.iter().map(|commit| commit.sha.as_str()).collect();
    let oldest_commit_day = commits
        .iter()
        .map(|commit| commit.commit.committer.as_ref()?.date.as_deref()?.get(..10))
        .collect::<Option<Vec<_>>>()
        .and_then(|dates| dates.into_iter().min());

    // Fetch pull requests in pages and match their merge commits against the comparison.
    // A pull request merged in this range was updated on or after the day of its merge.
    let mut page = client
        .pulls(OWNER, REPOSITORY)
        .list()
        .state(State::Closed)
        .sort(Sort::Updated)
        .direction(Direction::Descending)
        .per_page(100)
        .send()
        .await
        .map_err(|error| format!("Could not fetch merged pull requests: {error}"))?;
    let mut pull_requests = BTreeMap::new();
    loop {
        let reached_older_pulls = oldest_commit_day.is_some_and(|day| {
            page.items
                .last()
                .and_then(|pull| pull.updated_at)
                .is_some_and(|updated| updated.format("%Y-%m-%d").to_string().as_str() < day)
        });
        for pull in page.take_items() {
            if let (Some(merged_at), Some(merge_commit)) = (pull.merged_at, pull.merge_commit_sha)
                && shas.contains(merge_commit.as_str())
            {
                pull_requests.insert(
                    pull.number,
                    (
                        merged_at,
                        MergedPullRequest {
                            number: pull.number,
                            title: pull.title.unwrap_or_default(),
                            merge_commit,
                        },
                    ),
                );
            }
        }
        if reached_older_pulls {
            break;
        }
        let Some(next) = client
            .get_page(&page.next)
            .await
            .map_err(|error| format!("Could not fetch the remaining pull requests: {error}"))?
        else {
            break;
        };
        page = next;
    }
    let mut pull_requests: Vec<_> = pull_requests.into_values().collect();
    pull_requests.sort_by_key(|(merged_at, pull)| std::cmp::Reverse((*merged_at, pull.number)));
    Ok(pull_requests.into_iter().map(|(_, pull)| pull).collect())
}
