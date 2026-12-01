use crate::app::State;
use eframe::egui;
use egui_extras::{Column, TableBuilder};
use ring::hmac;
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, TryRecvError},
};
use std::time::Duration;

const MAX_CONCURRENT_CHECKS: usize = 6;

struct ResultRow {
    title_id: String,
    update: Result<TitleUpdate, String>,
    url: String,
}

struct TitleUpdate {
    name: String,
    installed_fw: u32,
    installed_version: String,
    package: UpdatePackage,
}

struct UpdatePackage {
    version: String,
    firmware: u32,
}

struct Scan {
    results: Receiver<Option<ResultRow>>,
    cancelled: Arc<AtomicBool>,
}

impl Drop for Scan {
    fn drop(&mut self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }
}

#[derive(Default)]
pub struct TitleUpdatesWindow {
    open: bool,
    scan: Option<Scan>,
    total: usize,
    checked: usize,
    results: Vec<ResultRow>,
    error: Option<&'static str>,
}

impl TitleUpdatesWindow {
    pub fn open(&mut self, ctx: &egui::Context, state: &State) {
        if self.open {
            return;
        }
        *self = Self {
            open: true,
            ..Self::default()
        };
        let key = match manifest_key(&state.keys.hmac_key) {
            Ok(key) => key,
            Err(error) => {
                self.error = Some(error);
                return;
            }
        };

        let mut titles = BTreeMap::new();
        for loaded in &state.loaded_titles.loaded_titles {
            let title = &loaded.title;
            let serial = title.serial.trim();
            let id = serial.split('_').next().unwrap_or_default().to_ascii_uppercase();
            if id
                .strip_prefix("CUSA")
                .is_some_and(|number| number.len() == 5 && number.bytes().all(|byte| byte.is_ascii_digit()))
            {
                titles
                    .entry(id)
                    .or_insert((title.name.clone(), title.version.clone(), title.fw));
            }
        }
        self.total = titles.len();
        if self.total == 0 {
            self.error = Some("No loaded PS4 titles.");
            return;
        }

        let (sender, receiver) = mpsc::channel();
        let ctx = ctx.clone();
        let cancelled = Arc::new(AtomicBool::new(false));
        let worker_cancelled = Arc::clone(&cancelled);
        let worker = std::thread::Builder::new()
            .name("title-updates".into())
            .spawn(move || {
                let agent = ureq::Agent::config_builder()
                    .timeout_global(Some(Duration::from_secs(10)))
                    .http_status_as_error(false)
                    .max_redirects(0)
                    .build()
                    .new_agent();
                let worker_count = titles.len().min(MAX_CONCURRENT_CHECKS);
                let titles = Mutex::new(titles.into_iter());
                std::thread::scope(|scope| {
                    for _ in 0..worker_count {
                        scope.spawn(|| {
                            while !worker_cancelled.load(Ordering::Relaxed) {
                                let Some((id, (title, version, installed_fw))) =
                                    titles.lock().unwrap().next()
                                else {
                                    break;
                                };
                                let url = manifest_url(&key, &id);
                                let row = match check_manifest(&agent, &url, &id, &version) {
                                    Ok(Some(package)) => Some(Ok(TitleUpdate {
                                        name: title,
                                        installed_fw,
                                        installed_version: version,
                                        package,
                                    })),
                                    Ok(None) => None,
                                    Err(error) => Some(Err(error)),
                                }
                                .map(|update| ResultRow {
                                    title_id: id,
                                    update,
                                    url,
                                });
                                if sender.send(row).is_err() {
                                    break;
                                }
                                ctx.request_repaint();
                            }
                        });
                    }
                });
            });
        if worker.is_ok() {
            self.scan = Some(Scan {
                results: receiver,
                cancelled,
            });
        } else {
            self.error = Some("Could not start the title update check.");
        }
    }

    fn poll(&mut self) {
        while let Some(scan) = &self.scan {
            match scan.results.try_recv() {
                Ok(result) => {
                    self.checked += 1;
                    if let Some(row) = result {
                        let index = self
                            .results
                            .partition_point(|entry| entry.title_id < row.title_id);
                        self.results.insert(index, row);
                    }
                    if self.checked == self.total {
                        self.scan = None;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.scan = None;
                    self.error = Some("The title update check stopped unexpectedly.");
                }
            }
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        if !self.open {
            return;
        }
        self.poll();
        let checking = self.scan.is_some();
        let mut open = self.open;
        egui::Window::new("Title updates")
            .open(&mut open)
            .default_width(660.0)
            .collapsible(false)
            .show(ui.ctx(), |ui| {
                if checking {
                    ui.add(
                        egui::ProgressBar::new(self.checked as f32 / self.total as f32)
                            .text(format!("Checking titles {} / {}", self.checked, self.total)),
                    );
                }
                if let Some(error) = self.error {
                    ui.label(error);
                }
                let finished = !checking && self.error.is_none();
                if finished || !self.results.is_empty() {
                    ui.scope(|ui| {
                        *ui.visuals_mut() = egui::Visuals::dark();
                        egui::Frame::group(ui.style())
                            .fill(ui.visuals().extreme_bg_color)
                            .show(ui, |ui| self.show_results(ui));
                    });
                }
                if finished && self.results.is_empty() {
                    ui.label("No title updates found.");
                }
                ui.separator();
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    if ui.button(if checking { "Cancel" } else { "Close" }).clicked() {
                        ui.close_kind(egui::UiKind::Window);
                    }
                });
            });
        self.open = open && !ui.ctx().input(|input| input.key_pressed(egui::Key::Escape));
        if !self.open {
            self.scan = None;
        }
    }

