use crate::config::storage::user_directory;
use crate::launcher::update::Channel;
use crate::library::folders::Folder;
use crate::versions::{InstalledVersion, Versions};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::{
    fs,
    io::{self, Write},
};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct Launcher {
    pub show_background_image: bool,
    pub background_image_opacity: u32,
    pub play_background_music: bool,
    pub background_music_volume: u32,
    pub show_compatibility: bool,
    pub check_compatibility_at_startup: bool,
    pub check_for_updates: bool,
    pub update_channel: Channel,
    pub show_change_log: bool,
    pub home_tab: String,
    pub version_path: PathBuf,
    pub pkg_install_dir: PathBuf,
    pub localization: u32,
    pub theme: u32,
    pub folders: Vec<Folder>,
    pub versions: Versions,
}

impl Launcher {
    pub fn delete_folder(&mut self, index: usize) -> io::Result<()> {
        if index >= self.folders.len() {
            return Err(io::Error::new(io::ErrorKind::NotFound, "Folder no longer exists"));
        }

        let folder = self.folders.remove(index);
        if let Err(error) = self.save() {
            self.folders.insert(index, folder);
            return Err(error);
        }
        Ok(())
    }

    pub fn add_title_to_folder(&mut self, index: usize, serial: &str) -> io::Result<()> {
        self.edit_folder(index, |folder| folder.add_title(serial))
    }

    pub fn remove_title_from_folder(&mut self, index: usize, serial: &str) -> io::Result<()> {
        self.edit_folder(index, |folder| folder.remove_title(serial))
    }

    fn edit_folder(&mut self, index: usize, edit: impl FnOnce(&mut Folder) -> bool) -> io::Result<()> {
        let folder = self
            .folders
            .get_mut(index)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "Folder no longer exists"))?;
        let original = folder.clone();
        if !edit(folder) {
            return Ok(());
        }
        if let Err(error) = self.save() {
            self.folders[index] = original;
            return Err(error);
        }
        Ok(())
    }

    pub fn save_installed_version(&mut self, version: InstalledVersion) -> io::Result<()> {
        self.save_version_change(|versions| versions.add_installation(version))
    }

    pub fn set_default_version(&mut self, index: usize) -> io::Result<()> {
        if index >= self.versions.installed_version.len() {
            return Err(io::Error::new(io::ErrorKind::NotFound, "Installed version no longer exists"));
        }
        self.save_version_change(|versions| versions.set_default(index))
    }

    fn save_version_change(&mut self, change: impl FnOnce(&mut Versions)) -> io::Result<()> {
        let previous = self.versions.installed_version.clone();
        change(&mut self.versions);
        if let Err(error) = self.save() {
            self.versions.installed_version = previous;
            return Err(error);
        }
        Ok(())
    }

    pub fn save(&self) -> io::Result<()> {
        let directory = user_directory()?;
        fs::create_dir_all(&directory)?;
        let bytes = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        let mut file = tempfile::NamedTempFile::new_in(&directory)?;
        file.write_all(&bytes)?;
        file.persist(directory.join("launcher.json"))?;
        Ok(())
    }

    pub fn load() -> Self {
        let result = (|| -> io::Result<Self> {
            let path = user_directory()?.join("launcher.json");
            serde_json::from_slice(&fs::read(path)?).map_err(io::Error::other)
        })();

        result.unwrap_or_else(|error| {
            eprintln!("Failed to load configuration: {error}");
            Self::default()
        })
    }
}

impl Default for Launcher {
    fn default() -> Self {
        Self {
            show_background_image: false,
            background_image_opacity: 15,
            play_background_music: false,
            background_music_volume: 5,
            show_compatibility: false,
            check_compatibility_at_startup: false,
            check_for_updates: false,
            update_channel: Channel::default(),
            show_change_log: false,
            home_tab: "General".to_owned(),
            version_path: user_directory().unwrap().join("versions"),
            pkg_install_dir: PathBuf::new(),
            localization: 1, // English US
            theme: 1,        // Dark
            folders: Vec::new(),
            versions: Versions::default(),
        }
    }
}
