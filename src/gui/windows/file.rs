use crate::config::emulator::Config;
use crate::library::pkg;
use eframe::egui;
use egui_extras::{Column, TableBuilder};
use std::path::PathBuf;
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct FileWindow {
    open: bool,
    destination: String,
    queue: Vec<Package>,
    worker: Option<Receiver<Event>>,
    progress: Option<(usize, u64, u64)>,
    error: Option<String>,
}

struct Package {
    path: PathBuf,
    title_id: Option<String>,
    status: Status,
}

enum Status {
    Reading,
    Waiting,
    InProgress,
    Downloaded,
    Failed(String),
}

impl Status {
    fn label(&self) -> &'static str {
        match self {
            Self::Reading => "Reading…",
            Self::Waiting => "Waiting",
            Self::InProgress => "In-progress",
            Self::Downloaded => "Downloaded",
            Self::Failed(_) => "Failed",
        }
    }
}

enum Event {
    Read(usize, Result<String, String>),
    Progress(usize, u64, u64),
    Installed(usize, Result<(), String>),
}

impl FileWindow {
    pub fn open(&mut self, config: &Config) {
        if self.destination.is_empty()
            && let Some(directory) = config
                .general
                .install_dirs
                .iter()
                .find(|dir| dir.enabled && !dir.path.as_os_str().is_empty())
        {
            self.destination = directory.path.to_string_lossy().into_owned();
        }
        self.open = true;
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        self.poll();
        if !self.open {
            return;
        }

        let mut open = self.open;
        egui::Window::new("Install PKGs")
            .open(&mut open)
            .default_width(620.0)
            .collapsible(false)
            .show(ui.ctx(), |ui| {
                let busy = self.worker.is_some();
                ui.label("Installation directory");
                ui.add_enabled_ui(!busy, |ui| {
                    let browse = "Browse…";
                    let text_width = ui
                        .painter()
                        .layout_no_wrap(
                            browse.into(),
                            egui::TextStyle::Button.resolve(ui.style()),
                            ui.visuals().text_color(),
                        )
                        .size()
                        .x;
                    let browse_width =
                        text_width + 2.0 * ui.spacing().button_padding.x + ui.spacing().item_spacing.x;
                    ui.horizontal(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.destination)
                                .desired_width((ui.available_width() - browse_width).max(0.0)),
                        );
                        if ui.button(browse).clicked() {
                            if let Some(path) = rfd::FileDialog::new()
                                .set_directory(&self.destination)
                                .pick_folder()
                            {
                                self.destination = path.to_string_lossy().into_owned();
                            }
                        }
                    });
                });
                if let Some((index, done, total)) = self.progress {
                    let title = self.queue[index].title_id.as_deref().unwrap_or_default();
                    if total == 0 && matches!(self.queue[index].status, Status::InProgress) {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.label(format!("Preparing {title}"));
                        });
                    } else if total > 0 {
                        ui.add(
                            egui::ProgressBar::new(done as f32 / total as f32)
                                .text(format!("{title} · {:.0}%", 100.0 * done as f64 / total as f64)),
                        );
                    }
                }
                if let Some(error) = &self.error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                self.show_queue(ui);
                ui.horizontal(|ui| {
                    if ui.add_enabled(!busy, egui::Button::new("Add PKG")).clicked()
                        && let Some(paths) = rfd::FileDialog::new()
                            .add_filter("PS5 packages", &["pkg", "PKG"])
                            .pick_files()
                    {
                        self.add_packages(ui.ctx(), paths);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let ready = self.queue.iter().any(|entry| {
                            entry.title_id.is_some()
                                && matches!(entry.status, Status::Waiting | Status::Failed(_))
                        });
                        if ui
                            .add_enabled(
                                !busy && ready && !self.destination.trim().is_empty(),
                                egui::Button::new("Install"),
                            )
                            .clicked()
                        {
                            self.install(ui.ctx());
                        }
                    });
                });
            });
        self.open = open;
    }

    fn show_queue(&self, ui: &mut egui::Ui) {
        let row_height = ui.spacing().interact_size.y;
        egui::Frame::group(ui.style())
            .fill(ui.visuals().extreme_bg_color)
            .show(ui, |ui| {
                TableBuilder::new(ui)
                    .id_salt("pkg_queue")
                    .striped(true)
                    .auto_shrink([false, false])
                    .max_scroll_height(210.0)
                    .min_scrolled_height(140.0)
                    .column(Column::exact(92.0))
                    .column(Column::exact(96.0))
                    .column(Column::remainder().clip(true))
                    .header(row_height, |mut header| {
                        for heading in ["Title ID", "Status", "Path"] {
                            header.col(|ui| {
                                ui.strong(heading);
                            });
                        }
                    })
                    .body(|body| {
                        body.rows(row_height, self.queue.len(), |mut row| {
                            let package = &self.queue[row.index()];
                            row.col(|ui| {
                                ui.label(package.title_id.as_deref().unwrap_or("—"));
                            });
                            row.col(|ui| {
                                if let Status::Failed(error) = &package.status {
                                    ui.colored_label(ui.visuals().error_fg_color, package.status.label())
                                        .on_hover_text(error);
                                } else {
                                    ui.label(package.status.label());
                                }
                            });
                            row.col(|ui| {
                                ui.add(egui::Label::new(package.path.to_string_lossy()).truncate());
                            });
                        });
                    });
            });
    }

    fn add_packages(&mut self, ctx: &egui::Context, paths: Vec<PathBuf>) {
        let mut added = Vec::new();
        for path in paths {
            if self.queue.iter().any(|entry| entry.path == path) {
                continue;
            }
            added.push((self.queue.len(), path.clone()));
            self.queue.push(Package {
                path,
                title_id: None,
                status: Status::Reading,
            });
        }
        if added.is_empty() {
            return;
        }
        if !self.start(ctx, move |emit| {
            for (index, path) in added {
                emit(Event::Read(index, pkg::title_id(&path)));
            }
        }) {
            self.queue
                .retain(|entry| !matches!(entry.status, Status::Reading));
        }
    }

    fn install(&mut self, ctx: &egui::Context) {
        let root = PathBuf::from(&self.destination);
        let pending: Vec<_> = self
            .queue
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| {
                if matches!(entry.status, Status::Waiting | Status::Failed(_)) {
                    entry
                        .title_id
                        .as_ref()
                        .map(|title| (index, entry.path.clone(), title.clone()))
                } else {
                    None
                }
            })
            .collect();

        self.start(ctx, move |emit| {
            for (index, source, title) in pending {
                emit(Event::Progress(index, 0, 0));
                let mut last = Instant::now();
                let result = pkg::install(&source, &root, &title, |done, total| {
                    if done == 0 || done == total || last.elapsed() >= Duration::from_millis(50) {
                        last = Instant::now();
                        emit(Event::Progress(index, done, total));
                    }
                });
                emit(Event::Installed(index, result));
            }
        });
    }

    fn start(&mut self, ctx: &egui::Context, run: impl FnOnce(&dyn Fn(Event)) + Send + 'static) -> bool {
        self.error = None;
        let (sender, receiver) = mpsc::channel();
        let ctx = ctx.clone();
        let worker = std::thread::Builder::new()
            .name("pkg-queue".into())
            .spawn(move || {
                run(&|event| {
                    let _ = sender.send(event);
                    ctx.request_repaint();
                });
                drop(sender);
                ctx.request_repaint();
            });
        match worker {
            Ok(_) => {
                self.worker = Some(receiver);
                true
            }
            Err(error) => {
                self.error = Some(format!("Could not start the PKG worker: {error}"));
                false
            }
        }
    }

    fn poll(&mut self) {
        while let Some(worker) = &self.worker {
            match worker.try_recv() {
                Ok(Event::Read(index, result)) => match result {
                    Ok(title) => {
                        self.queue[index].title_id = Some(title);
                        self.queue[index].status = Status::Waiting;
                    }
                    Err(error) => self.queue[index].status = Status::Failed(error),
                },
                Ok(Event::Progress(index, done, total)) => {
                    self.queue[index].status = Status::InProgress;
                    self.progress = Some((index, done, total));
                }
                Ok(Event::Installed(index, result)) => {
                    self.queue[index].status = match result {
                        Ok(()) => Status::Downloaded,
                        Err(error) => {
                            self.progress = None;
                            Status::Failed(error)
                        }
                    };
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.worker = None;
                    for entry in &mut self.queue {
                        if matches!(entry.status, Status::Reading | Status::InProgress) {
                            entry.status = Status::Failed("The PKG worker stopped unexpectedly.".into());
                        }
                    }
                }
            }
        }
    }
}
