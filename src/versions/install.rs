use super::{InstalledVersion, OWNER, REPOSITORY, VersionType, github_client, github_runtime};
use http_body_util::BodyExt;
use octocrab::models::repos::{Asset, Release};
use ring::digest;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::Path;
use std::time::{Duration, Instant};
use tempfile::TempDir;

const MAX_DOWNLOAD_SIZE: u64 = 512 * 1024 * 1024;
const MAX_INSTALL_SIZE: u64 = 2 * 1024 * 1024 * 1024;

pub struct PreparedInstall {
    staging: TempDir,
    record: InstalledVersion,
}

pub enum InstallProgress {
    Downloading { received: u64, total: u64 },
    Extracting,
}

impl PreparedInstall {
    pub fn download(
        tag: String,
        directory: &Path,
        mut progress: impl FnMut(InstallProgress),
    ) -> Result<Self, String> {
        github_runtime()?.block_on(async {
            let client = github_client()?;
            tokio::time::timeout(
                Duration::from_secs(600),
                Self::prepare(&client, tag, directory, &mut progress),
            )
            .await
            .map_err(|_| "The release download timed out. Try again.".to_owned())?
        })
    }

    async fn prepare(
        client: &octocrab::Octocrab,
        tag: String,
        directory: &Path,
        progress: &mut impl FnMut(InstallProgress),
    ) -> Result<Self, String> {
        if tag.is_empty()
            || tag.len() > 180
            || tag.ends_with('.')
            || !tag
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_.".contains(&byte))
        {
            return Err("The release tag cannot be used as an installation directory name.".into());
        }

        fs::create_dir_all(directory)
            .map_err(|error| format!("Could not create the versions directory: {error}"))?;
        let directory = directory
            .canonicalize()
            .map_err(|error| format!("Could not open the versions directory: {error}"))?;
        let path = directory.join(format!("shadps5-{tag}"));
        destination_exists(&path)?;
        let staging = tempfile::Builder::new()
            .prefix(".shadps5-install-")
            .tempdir_in(&directory)
            .map_err(|error| format!("Could not prepare the installation: {error}"))?;
        let mut archive = tempfile::tempfile_in(staging.path())
            .map_err(|error| format!("Could not create the download file: {error}"))?;

        let release = download_release(client, &tag, &mut archive, progress).await?;
        progress(InstallProgress::Extracting);
        extract_build(archive, &staging.path().join("build"))?;
        let codename = release
            .name
            .as_deref()
            .and_then(|name| {
                if release.prerelease {
                    name.rsplit_once('-').map(|(_, revision)| revision)
                } else {
                    name.split_once(" - codename ").map(|(_, codename)| codename)
                }
            })
            .unwrap_or_default()
            .to_owned();
        let date = release
            .published_at
            .or(release.created_at)
            .map(|date| date.strftime("%Y-%m-%d").to_string())
            .unwrap_or_default();
        let version_type = if release.prerelease {
            VersionType::Prerelease
        } else {
            VersionType::Release
        };

        Ok(Self {
            staging,
            record: InstalledVersion {
                default: false,
                codename,
                date,
                name: tag,
                path,
                version_type: version_type.label().into(),
            },
        })
    }

    pub fn finish(self, save: impl FnOnce(InstalledVersion) -> io::Result<()>) -> Result<(), String> {
        let Self { staging, record } = self;
        let path = record.path.clone();
        let staged_build = staging.path().join("build");
        let previous_build = staging.path().join("previous");
        let reinstalling = destination_exists(&path)?;
        if reinstalling {
            fs::rename(&path, &previous_build).map_err(|error| {
                format!("Could not move the previous installation at {}: {error}", path.display())
            })?;
        }

        let failure = match fs::rename(&staged_build, &path) {
            Ok(()) => match save(record) {
                Ok(()) => return Ok(()),
                Err(error) => {
                    if let Err(rollback) = fs::rename(&path, &staged_build) {
                        let mut message = format!(
                            "Could not save the installation: {error}. The new build remains at {}: {rollback}",
                            path.display()
                        );
                        if reinstalling {
                            let _ = staging.keep();
                            message.push_str(&format!(
                                " The previous build is at {}.",
                                previous_build.display()
                            ));
                        }
                        return Err(message);
                    }
                    format!("Could not save the installation: {error}")
                }
            },
            Err(error) => format!("Could not install to {}: {error}", path.display()),
        };

        if reinstalling && let Err(rollback) = fs::rename(&previous_build, &path) {
            let _ = staging.keep();
            return Err(format!(
                "{failure}. Could not restore the previous build from {}: {rollback}",
                previous_build.display()
            ));
        }
        Err(failure)
    }
}

