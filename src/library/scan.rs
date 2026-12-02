use crate::config::emulator::Config;
use crate::gui::windows::progress;
use crate::gui::windows::progress::Progress;
use crate::library::cache::{Db, LoadedTitles};
use crate::library::param::Param;
use crate::library::title::{Title, find_background, find_icon};
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, BufReader};

#[derive(Default)]
pub struct Scan {
    receiver: Option<std::sync::mpsc::Receiver<ScanEvent>>,
    progress: Option<Progress>,
    error: Option<String>,
}

enum ScanEvent {
    Progress(Progress),
    Finished(Result<LoadedTitles, String>),
}

#[derive(Default)]
struct ScannedTitle {
    title: Title,
    app: Option<Param>,
    patch: Option<Param>,
}

impl ScannedTitle {
    fn into_title(self) -> Title {
        let Self {
            mut title,
            app,
            patch,
        } = self;
        // Prefer patch metadata even if the base game was found later.
        let metadata = || patch.iter().chain(app.iter());
        title.name = metadata()
            .find_map(Param::title_name)
            .map(str::to_owned)
            .unwrap_or_else(|| title.serial.clone());
        title.publisher_id = metadata()
            .find_map(|param| param.content_id.as_deref())
            .unwrap_or_default()
            .to_owned();
        title.version = metadata()
            .find_map(|param| param.content_version.as_deref())
            .unwrap_or_default()
            .to_owned();
        title.fw = metadata().find_map(Param::firmware).unwrap_or_default();
        // Keep the existing cache fields used by the demo and TV filters.
        title.app_type = metadata()
            .find_map(|param| param.application_drm_type.as_deref())
            .filter(|&drm| drm == "demo")
            .map(|_| 3);
        if matches!(metadata().find_map(|param| param.application_category_type), Some(65536 | 65792 | 66048))
        {
            title.category = "media".into();
        }
        if let Some(param) = metadata().find(|param| param.attribute3.is_some()) {
            title.supports_vr = param.supports_vr2();
            title.supports_neo = param.supports_pro();
        }
        title
    }
}

impl Scan {
    pub fn is_running(&self) -> bool {
        self.receiver.is_some()
    }

    pub fn start(&mut self, ctx: &eframe::egui::Context, config: &Config) {
        if self.is_running() {
            return;
        }
        self.error = None;
        self.progress = Some(Progress {
            title: "Scanning titles".into(),
            fraction: None,
            message: "Starting scan".into(),
        });
        let (sender, receiver) = std::sync::mpsc::channel();
        let ctx = ctx.clone();
        let config = config.clone();
        let worker = std::thread::Builder::new()
            .name("title-scan".into())
            .spawn(move || {
                let result = Self::scan(&config, |fraction, message| {
                    let _ = sender.send(ScanEvent::Progress(Progress {
                        title: "Scanning titles".into(),
                        fraction,
                        message,
                    }));
                    ctx.request_repaint();
                })
                .and_then(|_| LoadedTitles::try_load().map_err(|error| error.to_string()));
                let _ = sender.send(ScanEvent::Finished(result));
                ctx.request_repaint();
            });
        match worker {
            Ok(_) => self.receiver = Some(receiver),
            Err(error) => {
                self.progress = None;
                self.error = Some(format!("Could not start scan: {error}"));
            }
        }
    }

