use crate::app::State;
use crate::config::launcher::Launcher;
use crate::gui::windows::progress::{self, Progress};
use crate::versions::pre_release::{self, Comparison};
use crate::versions::{InstallProgress, InstalledVersion, PreparedInstall, Versions, version_label};
use eframe::egui;
use egui_extras::{Column, Size, StripBuilder, TableBuilder};
use octocrab::models::commits::GithubCommitStatus;
use std::sync::mpsc::{self, Receiver, TryRecvError};

#[derive(Default)]
pub struct VersionManager {
    pub open: bool,
    refresh: Option<Receiver<Result<Vec<String>, String>>>,
    refresh_error: Option<String>,
    selected_download: Option<String>,
    install: Option<InstallJob>,
    install_error: Option<String>,
    default_error: Option<String>,
    pre_release_check: Option<Receiver<Result<Comparison, String>>>,
    pre_release_result: Option<Result<Comparison, String>>,
}

struct InstallJob {
    tag: String,
    receiver: Receiver<InstallEvent>,
    progress: Progress,
}

enum InstallEvent {
    Progress(InstallProgress),
    Finished(Result<PreparedInstall, String>),
}

impl VersionManager {
    pub fn show(&mut self, ui: &mut egui::Ui, state: &mut State) {
        self.finish_refresh(&mut state.launcher);
        self.finish_install(ui.ctx(), &mut state.launcher);
        self.finish_pre_release_check();
        if self.open {
            self.show_manager(ui, state);
        }
        if let Some(job) = &self.install {
            progress::show(ui.ctx(), &job.progress);
        }
        self.show_pre_release_result(ui.ctx(), &state.launcher.version_path);
    }

    fn show_manager(&mut self, ui: &mut egui::Ui, state: &mut State) {
        let mut refresh_clicked = false;
        let refreshing = self.refresh.is_some();
        let mut install_clicked = None;
        let mut default_clicked = None;
        let installing = self.install.is_some();
        let mut check_clicked = false;
        let checking = self.pre_release_check.is_some();
        egui::Window::new("Version Manager")
            .id(egui::Id::unique("version_manager"))
            .open(&mut self.open)
            .default_size(egui::vec2(820.0, 540.0))
            .collapsible(false)
            .show(ui.ctx(), |ui| {
                ui.label(egui::RichText::new("Installed Versions directory").strong());
                ui.group(|ui| {
                    ui.horizontal(|ui| {
                        let mut path = state.launcher.version_path.to_string_lossy().into_owned();
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.add_enabled(!installing, egui::Button::new("Browse")).clicked() {
                                if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                                    path = folder.to_string_lossy().into_owned();
                                    state.launcher.version_path = folder;

                                    if let Err(error) = state.launcher.save() {
                                        eprintln!("Failed to save launcher settings: {error}");
                                    }
                                }
                            }
                            ui.add(
                                egui::TextEdit::singleline(&mut path)
                                    .interactive(false)
                                    .desired_width(f32::INFINITY)
                                    .background_color(ui.visuals().extreme_bg_color),
                            );
                        });
                    });
                });
                ui.add_space(8.0);