fn destination_exists(path: &Path) -> Result<bool, String> {
    match path.symlink_metadata() {
        Ok(metadata) if metadata.is_dir() => Ok(true),
        Ok(_) => Err(format!("The installation path {} is not a directory.", path.display())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(format!("Could not check {}: {error}", path.display())),
    }
}

async fn download_release(
    client: &octocrab::Octocrab,
    tag: &str,
    file: &mut File,
    progress: &mut impl FnMut(InstallProgress),
) -> Result<Release, String> {
    let repository = client.repos(OWNER, REPOSITORY);
    let release = repository
        .releases()
        .get_by_tag(tag)
        .await
        .map_err(|error| format!("Could not find release {tag} on GitHub: {error}"))?;
    if release.draft || release.tag_name != tag {
        return Err("GitHub did not return the requested published release.".into());
    }
    let asset = platform_asset(&release.assets)?;
    let size = u64::try_from(asset.size)
        .ok()
        .filter(|size| *size > 0 && *size <= MAX_DOWNLOAD_SIZE)
        .ok_or("The release archive has an invalid download size.")?;
    let expected_digest = asset
        .digest
        .as_deref()
        .filter(|digest| !digest.is_empty())
        .map(|digest| {
            digest
                .strip_prefix("sha256:")
                .filter(|hex| hex.len() == 64 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
                .ok_or("GitHub returned an invalid release checksum.")
        })
        .transpose()?;

    let url = &asset.browser_download_url;
    if url.scheme() != "https"
        || url.host_str() != Some("github.com")
        || !url.path().starts_with("/shadps5-emu/shadPS5/releases/download/")
    {
        return Err("The archive URL does not belong to the shadPS5 release repository.".into());
    }
    progress(InstallProgress::Downloading {
        received: 0,
        total: size,
    });
    let mut response = client
        ._get(url.as_str())
        .await
        .map_err(|error| format!("Could not download {}: {error}", asset.name))?;
    if !response.status().is_success() {
        return Err(format!("Could not download {}: GitHub returned {}.", asset.name, response.status()));
    }
    let mut received = 0;
    let mut last_update = Instant::now();
    let mut hash = digest::Context::new(&digest::SHA256);
    while let Some(frame) = response.body_mut().frame().await {
        let frame = frame.map_err(|error| format!("Download interrupted: {error}"))?;
        let Ok(chunk) = frame.into_data() else { continue };
        received += chunk.len() as u64;
        if received > size {
            return Err("The archive exceeds its expected download size.".into());
        }
        hash.update(&chunk);
        file.write_all(&chunk)
            .map_err(|error| format!("Could not write the download: {error}"))?;
        if received == size || last_update.elapsed() >= Duration::from_millis(100) {
            progress(InstallProgress::Downloading {
                received,
                total: size,
            });
            last_update = Instant::now();
        }
    }
    if received != size {
        return Err("The archive download was incomplete. Try again.".into());
    }
    if let Some(expected) = expected_digest {
        let actual: String = hash
            .finish()
            .as_ref()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        if !actual.eq_ignore_ascii_case(expected) {
            return Err("The archive did not match its SHA-256 checksum.".into());
        }
    }
    Ok(release)
}

fn platform_asset(assets: &[Asset]) -> Result<&Asset, String> {
    let prefixes: &[&str] = match (std::env::consts::OS, std::env::consts::ARCH) {
        ("linux", "x86_64") => &["shadps5-linux-sdl-", "shadps5-ubuntu64-", "shadps5-linux-"],
        ("windows", "x86_64") => &["shadps5-win64-sdl-", "shadps5-win64-"],
        ("macos", "aarch64") => &["shadps5-macos-sdl-", "shadps5-macos-"],
        _ => return Err("No shadPS5 build is available for this operating system and architecture.".into()),
    };
    prefixes
        .iter()
        .find_map(|prefix| {
            assets.iter().find(|asset| {
                let name = asset.name.to_ascii_lowercase();
                name.starts_with(prefix) && name.ends_with(".zip")
            })
        })
        .ok_or_else(|| "This release has no shadPS5 archive for this platform.".into())
}

fn extract_build(mut file: File, directory: &Path) -> Result<(), String> {
    use std::io::Seek;
    file.rewind()
        .map_err(|error| format!("Could not read the downloaded archive: {error}"))?;
    let mut archive =
        zip::ZipArchive::new(file).map_err(|error| format!("Could not open the release archive: {error}"))?;
    // Streaming ZIP writers store sizes in data descriptors. The ZIP library
    // declines its aggregate size check for those archives, so verify their entries here.
    let verify_entry_sizes = archive.decompressed_size().is_none();
    let mut total_size = 0u64;
    let mut binary = None;
    for index in 0..archive.len() {
        let entry = archive
            .by_index(index)
            .map_err(|error| format!("Invalid archive entry: {error}"))?;
        let path = entry
            .enclosed_name()
            .ok_or("The release archive has an invalid file path.")?;
        let size = entry.size();
        total_size = total_size.saturating_add(size);
        if total_size > MAX_INSTALL_SIZE {
            return Err("The extracted release exceeds the installation size limit.".into());
        }
        if entry.is_file()
            && path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(is_emulator)
        {
            binary = Some(path.to_path_buf());
        }
        if verify_entry_sizes && !entry.is_dir() {
            let actual = io::copy(&mut entry.take(size + 1), &mut io::sink())
                .map_err(|error| format!("Could not verify the release archive: {error}"))?;
            if actual != size {
                return Err("The release archive contains an incorrect entry size.".into());
            }
        }
    }
    let binary = binary.ok_or("The release archive does not contain a shadPS5 executable.")?;
    archive
        .extract_with_options(
            directory,
            zip::read::ExtractOptions::default().enforce_header_consistency(true),
        )
        .map_err(|error| format!("Could not extract the release archive: {error}"))?;
    let binary_path = directory.join(binary);
    if !binary_path.is_file() {
        return Err("The extracted shadPS5 executable is missing.".into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = binary_path
            .metadata()
            .map_err(|error| error.to_string())?
            .permissions();
        permissions.set_mode(permissions.mode() | 0o111);
        fs::set_permissions(binary_path, permissions)
            .map_err(|error| format!("Could not make the shadPS5 build executable: {error}"))?;
    }
    Ok(())
}

pub fn is_emulator(name: &str) -> bool {
    if cfg!(windows) {
        name.eq_ignore_ascii_case("shadps5.exe")
    } else {
        name.eq_ignore_ascii_case("shadps5")
            || name.eq_ignore_ascii_case("shadps5-sdl.appimage")
            || name.eq_ignore_ascii_case("shadps5-qt.appimage")
    }
}