    pub fn show(&mut self, ui: &mut eframe::egui::Ui) -> Option<LoadedTitles> {
        let mut completed = None;
        while let Some(receiver) = &self.receiver {
            match receiver.try_recv() {
                Ok(ScanEvent::Progress(progress)) => self.progress = Some(progress),
                Ok(ScanEvent::Finished(result)) => {
                    self.receiver = None;
                    self.progress = None;
                    match result {
                        Ok(titles) => {
                            completed = Some(titles);
                        }
                        Err(error) => self.error = Some(error),
                    }
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.receiver = None;
                    self.progress = None;
                    self.error =
                        Some("The scan worker stopped before completing. Try scanning again.".into());
                    break;
                }
            }
        }

        if let Some(progress) = &self.progress {
            progress::show(ui.ctx(), progress);
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(100));
        }
        if let Some(error) = &self.error {
            let mut open = true;
            eframe::egui::Window::new("Scan failed")
                .id(eframe::egui::Id::unique("scan_error"))
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .show(ui.ctx(), |ui| {
                    ui.label(error);
                });
            if !open {
                self.error = None
            }
        }
        completed
    }

    pub fn scan(
        config: &Config,
        mut progress: impl FnMut(Option<f32>, String),
    ) -> Result<Vec<Title>, String> {
        let mut titles: BTreeMap<String, ScannedTitle> = BTreeMap::new();

        progress(None, "Finding game folders".into());
        let mut folders = Vec::new();
        for directory in &config.general.install_dirs {
            if !directory.enabled {
                continue;
            }

            if directory.path.as_os_str().is_empty() {
                eprintln!("Skipping an enabled game folder with no path.");
                continue;
            }
            let entries = match fs::read_dir(&directory.path) {
                Ok(entries) => entries,
                Err(error) => {
                    eprintln!("Could not read game folder {}: {error}", directory.path.display());
                    continue;
                }
            };

            for entry in entries {
                match entry {
                    Ok(entry) => folders.push((directory.path.clone(), entry.path())),
                    Err(error) => {
                        eprintln!("Could not read an entry in {}: {error}", directory.path.display())
                    }
                }
            }
        }
        let total = folders.len();
        for (index, (parent_dir, title_path)) in folders.into_iter().enumerate() {
            progress(
                Some(index as f32 / total.max(1) as f32),
                format!("Scanning folder {} of {total}", index + 1),
            );
            let param_path = title_path.join("sce_sys").join("param.json");
            let file = match fs::File::open(&param_path) {
                Ok(file) => file,
                Err(error)
                    if matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) =>
                {
                    continue;
                }
                Err(error) => {
                    eprintln!("Skipping {}: {error}", param_path.display());
                    continue;
                }
            };
            let param: Param = match serde_json::from_reader(BufReader::new(file)) {
                Ok(param) => param,
                Err(error) => {
                    eprintln!("Skipping {}: {error}", param_path.display());
                    continue;
                }
            };

            let serial = param.title_id.trim();
            if serial.is_empty() {
                eprintln!("Skipping {}: empty titleId", param_path.display());
                continue;
            }

            let folder_name = title_path
                .file_name()
                .map(|name| name.to_string_lossy().to_ascii_lowercase())
                .unwrap_or_default();
            let is_patch = folder_name.ends_with("-patch") || folder_name.ends_with("-update");
            let entry = titles.entry(serial.to_owned()).or_insert_with(|| ScannedTitle {
                title: Title {
                    parent_dir: parent_dir.clone(),
                    serial: serial.to_owned(),
                    ..Default::default()
                },
                ..Default::default()
            });

            if is_patch {
                entry.title.patch_path = Some(title_path);
                entry.patch = Some(param);
            } else {
                entry.title.app_path = Some(title_path);
                entry.title.parent_dir = parent_dir;
                entry.app = Some(param);
            }
        }

        progress(None, "Finding title artwork".into());
        // Choose artwork after scanning so folder order cannot change the result.
        let mut titles: Vec<Title> = titles.into_values().map(ScannedTitle::into_title).collect();
        for title in &mut titles {
            title.icon_path = title
                .patch_path
                .as_deref()
                .and_then(find_icon)
                .or_else(|| title.app_path.as_deref().and_then(find_icon));
            title.background_path = title
                .patch_path
                .as_deref()
                .and_then(find_background)
                .or_else(|| title.app_path.as_deref().and_then(find_background));
        }
        let mut db = Db::connect().map_err(|error| format!("Failed to open cache: {error}"))?;
        db.create_tables()
            .map_err(|error| format!("Failed to create cache tables: {error}"))?;
        db.save_titles_with_progress(&titles, |done, total| {
            progress(
                Some(done as f32 / total.max(1) as f32),
                format!("Caching titles and artwork: {done} of {total}"),
            );
        })
        .map_err(|error| format!("Failed to save titles: {error}"))?;
        progress(None, "Loading the updated table".into());

        Ok(titles)
    }
}