                StripBuilder::new(ui)
                    .size(Size::remainder().at_least(150.0))
                    .size(Size::exact(260.0))
                    .clip(true)
                    .horizontal(|mut strip| {
                        strip.cell(|ui| {
                            StripBuilder::new(ui)
                                .size(Size::exact(22.0)) // label
                                .size(Size::remainder()) // list
                                .size(Size::exact(32.0)) // buttons
                                .clip(true)
                                .vertical(|mut strip| {
                                    strip.cell(|ui| {
                                        ui.label(egui::RichText::new("Installed Versions").strong());
                                    });
                                    strip.cell(|ui| {
                                        list_frame(ui, |ui| {
                                            if let Some(error) = &self.default_error {
                                                ui.colored_label(ui.visuals().error_fg_color, error);
                                            }
                                            default_clicked = installed_versions(
                                                ui,
                                                &state.launcher.versions.installed_version,
                                            );
                                        })
                                    });
                                    strip.cell(|ui| {
                                        ui.add_space(6.0);
                                        ui.columns(3, |columns| {
                                            full_width_button(&mut columns[0], "Add Custom");
                                            full_width_button(&mut columns[1], "Delete");
                                            full_width_button(&mut columns[2], "Refresh List");
                                        });
                                    });
                                });
                        });
                        strip.cell(|ui| {
                            StripBuilder::new(ui)
                                .size(Size::exact(22.0)) // label
                                .size(Size::exact(30.0)) // refresh button
                                .size(Size::remainder()) // list
                                .size(Size::exact(56.0)) // checkboxes
                                .size(Size::exact(32.0)) // bottom button
                                .clip(true)
                                .vertical(|mut strip| {
                                    strip.cell(|ui| {
                                        ui.label(egui::RichText::new("Download").strong());
                                    });
                                    strip.cell(|ui| {
                                        refresh_clicked = ui
                                            .add_enabled_ui(!refreshing, |ui| {
                                                full_width_button(
                                                    ui,
                                                    if refreshing { "Refreshing" } else { "Refresh List" },
                                                )
                                            })
                                            .inner
                                            .clicked();
                                    });
                                    strip.cell(|ui| {
                                        list_frame(ui, |ui| {
                                            if let Some(error) = &self.install_error {
                                                ui.colored_label(ui.visuals().error_fg_color, error);
                                            }
                                            if let Some(error) = &self.refresh_error {
                                                ui.colored_label(ui.visuals().error_fg_color, error);
                                            }
                                            install_clicked = download_versions(
                                                ui,
                                                &state.launcher.versions.cache,
                                                &mut self.selected_download,
                                                !installing,
                                            );
                                        });
                                    });
                                    strip.cell(|ui| {
                                        ui.add_space(6.0);
                                        ui.checkbox(
                                            &mut state.launcher.check_for_updates,
                                            "Check for Pre-release updates at startup",
                                        );
                                        ui.checkbox(
                                            &mut state.launcher.show_change_log,
                                            "Always Show Changelog",
                                        );
                                    });
                                    strip.cell(|ui| {
                                        ui.add_space(6.0);
                                        check_clicked = ui
                                            .add_enabled_ui(!checking, |ui| {
                                                full_width_button(
                                                    ui,
                                                    if checking {
                                                        "Checking for Updates…"
                                                    } else {
                                                        "Check for Pre-release Updates"
                                                    },
                                                )
                                            })
                                            .inner
                                            .clicked();
                                    });
                                });
                        });
                    });
            });
        if refresh_clicked {
            self.start_refresh(ui.ctx());
        }
        if let Some(index) = default_clicked {
            self.default_error = state
                .launcher
                .set_default_version(index)
                .err()
                .map(|error| format!("Could not save the default version: {error}"));
            ui.ctx().request_repaint();
        }
        if let Some(tag) = install_clicked {
            self.start_install(ui.ctx(), tag, state.launcher.version_path.clone());
        }
        if check_clicked {
            self.start_pre_release_check(ui.ctx(), state.launcher.versions.default_installation());
        }
    }

    fn start_pre_release_check(&mut self, ctx: &egui::Context, installed: Option<&InstalledVersion>) {
        let Some(installed) = installed.cloned() else {
            self.pre_release_result = Some(Err("Choose a default shadPS4 installation first.".into()));
            return;
        };
        self.pre_release_result = None;
        let (sender, receiver) = mpsc::channel();
        let worker_ctx = ctx.clone();
        match std::thread::Builder::new()
            .name("pre-release-check".into())
            .spawn(move || {
                let _ = sender.send(pre_release::check(&installed));
                worker_ctx.request_repaint();
            }) {
            Ok(_) => self.pre_release_check = Some(receiver),
            Err(error) => {
                self.pre_release_result = Some(Err(format!("Could not start the update check: {error}")));
            }
        }
        ctx.request_repaint();
    }

    fn finish_pre_release_check(&mut self) {
        let Some(receiver) = &self.pre_release_check else {
            return;
        };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => Err("The pre-release check stopped before completing.".into()),
        };
        self.pre_release_check = None;
        self.pre_release_result = Some(result);
    }

    fn show_pre_release_result(&mut self, ctx: &egui::Context, directory: &std::path::Path) {
        let Some(result) = &self.pre_release_result else {
            return;
        };
        let update_tag = result
            .as_ref()
            .ok()
            .filter(|comparison| {
                matches!(comparison.status, GithubCommitStatus::Ahead | GithubCommitStatus::Diverged)
            })
            .map(|comparison| &comparison.latest_tag);
        let mut open = true;
        let mut cancel = false;
        let mut update = false;
        egui::Window::new("Pre-release Updates")
            .open(&mut open)
            .default_pos(ctx.content_rect().center())
            .pivot(egui::Align2::CENTER_CENTER)
            .auto_sized()
            .default_size(egui::vec2(430.0, 0.0))
            .max_width(430.0)
            .collapsible(false)
            .show(ctx, |ui| {
                match result {
                    Ok(comparison) => show_pre_release_comparison(ui, comparison),
                    Err(error) => {
                        ui.colored_label(ui.visuals().error_fg_color, error);
                    }
                }
                ui.add_space(8.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    cancel = ui.button("Cancel").clicked();
                    update = ui
                        .add_enabled(
                            update_tag.is_some() && self.install.is_none(),
                            egui::Button::new("Update"),
                        )
                        .clicked();
                });
            });
        if update && let Some(tag) = update_tag.cloned() {
            self.pre_release_result = None;
            self.open = true;
            self.start_install(ctx, tag, directory.to_owned());
        } else if !open || cancel {
            self.pre_release_result = None;
        }
    }

    fn start_install(&mut self, ctx: &egui::Context, tag: String, directory: std::path::PathBuf) {
        self.install_error = None;
        let (sender, receiver) = mpsc::channel();
        let worker_ctx = ctx.clone();
        let worker_tag = tag.clone();
        match std::thread::Builder::new()
            .name("shadps4-install".into())
            .spawn(move || {
                let result = PreparedInstall::download(worker_tag, &directory, |progress| {
                    let _ = sender.send(InstallEvent::Progress(progress));
                    worker_ctx.request_repaint();
                });
                let _ = sender.send(InstallEvent::Finished(result));
                worker_ctx.request_repaint();
            }) {
            Ok(_) => {
                self.install = Some(InstallJob {
                    progress: Progress {
                        title: "Installing shadPS4".into(),
                        fraction: None,
                        message: format!("Preparing {}…", version_label(&tag)),
                    },
                    tag,
                    receiver,
                });
            }
            Err(error) => self.install_error = Some(format!("Could not start the installation: {error}")),
        }
        ctx.request_repaint();
    }

    fn finish_install(&mut self, ctx: &egui::Context, launcher: &mut Launcher) {
        let Some(job) = &mut self.install else { return };
        let result = loop {
            match job.receiver.try_recv() {
                Ok(InstallEvent::Progress(progress)) => job.update_progress(progress),
                Ok(InstallEvent::Finished(result)) => break result,
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    break Err("The installation stopped before completing. Try again.".into());
                }
            }
        };
        self.install = None;
        self.install_error = result
            .and_then(|install| install.finish(|version| launcher.save_installed_version(version)))
            .err();
        ctx.request_repaint();
    }

    fn start_refresh(&mut self, ctx: &egui::Context) {
        self.refresh_error = None;
        let (sender, receiver) = mpsc::channel();
        let worker_ctx = ctx.clone();
        match std::thread::Builder::new()
            .name("version-list-refresh".into())
            .spawn(move || {
                let _ = sender.send(Versions::fetch());
                worker_ctx.request_repaint();
            }) {
            Ok(_) => self.refresh = Some(receiver),
            Err(error) => self.refresh_error = Some(format!("Could not start the refresh: {error}")),
        }
        ctx.request_repaint();
    }

    fn finish_refresh(&mut self, launcher: &mut Launcher) {
        let Some(receiver) = &self.refresh else { return };
        let result = match receiver.try_recv() {
            Ok(result) => result,
            Err(TryRecvError::Empty) => return,
            Err(TryRecvError::Disconnected) => {
                Err("The refresh stopped before completing. Try again.".into())
            }
        };
        self.refresh = None;
        self.refresh_error = result
            .and_then(|tags| {
                let original = std::mem::replace(&mut launcher.versions.cache, tags);
                if let Err(error) = launcher.save() {
                    launcher.versions.cache = original;
                    return Err(format!("Could not save the release list: {error}"));
                }
                Ok(())
            })
            .err();
    }
}

