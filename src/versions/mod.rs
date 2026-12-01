mod install;
pub mod pre_release;

pub use install::{InstallProgress, PreparedInstall};
use octocrab::models::repos::Release;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, io};

const OWNER: &str = "shadps4-emu";
const REPOSITORY: &str = "shadPS4";

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default)]
pub struct Versions {
    pub cache: Vec<String>,
    pub installed_version: Vec<InstalledVersion>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct InstalledVersion {
    #[serde(default)]
    pub default: bool,
    pub codename: String,
    pub date: String,
    pub name: String,
    pub path: PathBuf,
    pub version_type: String,
}

impl InstalledVersion {
    pub fn executable(&self) -> io::Result<PathBuf> {
        let path = std::path::absolute(&self.path)?;
        if path.is_file() {
            return Ok(path);
        }
        find_executable(&path)?.ok_or_else(|| {
            io::Error::new(io::ErrorKind::NotFound, "No shadPS4 executable in the installation")
        })
    }
}

fn find_executable(directory: &Path) -> io::Result<Option<PathBuf>> {
    let mut directories = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            directories.push(entry.path());
        } else if entry.file_name().to_str().is_some_and(install::is_emulator) && entry.path().is_file() {
            return Ok(Some(entry.path()));
        }
    }
    for directory in directories {
        if let Some(executable) = find_executable(&directory)? {
            return Ok(Some(executable));
        }
    }
    Ok(None)
}

pub enum VersionType {
    Release = 0,
    Prerelease = 1,
    Custom = 2,
}

impl VersionType {
    fn label(self) -> &'static str {
        match self {
            Self::Release => "Release",
            Self::Prerelease => "Pre-release",
            Self::Custom => "Custom",
        }
    }
}

pub fn version_label(tag: &str) -> &str {
    let prefix = "Pre-release-shadPS4-";
    if tag
        .get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
    {
        VersionType::Prerelease.label()
    } else {
        tag
    }
}

impl Versions {
    pub fn default_installation(&self) -> Option<&InstalledVersion> {
        self.installed_version.iter().find(|version| version.default)
    }

    pub(crate) fn set_default(&mut self, index: usize) {
        for (position, version) in self.installed_version.iter_mut().enumerate() {
            version.default = position == index;
        }
    }

    pub(crate) fn add_installation(&mut self, version: InstalledVersion) {
        let installed = &mut self.installed_version;
        let index = installed
            .iter()
            .position(|existing| existing.path == version.path)
            .unwrap_or(installed.len());
        if let Some(existing) = installed.get_mut(index) {
            *existing = version;
        } else {
            installed.push(version);
        }
        self.set_default(index);
    }

    pub fn fetch() -> Result<Vec<String>, String> {
        let runtime = github_runtime()?;
        runtime.block_on(async {
            let client = github_client()?;
            tokio::time::timeout(Duration::from_secs(30), Self::fetch_tags(&client))
                .await
                .map_err(|_| "Fetching shadPS4 releases timed out. Try again.".to_owned())?
                .map_err(|error| format!("Could not fetch shadPS4 releases: {error}"))
        })
    }

    async fn fetch_tags(client: &octocrab::Octocrab) -> octocrab::Result<Vec<String>> {
        Ok(published_releases(client)
            .await?
            .into_iter()
            .map(|release| release.tag_name)
            .collect())
    }
}

async fn published_releases(client: &octocrab::Octocrab) -> octocrab::Result<Vec<Release>> {
    let first_page = client
        .repos(OWNER, REPOSITORY)
        .releases()
        .list()
        .per_page(100)
        .send()
        .await?;
    let mut releases = client.all_pages(first_page).await?;
    releases.retain(|release| !release.draft);
    Ok(releases)
}

fn github_runtime() -> Result<tokio::runtime::Runtime, String> {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("Could not start the GitHub request: {error}"))
}

fn github_client() -> Result<octocrab::Octocrab, String> {
    octocrab::Octocrab::builder()
        .build()
        .map_err(|error| format!("Could not initialize the GitHub client: {error}"))
}
