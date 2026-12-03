mod container;
mod encoding;
mod image;
mod kraken;
mod pfs;

use crate::library::param::Param;
use std::{fs, io, path::Path};

pub fn title_id(source: &Path) -> Result<String, String> {
    container::Package::open(source)
        .map(|p| p.title)
        .map_err(|e| e.to_string())
}

fn invalid(message: impl Into<String>) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.into())
}

fn le(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .rev()
        .fold(0, |value, &byte| (value << 8) | u64::from(byte))
}

fn safe_name(name: &str) -> io::Result<()> {
    let stem = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "NUL" | "PRN" | "AUX" | "CONIN$" | "CONOUT$")
        || stem
            .strip_prefix("COM")
            .or_else(|| stem.strip_prefix("LPT"))
            .is_some_and(|s| {
                matches!(s, "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³")
            });
    if reserved
        || name.is_empty()
        || name.ends_with(['.', ' '])
        || name.chars().any(|c| c.is_control() || "/\\:*?\"<>|".contains(c))
    {
        return Err(invalid("Invalid path component in package"));
    }
    Ok(())
}

pub fn install(
    source: &Path,
    root: &Path,
    title: &str,
    mut progress: impl FnMut(u64, u64),
) -> Result<(), String> {
    if title.len() != 9
        || !title
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit())
    {
        return Err("The package title ID is invalid.".into());
    }
    fs::create_dir_all(root).map_err(|error| format!("Could not open {}: {error}", root.display()))?;
    let destination = root.join(title);
    let check_destination = || match destination.symlink_metadata() {
        Ok(_) => Err(format!("{} already exists.", destination.display())),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("Could not check {}: {error}", destination.display())),
    };
    check_destination()?;
    let staging = tempfile::Builder::new()
        .prefix(".pkg-install-")
        .tempdir_in(root)
        .map_err(|error| format!("Could not create an installation staging folder: {error}"))?;
    let staged_game = staging.path().join(title);
    fs::create_dir(&staged_game).map_err(|error| format!("Could not stage game files: {error}"))?;
    let mut package = container::Package::open(source).map_err(|e| e.to_string())?;
    if package.title != title {
        return Err("The package title changed after it was queued.".into());
    }
    package
        .extract(&staged_game, &mut progress)
        .map_err(|e| e.to_string())?;

    let param = fs::File::open(staged_game.join("sce_sys/param.json"))
        .map_err(|error| format!("The extracted game has no readable param.json: {error}"))?;
    let param: Param = serde_json::from_reader(std::io::BufReader::new(param))
        .map_err(|error| format!("Could not read the extracted param.json: {error}"))?;
    if param.title_id != title {
        return Err("The title ID in param.json does not match the package.".into());
    }
    if !staged_game.join("eboot.bin").is_file() {
        return Err("The package did not contain eboot.bin.".into());
    }
    check_destination()?;
    fs::rename(staged_game, &destination)
        .map_err(|error| format!("Could not install to {}: {error}", destination.display()))
}
#[cfg(test)]
#[test]
fn generated_package_round_trip() {
    // Synthetic FIH with a signed outer filesystem, a Kraken RLE executable,
    // a stored inner metadata region, and a CNT param.json.
    let fixture = include_bytes!("pkg/testdata/minimal-game.zip");
    let mut archive = zip::ZipArchive::new(io::Cursor::new(fixture)).unwrap();
    let source_dir = tempfile::tempdir().unwrap();
    let source = source_dir.path();
    let mut bytes = Vec::new();
    io::Read::read_to_end(&mut archive.by_index(0).unwrap(), &mut bytes).unwrap();
    fs::write(source.join("good.pkg"), &bytes).unwrap();
    bytes[4096 + 5 * 65536] ^= 1;
    fs::write(source.join("corrupt.pkg"), bytes).unwrap();
    let root = tempfile::tempdir().unwrap();
    let title = title_id(&source.join("good.pkg")).unwrap();
    let mut last = (0, 0);
    install(&source.join("good.pkg"), root.path(), &title, |n, total| {
        assert!(n >= last.0 && n <= total);
        last = (n, total)
    })
    .unwrap();
    assert_eq!(last, (4119, 4119));
    assert_eq!(fs::read(root.path().join(&title).join("eboot.bin")).unwrap(), vec![b'E'; 4096]);
    assert!(install(&source.join("good.pkg"), root.path(), &title, |_, _| {}).is_err());
    let other = tempfile::tempdir().unwrap();
    assert!(
        install(&source.join("corrupt.pkg"), other.path(), &title, |_, _| {})
            .unwrap_err()
            .contains("verification")
    );
    assert_eq!(fs::read_dir(other.path()).unwrap().count(), 0);
}