fn show_pre_release_comparison(ui: &mut egui::Ui, comparison: &Comparison) {
    let message = match comparison.status {
        GithubCommitStatus::Identical => "You’re on the latest pre-release commit.",
        GithubCommitStatus::Ahead => "A newer shadPS4 pre-release is available.",
        GithubCommitStatus::Behind => "Your installed build is ahead of the latest pre-release.",
        GithubCommitStatus::Diverged => "The installed build and pre-release have diverged.",
        _ => "GitHub returned an unknown comparison status.",
    };
    ui.label(message);
    if matches!(comparison.status, GithubCommitStatus::Identical) {
        return;
    }

    egui::Grid::new("pre_release_commits").show(ui, |ui| {
        for (label, sha) in [
            ("Installed build", &comparison.installed),
            ("Latest pre-release", &comparison.latest),
        ] {
            ui.label(label);
            commit_link(ui, sha);
            ui.end_row();
        }
    });
    if !matches!(comparison.status, GithubCommitStatus::Ahead | GithubCommitStatus::Diverged) {
        return;
    }

    ui.separator();
    ui.strong("Merged pull requests");
    match &comparison.pull_requests {
        Ok(pulls) => {
            egui::Frame::new()
                .fill(egui::Color32::from_gray(24))
                .stroke(egui::Stroke::new(1.0, egui::Color32::from_gray(62)))
                .corner_radius(4.0)
                .inner_margin(8.0)
                .show(ui, |ui| {
                    ui.visuals_mut().override_text_color = Some(egui::Color32::from_gray(225));
                    ui.visuals_mut().hyperlink_color = egui::Color32::from_rgb(100, 181, 255);
                    egui::ScrollArea::vertical()
                        .max_height(240.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            if pulls.is_empty() {
                                ui.label("No pull requests were merged between these commits.");
                            }
                            for pull in pulls {
                                ui.horizontal_top(|ui| {
                                    commit_link(ui, &pull.merge_commit);
                                    ui.hyperlink_to(format!("#{}", pull.number), pull.url());
                                    ui.add(egui::Label::new(&pull.title).wrap());
                                });
                            }
                        });
                });
        }
        Err(error) => {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
    }
}

