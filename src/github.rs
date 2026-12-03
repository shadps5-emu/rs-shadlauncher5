use octocrab::Octocrab;
use octocrab::models::commits::{Commit, GithubCommitStatus};
use octocrab::params::{Direction, State, pulls::Sort};
use serde::Deserialize;
use std::collections::{BTreeMap, HashSet};

#[derive(Clone, Copy)]
pub struct Repository {
    pub owner: &'static str,
    pub name: &'static str,
}

impl Repository {
    pub fn commit_url(self, sha: &str) -> String {
        format!("https://github.com/{}/{}/commit/{sha}", self.owner, self.name)
    }

    pub fn pull_url(self, number: u64) -> String {
        format!("https://github.com/{}/{}/pull/{number}", self.owner, self.name)
    }
}

pub struct Comparison {
    pub status: GithubCommitStatus,
    pub pull_requests: Result<Vec<MergedPullRequest>, String>,
}

pub struct MergedPullRequest {
    pub number: u64,
    pub title: String,
    pub merge_commit: String,
}

pub async fn resolve_commit(
    client: &Octocrab,
    repository: Repository,
    revision: &str,
) -> Result<String, String> {
    #[derive(Deserialize)]
    struct CommitRef {
        sha: String,
    }

    let segment: String = revision
        .bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
                (byte as char).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect();
    let commit: CommitRef = client
        .get(format!("/repos/{}/{}/commits/{segment}", repository.owner, repository.name), None::<&()>)
        .await
        .map_err(|error| format!("Could not resolve the commit for {revision}: {error}"))?;
    if commit.sha.len() != 40 || !commit.sha.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("GitHub returned an invalid commit ID.".into());
    }
    Ok(commit.sha)
}

pub async fn compare(
    client: &Octocrab,
    repository: Repository,
    installed: &str,
    latest: &str,
) -> octocrab::Result<Comparison> {
    if installed == latest {
        return Ok(Comparison {
            status: GithubCommitStatus::Identical,
            pull_requests: Ok(Vec::new()),
        });
    }
    let repo = client.repos(repository.owner, repository.name);
    let comparison = repo
        .compare_commits(installed, latest)
        .per_page(100)
        .page(1u32)
        .send()
        .await?;
    let pull_requests = match comparison.status {
        GithubCommitStatus::Ahead | GithubCommitStatus::Diverged => {
            load_changelog(
                client,
                repository,
                installed,
                latest,
                comparison.commits,
                comparison.total_commits as usize,
            )
            .await
        }
        _ => Ok(Vec::new()),
    };
    Ok(Comparison {
        status: comparison.status,
        pull_requests,
    })
}

pub fn is_not_found(error: &octocrab::Error) -> bool {
    matches!(error, octocrab::Error::GitHub { source, .. } if source.status_code.as_u16() == 404)
}

pub fn error_message(error: &octocrab::Error) -> String {
    match error {
        octocrab::Error::GitHub { source, .. } => format!("{}: {}", source.status_code, source.message),
        _ => error.to_string(),
    }
}

async fn load_changelog(
    client: &Octocrab,
    repository: Repository,
    installed: &str,
    latest: &str,
    mut commits: Vec<Commit>,
    expected: usize,
) -> Result<Vec<MergedPullRequest>, String> {
    let repo = client.repos(repository.owner, repository.name);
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
    merged_pull_requests(client, repository, &commits).await
}

async fn merged_pull_requests(
    client: &Octocrab,
    repository: Repository,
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
        .pulls(repository.owner, repository.name)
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
                .is_some_and(|updated| updated.strftime("%Y-%m-%d").to_string().as_str() < day)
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

pub fn github_runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("Could not start the GitHub request: {error}"))
}

pub fn github_client() -> Result<Octocrab, String> {
    Octocrab::builder()
        .build()
        .map_err(|error| format!("Could not initialize the GitHub client: {error}"))
}
