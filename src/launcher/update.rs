use crate::github::{self, MergedPullRequest, Repository};
use octocrab::models::repos::Asset;
use ring::digest;
use semver::Version;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

pub const CURRENT_COMMIT: &str = env!("LAUNCHER_COMMIT");
pub const CURRENT_DATE: &str = env!("LAUNCHER_COMMIT_DATE");
pub const CURRENT_VERSION: &str = concat!("v", env!("CARGO_PKG_VERSION"));
pub const REPOSITORY: Repository = Repository {
    owner: "thethunderturner",
    name: "rs-shadlauncher4",
};
const DOWNLOAD_PREFIX: &str = "https://github.com/thethunderturner/rs-shadlauncher4/releases/download/";

pub enum CheckResult {
    UpToDate,
    ReleaseOnly,
    Available(Box<Update>),
}

pub struct Update {
    pub commit: String,
    pub date: String,
    pub release_url: String,
    pub version: String,
    pub pull_requests: Result<Vec<MergedPullRequest>, String>,
    pub install_error: Option<String>,
    asset: Option<Asset>,
}

fn cancelled(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("Cancelled".into())
    } else {
        Ok(())
    }
}

fn agent(timeout: u64) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(timeout)))
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_body(Some(Duration::from_secs(30)))
        .build()
        .new_agent()
}

fn asset_name() -> Result<&'static str, String> {
    match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => Ok("rs-shadLauncher4-linux-x86_64.AppImage"),
        ("windows", "x86_64") => Ok("rs-shadLauncher4-windows-x86_64.exe"),
        ("macos", "aarch64") => Ok("rs-shadLauncher4-macos-arm64"),
        _ => Err("No launcher download is published for this operating system and architecture.".into()),
    }
}

pub fn check(cancel: &AtomicBool) -> Result<CheckResult, String> {
    cancelled(cancel)?;
    github::github_runtime()?.block_on(async {
        let client = github::github_client()?;
        tokio::time::timeout(Duration::from_secs(90), check_release(&client, cancel))
            .await
            .map_err(|_| "Checking for launcher updates timed out. Try again.".to_owned())?
    })
}

async fn check_release(client: &octocrab::Octocrab, cancel: &AtomicBool) -> Result<CheckResult, String> {
    let installed_version = Version::parse(env!("CARGO_PKG_VERSION"))
        .map_err(|error| format!("Invalid launcher version: {error}"))?;
    if CURRENT_COMMIT == "unknown" || !installed_version.pre.is_empty() {
        return Ok(CheckResult::ReleaseOnly);
    }

    let repo = client.repos(REPOSITORY.owner, REPOSITORY.name);
    let releases = repo.releases();
    let installed = match releases.get_by_tag(CURRENT_VERSION).await {
        Ok(release) if !release.draft && !release.prerelease => release,
        Ok(_) => return Ok(CheckResult::ReleaseOnly),
        Err(error) if github::is_not_found(&error) => return Ok(CheckResult::ReleaseOnly),
        Err(error) => {
            return Err(format!(
                "Could not verify the installed launcher release: {}",
                github::error_message(&error)
            ));
        }
    };
    let installed_commit = github::resolve_commit(client, REPOSITORY, &installed.tag_name).await?;
    cancelled(cancel)?;
    if installed_commit != CURRENT_COMMIT {
        return Ok(CheckResult::ReleaseOnly);
    }

    let release = match releases.get_latest().await {
        Ok(release) if !release.draft && !release.prerelease => release,
        Ok(_) => return Ok(CheckResult::UpToDate),
        Err(error) if github::is_not_found(&error) => return Ok(CheckResult::UpToDate),
        Err(error) => {
            return Err(format!(
                "Could not fetch the latest launcher release: {}",
                github::error_message(&error)
            ));
        }
    };
    let version =
        Version::parse(release.tag_name.strip_prefix('v').unwrap_or(&release.tag_name)).map_err(|error| {
            format!("Could not read the latest release version ({}): {error}", release.tag_name)
        })?;
    if !version.pre.is_empty() || !version.cmp_precedence(&installed_version).is_gt() {
        return Ok(CheckResult::UpToDate);
    }

    let commit = github::resolve_commit(client, REPOSITORY, &release.tag_name).await?;
    cancelled(cancel)?;
    let asset = if release.assets.is_empty() {
        Err("This release has no binary downloads attached on GitHub.".into())
    } else {
        asset_name().and_then(|name| {
            release
                .assets
                .into_iter()
                .find(|asset| asset.name.eq_ignore_ascii_case(name))
                .ok_or_else(|| format!("This release has no download for this platform. Expected {name}."))
        })
    };
    let (asset, install_error) = match asset {
        Ok(asset) => (Some(asset), installation_target().err()),
        Err(error) => (None, Some(error)),
    };
    let comparison = github::compare(client, REPOSITORY, &installed_commit, &commit).await;
    cancelled(cancel)?;
    let pull_requests = comparison
        .map_err(|error| format!("Could not compare release commits: {}", github::error_message(&error)))
        .and_then(|comparison| comparison.pull_requests);

    Ok(CheckResult::Available(Box::new(Update {
        commit,
        date: release
            .published_at
            .or(release.created_at)
            .map(|date| date.strftime("%Y-%m-%d").to_string())
            .unwrap_or_default(),
        release_url: release.html_url.to_string(),
        version: format!("v{version}"),
        pull_requests,
        install_error,
        asset,
    })))
}