fn commit_link(ui: &mut egui::Ui, sha: &str) {
    ui.hyperlink_to(
        egui::RichText::new(sha.get(..7).unwrap_or(sha))
            .monospace()
            .color(ui.visuals().hyperlink_color),
        pre_release::commit_url(sha),
    );
}

impl InstallJob {
    fn update_progress(&mut self, progress: InstallProgress) {
        let version = version_label(&self.tag);
        match progress {
            InstallProgress::Downloading { received, total } => {
                const MIB: f64 = 1024.0 * 1024.0;
                self.progress.fraction = Some(received as f32 / total as f32);
                self.progress.message = format!(
                    "Downloading {version} · {:.1} / {:.1} MiB",
                    received as f64 / MIB,
                    total as f64 / MIB
                );
            }
            InstallProgress::Extracting => {
                self.progress.fraction = None;
                self.progress.message = format!("Extracting {version}…");
            }
        }
    }
}

fn list_frame(ui: &mut egui::Ui, contents: impl FnOnce(&mut egui::Ui)) {
    let frame = egui::Frame::group(ui.style()).fill(ui.visuals().extreme_bg_color);
    let inner_size = (ui.available_size() - frame.total_margin().sum()).max(egui::Vec2::ZERO);
    frame.show(ui, |ui| {
        ui.set_min_size(inner_size);
        ui.set_max_size(inner_size);
        contents(ui);
    });
}

