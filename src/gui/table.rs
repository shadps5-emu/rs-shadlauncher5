use crate::app::State;
use crate::emulation::process::LaunchConfig;
use crate::gui::game_log::GameLog;
use crate::gui::widgets::RowWidget;
use crate::gui::windows::compatibility_report::CompatibilityReport;
use crate::gui::windows::settings::SettingsWindow;
use crate::launcher::themes::table_visuals;
use crate::library::attrac9::Player;
use crate::library::cache::Db;
use crate::library::sorting::Sorting;
use crate::library::title::Title;
use eframe::egui;
use eframe::egui::Ui;
use egui_extras::{Column, TableBuilder};

#[derive(Default)]
pub struct Table {
    selected: Option<String>,
    background: Option<egui::TextureHandle>,
    sorting: Sorting,
    sound: Player,
    custom_settings_window: SettingsWindow, // for the custom settings
    compatibility_report: CompatibilityReport,
}

impl Table {
    pub fn selected_title<'a>(&self, state: &'a State) -> Option<&'a Title> {
        let serial = self.selected.as_deref()?;
        state
            .visible_indices
            .iter()
            .map(|&index| &state.loaded_titles.loaded_titles[index].title)
            .find(|title| title.title_id == serial)
    }

    pub fn stop_background_music(&mut self) {
        self.sound.stop();
    }

    pub fn show(&mut self, ui: &mut Ui, state: &mut State, game_log: &mut GameLog) -> bool {
        let mut folders_changed = false;
        if !state.launcher.play_background_music {
            self.sound.stop();
        }
        egui::CentralPanel::default().show(ui, |ui| {
            if state.loaded_titles.loaded_titles.is_empty() {
                if !state
                    .config
                    .general
                    .install_dirs
                    .iter()
                    .any(|directory| directory.enabled)
                {
                    ui.label("Add or enable a game folder in Settings -> Paths.");
                    return;
                } else {
                    ui.label("Please refresh the cache by refreshing titles.");
                    return;
                }
            } else if state.visible_indices.is_empty() {
                ui.label("No titles match your search or filter. Clear the search or select All.");
                return;
            }
            self.show_background(ui, state);
            table_visuals(ui);
            let ctx = ui.ctx().clone();
            let mut table = TableBuilder::new(ui)
                .resizable(true)
                .sense(egui::Sense::click())
                .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                .column(Column::exact(60.0)) // icon
                .column(Column::initial(210.0).at_least(120.0).at_most(300.0)); // name
            if state.launcher.show_compatibility {
                table = table
                    .column(Column::exact(100.0)) // compatibility status
                    .column(Column::exact(100.0)); // milestone
            }
            table
                .column(Column::exact(90.0)) // serial
                .column(Column::exact(75.0)) // region
                .column(Column::exact(75.0)) // fw
                .column(Column::exact(75.0)) // version
                .column(Column::exact(75.0)) // features (eg VR, Neo)
                .column(Column::remainder().at_least(320.0)) // path
                .header(28.0, |mut header| {
                    for (column, label, sortable) in [
                        ("icon", "Icon", false),
                        ("name", "Name", true),
                        ("status", "Status", true),
                        ("milestone", "Milestone", true),
                        ("serial", "Serial", true),
                        ("region", "Region", true),
                        ("firmware", "Firmware", true),
                        ("version", "Version", true),
                        ("features", "Features", false),
                        ("path", "Path", true),
                    ] {
                        if !state.launcher.show_compatibility && matches!(column, "status" | "milestone") {
                            continue;
                        }
                        header.col(|ui| {
                            ui.add_space(8.0);
                            if sortable {
                                if ui.add(self.sorting.header(column, label)).clicked() {
                                    self.sorting.select_column(column);
                                    self.sort_titles(state);
                                }
                            } else {
                                ui.add(egui::Label::new(label).truncate().selectable(false));
                            }
                        });
                    }
                })
                .body(|body| {
                    body.rows(60.0, state.visible_indices.len(), |mut row| {
                        let index = state.visible_indices[row.index()];
                        let loaded = &mut state.loaded_titles.loaded_titles[index];
                        let title = &loaded.title;

                        row.set_selected(self.selected.as_deref() == Some(&title.title_id));

                        row.col(|ui| {
                            RowWidget::icon(ui, loaded);
                        });
                        row.col(|ui| {
                            RowWidget::label(ui, &title.title_name, loaded.has_custom_config);
                        });
                        if state.launcher.show_compatibility {
                            row.col(|ui| {
                                RowWidget::compatibility(ui, &loaded.compatibility);
                            });
                            row.col(|ui| {
                                RowWidget::label(
                                    ui,
                                    loaded.compatibility.milestone().unwrap_or("Unknown"),
                                    false,
                                );
                            });
                        }
                        row.col(|ui| {
                            RowWidget::label(ui, &title.title_id, false);
                        });
                        row.col(|ui| {
                            RowWidget::region(ui, &title);
                        });
                        row.col(|ui| {
                            let text = format!(
                                "{:02X}.{:02X}",
                                (title.required_fw_version >> 24) & 0xff,
                                (title.required_fw_version >> 16) & 0xff
                            );
                            RowWidget::label(ui, &text, false);
                        });
                        row.col(|ui| {
                            RowWidget::label(ui, &title.content_version, false);
                        });
                        row.col(|ui| {
                            RowWidget::features(ui, &title);
                        });
                        row.col(|ui| {
                            if let Some(path) = title.app_path.as_ref().or(title.patch_path.as_ref()) {
                                RowWidget::label(ui, &path.to_string_lossy(), false);
                            }
                        });

                        let response = row.response();
                        let mut launch = response.double_clicked().then_some(LaunchConfig::PerGame);
                        if response.clicked() || response.secondary_clicked() || launch.is_some() {
                            let title = &loaded.title;
                            let selection_changed = self.selected.as_deref() != Some(&title.title_id);
                            if selection_changed {
                                self.selected = Some(title.title_id.clone());
                                self.background =
                                    load_background(&ctx, &title.title_id).unwrap_or_else(|error| {
                                        eprintln!(
                                            "Failed to load background for {}: {error}",
                                            title.title_id
                                        );
                                        None
                                    });
                            }
                            ctx.request_repaint();
                            if launch.is_none()
                                && state.launcher.play_background_music
                                && !game_log.is_running()
                                && (selection_changed || !self.sound.active)
                            {
                                self.sound.play(title, state.launcher.background_music_volume);
                            }
                        }
                        response.context_menu(|ui| {
                            let (changed, config) = RowWidget::dialog(
                                ui,
                                &state.config,
                                &mut state.launcher,
                                loaded,
                                &mut self.custom_settings_window,
                                !game_log.is_running(),
                                &mut self.compatibility_report,
                            );
                            folders_changed |= changed;
                            launch = config.or(launch);
                        });
                        if let Some(config) = launch {
                            self.sound.stop();
                            game_log.launch(&loaded.title, &state.launcher.versions, config);
                            ctx.request_repaint();
                        }
                    });
                });
        });
        self.custom_settings_window.show(ui, state, true);
        self.compatibility_report.show(ui.ctx());
        folders_changed
    }

    fn show_background(&self, ui: &mut Ui, state: &State) {
        if state.launcher.show_background_image {
            if let Some(background) = &self.background {
                let rect = ui.max_rect();
                let size = background.resolution_vec2();
                let scale = (rect.width() / size.x).max(rect.height() / size.y);
                let uv = egui::Rect::from_center_size(egui::pos2(0.5, 0.5), rect.size() / (size * scale));
                let opacity = state.launcher.background_image_opacity.min(100) as f32 / 100.0;
                ui.painter()
                    .image(background.id(), rect, uv, egui::Color32::WHITE.gamma_multiply(opacity));
            }
        }
    }

    pub fn sort_titles(&self, state: &mut State) {
        self.sorting
            .sort(&state.loaded_titles.loaded_titles, &mut state.visible_indices);
    }
}

fn load_background(
    ctx: &egui::Context,
    serial: &str,
) -> Result<Option<egui::TextureHandle>, Box<dyn std::error::Error>> {
    let db = Db::connect()?;
    let Some(bytes) = db.load_background(serial)? else {
        return Ok(None);
    };
    let image = image::load_from_memory(&bytes)?.to_rgba8();
    let image = egui::ColorImage::from_rgba_unmultiplied(
        [image.width() as usize, image.height() as usize],
        image.as_raw(),
    );
    Ok(Some(ctx.load_texture("selected-title-background", image, egui::TextureOptions::LINEAR)))
}
