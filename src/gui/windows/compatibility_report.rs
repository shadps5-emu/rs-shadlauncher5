use crate::config::storage::user_directory;
use crate::library::title::Title;
use eframe::egui;
use form_urlencoded::Serializer;
use std::fs::File;
use std::io::{BufRead, BufReader};
use std::sync::mpsc::{self, Receiver, TryRecvError};

pub const ISSUES_URL: &str = "https://github.com/shadps4-compatibility/shadps4-game-compatibility/issues";

#[derive(Default)]
pub struct CompatibilityReport {
    pending: Option<Receiver<Submission>>,
    message: Option<&'static str>,
}

enum Submission {
    Open(String),
    Wip,
}

#[derive(Default)]
struct RunDetails {
    version: String,
    wip: bool,
    processor: String,
    graphics_card: String,
}

impl CompatibilityReport {
    pub fn start(&mut self, ctx: &egui::Context, title: &Title) {
        if self.pending.is_some() {
            return;
        }

        let name = title.title_name.clone();
        let serial = title.title_id.clone();
        let version = title.content_version.clone();
        let ctx = ctx.clone();
        let (sender, receiver) = mpsc::channel();
        let worker = std::thread::Builder::new()
            .name("compatibility-report".into())
            .spawn(move || {
                let details = read_latest_run(&serial).unwrap_or_default();
                let result = prepare_submission(&serial, &name, &version, &details);
                let _ = sender.send(result);
                ctx.request_repaint();
            });
        if worker.is_ok() {
            self.pending = Some(receiver);
        } else {
            self.message = Some("Could not prepare the compatibility report.");
        }
    }

    pub fn show(&mut self, ctx: &egui::Context) {
        if let Some(receiver) = &self.pending {
            match receiver.try_recv() {
                Ok(Submission::Open(url)) => {
                    self.pending = None;
                    ctx.open_url(egui::OpenUrl::new_tab(url));
                }
                Ok(Submission::Wip) => {
                    self.pending = None;
                    self.message =
                        Some("Run this game using a release version of shadPS4 before submitting a report.");
                }
                Err(TryRecvError::Disconnected) => {
                    self.pending = None;
                    self.message = Some("Could not prepare the compatibility report.");
                }
                Err(TryRecvError::Empty) => {}
            }
        }

        if let Some(message) = self.message {
            let dialog = egui::Modal::new(egui::Id::unique("compatibility_report_warning")).show(ctx, |ui| {
                ui.set_width(320.0);
                ui.heading("Compatibility report");
                ui.colored_label(ui.visuals().error_fg_color, message);
                ui.button("Close").clicked()
            });
            if dialog.inner || dialog.should_close() {
                self.message = None;
            }
        }
    }
}

fn prepare_submission(serial: &str, name: &str, version: &str, details: &RunDetails) -> Submission {
    if details.wip {
        return Submission::Wip;
    }

    let mut query = Serializer::new(String::new());
    query.append_pair("template", "game_compatibility.yml");
    query.append_pair("title", &format!("{serial} - {name}"));
    for (key, value) in [
        ("game-name", name),
        ("game-serial", serial),
        ("game-version", version),
        ("emulator-version", details.version.as_str()),
        ("processor", details.processor.as_str()),
        ("graphics-card", details.graphics_card.as_str()),
    ] {
        if !value.trim().is_empty() {
            query.append_pair(key, value.trim());
        }
    }
    Submission::Open(format!("{ISSUES_URL}/new?{}", query.finish()))
}

fn read_latest_run(serial: &str) -> Option<RunDetails> {
    if serial.is_empty()
        || !serial
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return None;
    }
    let dir = user_directory().ok()?.join("log");
    let title_log = format!("{serial}.log");
    [(&title_log[..], true), ("shadps4.log", false)]
        .into_iter()
        .filter_map(|(filename, per_title)| {
            let file = File::open(dir.join(filename)).ok()?;
            let modified = file.metadata().and_then(|metadata| metadata.modified()).ok();
            let details = parse_run(BufReader::new(file), serial, per_title)?;
            Some((modified, details))
        })
        .max_by_key(|(modified, _)| *modified)
        .map(|(_, details)| details)
}

fn parse_run(mut log: impl BufRead, serial: &str, per_title: bool) -> Option<RunDetails> {
    let mut current = None;
    let mut latest = None;
    let mut belongs_to_title = false;
    let mut buffer = Vec::new();

    while let Ok(1..) = log.read_until(b'\n', &mut buffer) {
        let line = String::from_utf8_lossy(&buffer);
        if let Some((_, build)) = line.split_once("Run: Starting shadps4 emulator ") {
            if belongs_to_title {
                latest = current.take();
            }
            let mut fields = build.split_whitespace();
            current = fields.next().map(|version| RunDetails {
                version: version.to_owned(),
                wip: fields.any(|field| field.eq_ignore_ascii_case("WIP")),
                ..RunDetails::default()
            });
            belongs_to_title = per_title;
        } else if let Some(details) = &mut current {
            if let Some((_, value)) = line.split_once("Run: Game id: ") {
                belongs_to_title = value.split_whitespace().next() == Some(serial);
            } else if let Some((_, value)) = line.split_once("Run: CPU Model: ") {
                details.processor = value.trim().to_owned();
            } else if let Some((_, value)) = line.split_once("GPU_Model: ") {
                details.graphics_card = value.trim().to_owned();
            }
        }
        buffer.clear();
    }

    if belongs_to_title {
        current.or(latest)
    } else {
        latest
    }
}