    fn show_results(&self, ui: &mut egui::Ui) {
        let row_height = ui.spacing().interact_size.y;
        TableBuilder::new(ui)
            .id_salt("title_update_results")
            .striped(true)
            .max_scroll_height(340.0)
            .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
            .column(Column::exact(95.0))
            .column(Column::remainder().clip(true))
            .column(Column::exact(100.0))
            .column(Column::exact(105.0))
            .column(Column::auto())
            .header(row_height, |mut header| {
                for title in ["Title ID", "Name", "Firmware", "Version", "Links"] {
                    header.col(|ui| {
                        ui.strong(title);
                    });
                }
            })
            .body(|body| {
                body.rows(row_height, self.results.len(), |mut row| {
                    let result = &self.results[row.index()];
                    row.col(|ui| {
                        ui.monospace(&result.title_id);
                    });
                    row.col(|ui| {
                        let (label, color) = match &result.update {
                            Ok(update) => (update.name.as_str(), ui.visuals().text_color()),
                            Err(error) => (error.as_str(), ui.visuals().error_fg_color),
                        };
                        ui.add(egui::Label::new(egui::RichText::new(label).color(color)).truncate())
                            .on_hover_text(label);
                    });
                    row.col(|ui| {
                        if let Ok(update) = &result.update {
                            firmware_label(ui, update.installed_fw);
                            ui.label("->");
                            firmware_label(ui, update.package.firmware);
                        } else {
                            ui.label("");
                        }
                    });
                    row.col(|ui| {
                        if let Ok(update) = &result.update {
                            let versions =
                                format!("{} -> {}", update.installed_version.trim(), update.package.version);
                            ui.add(egui::Label::new(&versions).truncate())
                                .on_hover_text(versions);
                        }
                    });
                    row.col(|ui| {
                        ui.hyperlink_to("Orbis", format!("https://orbispatches.com/{}", result.title_id));
                        ui.hyperlink_to("Manifest", &result.url);
                    });
                });
            });
    }
}

fn firmware_label(ui: &mut egui::Ui, firmware: u32) {
    let [major, minor, ..] = firmware.to_be_bytes();
    if firmware >> 16 == 0 {
        ui.label("-");
    } else {
        ui.label(format!("{major:X}.{minor:02X}"))
            .on_hover_text(format!("0x{firmware:08X}"));
    }
}

fn manifest_url(key: &hmac::Key, title_id: &str) -> String {
    let tag = hmac::sign(key, format!("np_{title_id}").as_bytes());
    let mut digest = String::with_capacity(tag.as_ref().len() * 2);
    for byte in tag.as_ref() {
        write!(digest, "{byte:02x}").expect("writing to a String cannot fail");
    }
    // This metadata endpoint serves HTTP and uses a private certificate chain for HTTPS.
    format!("http://gs-sec.ww.np.dl.playstation.net/plo/np/{title_id}/{digest}/{title_id}-ver.xml")
}

fn check_manifest(
    agent: &ureq::Agent,
    url: &str,
    title_id: &str,
    installed_version: &str,
) -> Result<Option<UpdatePackage>, String> {
    let installed_version = package_version(installed_version).ok_or("Installed game version is unknown.")?;
    let mut response = agent
        .get(url)
        .call()
        .map_err(|error| format!("Could not fetch manifest: {error}"))?;
    if response.status().as_u16() == 404 {
        return Ok(None);
    }
    if !response.status().is_success() {
        return Err(format!("Manifest request returned HTTP {}.", response.status().as_u16()));
    }
    let xml = response
        .body_mut()
        .with_config()
        .limit(1024 * 1024)
        .read_to_string()
        .map_err(|error| format!("Could not read manifest: {error}"))?;
    newer_update_package(&xml, title_id, installed_version)
}

fn package_version(version: &str) -> Option<(u32, u32)> {
    let (major, minor) = version.trim().split_once('.')?;
    Some((major.parse().ok()?, minor.parse().ok()?))
}

fn newer_update_package(
    xml: &str,
    title_id: &str,
    installed_version: (u32, u32),
) -> Result<Option<UpdatePackage>, String> {
    let document =
        roxmltree::Document::parse(xml).map_err(|error| format!("Invalid manifest XML: {error}"))?;
    let root = document.root_element();
    if !root.has_tag_name("titlepatch") || root.attribute("titleid") != Some(title_id) {
        return Err("Manifest title ID does not match.".into());
    }

    let package = root
        .children()
        .filter(|node| node.has_tag_name("tag"))
        .flat_map(|tag| tag.children())
        .find(|node| node.has_tag_name("package"))
        .ok_or("Manifest is missing the update package.")?;
    let (version, update_version) = package
        .attribute("version")
        .and_then(|version| package_version(version).map(|parsed| (version.trim(), parsed)))
        .ok_or("Manifest is missing a valid game version.")?;
    if update_version <= installed_version {
        return Ok(None);
    }

    Ok(Some(UpdatePackage {
        version: version.to_owned(),
        firmware: package
            .attribute("system_ver")
            .and_then(|fw| fw.parse::<u32>().ok())
            .unwrap_or_default(),
    }))
}

fn manifest_key(key: &str) -> Result<hmac::Key, &'static str> {
    let key = key.trim();
    if key.is_empty() {
        return Err("Add your HMAC key to keys.json.");
    }
    if !key.len().is_multiple_of(2) || !key.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("The HMAC key in keys.json must be hexadecimal.");
    }

    let bytes: Vec<_> = (0..key.len())
        .step_by(2)
        .map(|index| u8::from_str_radix(&key[index..index + 2], 16).expect("validated hexadecimal pair"))
        .collect();
    Ok(hmac::Key::new(hmac::HMAC_SHA256, &bytes))
}
