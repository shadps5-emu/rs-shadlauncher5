use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Default)]
pub struct Title {
    pub parent_dir: PathBuf,
    pub icon_path: Option<PathBuf>,
    pub background_path: Option<PathBuf>,
    pub title_name: String,
    pub title_id: String,
    pub content_id: String,
    pub content_version: String,
    pub required_fw_version: u32,
    pub application_category_type: Option<u32>,
    pub application_drm_type: Option<String>,
    pub app_path: Option<PathBuf>,
    pub patch_path: Option<PathBuf>,
    pub supports_vr2: bool,
    pub supports_pro: bool,
}

pub fn existing_file(path: PathBuf) -> Option<PathBuf> {
    path.is_file().then_some(path)
}

pub fn find_icon(game_dir: &Path) -> Option<PathBuf> {
    ["icon0.png", "icon1.png"]
        .into_iter()
        .find_map(|name| existing_file(game_dir.join("sce_sys").join(name)))
}

pub fn find_background(game_dir: &Path) -> Option<PathBuf> {
    ["pic0.png", "pic1.png"]
        .into_iter()
        .find_map(|name| existing_file(game_dir.join("sce_sys").join(name)))
}