fn installed_versions(ui: &mut egui::Ui, versions: &[InstalledVersion]) -> Option<usize> {
    let default_width = 48.0;
    let width = (ui.available_width() - default_width).max(0.0);
    let mut choice = None;
    version_table(ui, "installed_versions_list")
        .column(Column::exact(default_width).clip(true))
        .column(Column::exact(width * 0.17).clip(true))
        .column(Column::exact(width * 0.27).clip(true))
        .column(Column::exact(width * 0.17).clip(true))
        .column(Column::exact(width * 0.15).clip(true))
        .column(Column::remainder().clip(true))
        .header(22.0, |mut row| {
            for label in ["Default", "Name", "Codename", "Version Type", "Date", "Path"] {
                row.col(|ui| {
                    ui.add(
                        egui::Label::new(egui::RichText::new(label).strong())
                            .truncate()
                            .selectable(false),
                    );
                });
            }
        })
        .body(|body| {
            body.rows(22.0, versions.len(), |mut row| {
                let index = row.index();
                let version = &versions[index];
                row.col(|ui| {
                    let mut checked = version.default;
                    let response =
                        ui.add_enabled(!version.default, egui::Checkbox::without_text(&mut checked));
                    response.widget_info(|| {
                        egui::WidgetInfo::selected(
                            egui::Role::CheckBox,
                            !version.default,
                            version.default,
                            format!("Set {} as default", version.name),
                        )
                    });
                    if response.changed() {
                        choice = Some(index);
                    }
                });
                row.col(|ui| version_cell(ui, version_label(&version.name), &version.name));
                for value in [&version.codename, &version.version_type, &version.date] {
                    row.col(|ui| version_cell(ui, value, value));
                }
                let path = version.path.to_string_lossy();
                row.col(|ui| version_cell(ui, &path, &path));
            });
        });
    choice
}

fn download_versions(
    ui: &mut egui::Ui,
    tags: &[String],
    selected: &mut Option<String>,
    can_install: bool,
) -> Option<String> {
    let mut install = None;
    version_table(ui, "download_versions_list")
        .sense(egui::Sense::click())
        .column(Column::remainder().clip(true))
        .header(22.0, |mut row| {
            row.col(|ui| {
                ui.strong("Version");
            });
        })
        .body(|body| {
            body.rows(22.0, tags.len(), |mut row| {
                let tag = &tags[row.index()];
                row.set_selected(selected.as_deref() == Some(tag.as_str()));
                row.col(|ui| version_cell(ui, version_label(tag), tag));
                let response = row.response();
                if response.clicked() {
                    selected.replace(tag.clone());
                }
                if can_install && response.double_clicked() {
                    install = Some(tag.clone());
                }
            });
        });
    install
}

fn version_table<'a>(ui: &'a mut egui::Ui, id: &str) -> TableBuilder<'a> {
    TableBuilder::new(ui)
        .id_salt(id)
        .striped(true)
        .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
        .auto_shrink(false)
}

fn version_cell(ui: &mut egui::Ui, label: &str, hover: &str) {
    ui.add(egui::Label::new(label).truncate().selectable(false))
        .on_hover_text(hover);
}

fn full_width_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add_sized([ui.available_width(), 24.0], egui::Button::new(text))
}