fn installation_target() -> Result<PathBuf, String> {
    if cfg!(target_os = "linux") {
        let path =
            std::env::var_os("APPIMAGE").ok_or("Automatic updates on Linux require the AppImage build.")?;
        fs::canonicalize(path).map_err(|error| format!("Could not locate the AppImage: {error}"))
    } else {
        std::env::current_exe().map_err(|error| format!("Could not locate the launcher: {error}"))
    }
}

pub struct Download {
    directory: PathBuf,
    target: PathBuf,
    handed_off: bool,
}

impl Drop for Download {
    fn drop(&mut self) {
        if !self.handed_off {
            let _ = fs::remove_dir_all(&self.directory);
        }
    }
}

pub fn download(
    update: &Update,
    cancel: &AtomicBool,
    mut progress: impl FnMut(f32),
) -> Result<Download, String> {
    cancelled(cancel)?;
    let target = installation_target()?;
    let asset = update
        .asset
        .as_ref()
        .ok_or("The latest release has no download for this platform.")?;
    let expected_digest = asset
        .digest
        .as_deref()
        .and_then(|value| value.strip_prefix("sha256:"))
        .filter(|value| value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .ok_or("This release has no SHA-256 checksum. The update cannot be verified.")?;
    let url = asset.browser_download_url.as_str();
    if !url.starts_with(DOWNLOAD_PREFIX) {
        return Err("The download does not belong to the launcher repository.".into());
    }
    let size = u64::try_from(asset.size)
        .ok()
        .filter(|size| *size > 0 && *size <= 512 * 1024 * 1024)
        .ok_or("The release download has an invalid size.")?;
    let parent = target.parent().ok_or("The launcher has no parent directory.")?;
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|error| error.to_string())?
        .as_nanos();
    let directory = parent.join(format!(".launcher-update-{}-{timestamp}", std::process::id()));
    fs::create_dir(&directory).map_err(|error| format!("Cannot write beside the launcher: {error}"))?;
    let download = Download {
        directory,
        target,
        handed_off: false,
    };
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(download.directory.join("launcher.new"))
        .map_err(|error| error.to_string())?;
    let mut response = agent(600)
        .get(url)
        .header("User-Agent", "rs-shadLauncher4")
        .call()
        .map_err(|error| format!("Could not download the update: {error}"))?;
    let mut reader = response.body_mut().as_reader();
    let mut hash = digest::Context::new(&digest::SHA256);
    let mut buffer = [0; 64 * 1024];
    let mut received = 0u64;
    let mut last_progress = Instant::now();
    loop {
        cancelled(cancel)?;
        let count = reader
            .read(&mut buffer)
            .map_err(|error| format!("Download failed: {error}"))?;
        if count == 0 {
            break;
        }
        received += count as u64;
        if received > size {
            return Err("The download exceeds its expected size.".into());
        }
        file.write_all(&buffer[..count])
            .map_err(|error| format!("Could not save the update: {error}"))?;
        hash.update(&buffer[..count]);
        if last_progress.elapsed() >= Duration::from_millis(100) {
            progress(received as f32 / size as f32);
            last_progress = Instant::now();
        }
    }
    cancelled(cancel)?;
    if received != size {
        return Err("The update download is incomplete. Try again.".into());
    }
    let actual: String = hash
        .finish()
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    if !actual.eq_ignore_ascii_case(expected_digest) {
        return Err("The downloaded update failed its checksum check. Try again.".into());
    }
    file.sync_all()
        .map_err(|error| format!("Could not save the update: {error}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(download.directory.join("launcher.new"), fs::Permissions::from_mode(0o755))
            .map_err(|error| error.to_string())?;
    }
    progress(1.0);
    Ok(download)
}

// A separate process waits for this launcher to exit before replacing the file.
// Paths are passed as arguments, never interpolated into shell source.
pub fn install(mut download: Download) -> Result<(), String> {
    let script = download.directory.join(if cfg!(windows) {
        "install.ps1"
    } else {
        "install.sh"
    });
    fs::write(
        &script,
        if cfg!(windows) {
            WINDOWS_INSTALLER
        } else {
            UNIX_INSTALLER
        },
    )
    .map_err(|error| format!("Could not write the installer: {error}"))?;
    let log_path = download.directory.join("install.log");
    let log = File::create(&log_path).map_err(|error| error.to_string())?;
    let mut command;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command = Command::new("powershell.exe");
        command.args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ]);
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    #[cfg(not(windows))]
    {
        command = Command::new("/bin/sh");
    }
    command
        .arg(&script)
        .arg(std::process::id().to_string())
        .arg(&download.target)
        .arg(&download.directory)
        .current_dir(
            download
                .target
                .parent()
                .ok_or("The launcher has no parent directory.")?,
        )
        .stdin(Stdio::null())
        .stdout(log.try_clone().map_err(|error| error.to_string())?)
        .stderr(log);
    // AppImage runtime variables point into the old mounted image.
    for key in [
        "APPIMAGE",
        "APPDIR",
        "ARGV0",
        "OWD",
        "LD_LIBRARY_PATH",
        "LD_PRELOAD",
    ] {
        command.env_remove(key);
    }
    let mut child = command
        .spawn()
        .map_err(|error| format!("Could not start the installer: {error}"))?;
    let start = Instant::now();
    loop {
        if let Some(status) = child.try_wait().map_err(|error| error.to_string())? {
            let details = fs::read_to_string(&log_path).unwrap_or_default();
            return Err(format!("The installer exited ({status}): {details}"));
        }
        if download.directory.join("ready").exists() {
            // Keep the old executable and log here for recovery if installation fails.
            download.handed_off = true;
            return Ok(());
        }
        if start.elapsed() >= Duration::from_secs(10) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("The installer did not start. The launcher has not been changed.".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

const UNIX_INSTALLER: &str = r#"#!/bin/sh
set -eu
parent_pid=$1
target=$2
staging=$3
touch "$staging/ready"
attempt=0
while kill -0 "$parent_pid" 2>/dev/null; do
    attempt=$((attempt + 1))
    if [ "$attempt" -ge 180 ]; then echo 'Launcher did not exit; update cancelled.'; exit 1; fi
    sleep 1
done
mv "$target" "$staging/previous"
if ! mv "$staging/launcher.new" "$target"; then
    mv "$staging/previous" "$target"
    exit 1
fi
"$target" </dev/null >>"$staging/install.log" 2>&1 &
launcher_pid=$!
sleep 2
if ! kill -0 "$launcher_pid" 2>/dev/null; then
    echo 'Updated launcher exited immediately; restoring the previous executable.'
    mv "$target" "$staging/failed"
    mv "$staging/previous" "$target"
    exit 1
fi
# Keep the previous executable and installer log for recovery.
"#;

const WINDOWS_INSTALLER: &str = r#"param([int]$LauncherPid, [string]$Target, [string]$Staging)
$ErrorActionPreference = 'Stop'
try {
    $launcher = Get-Process -Id $LauncherPid -ErrorAction SilentlyContinue
    New-Item -ItemType File -Path (Join-Path $Staging 'ready') | Out-Null
    if ($launcher -and -not $launcher.WaitForExit(180000)) { throw 'Launcher did not exit; update cancelled.' }
    $previous = Join-Path $Staging 'previous.exe'
    Move-Item -LiteralPath $Target -Destination $previous
    try {
        Move-Item -LiteralPath (Join-Path $Staging 'launcher.new') -Destination $Target
        $started = Start-Process -FilePath $Target -WorkingDirectory (Split-Path -LiteralPath $Target) -PassThru
        Start-Sleep -Seconds 2
        if ($started.HasExited) { throw 'Updated launcher exited immediately.' }
    } catch {
        if (Test-Path -LiteralPath $Target) { Move-Item -LiteralPath $Target -Destination (Join-Path $Staging 'failed.exe') }
        Move-Item -LiteralPath $previous -Destination $Target
        throw
    }
} catch {
    Write-Error $_
    exit 1
}
"#;
