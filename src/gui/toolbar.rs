use crate::app::State;
use crate::config::launcher::Launcher;
use crate::emulation::process::LaunchConfig;
use crate::gui::game_log::{GameLog, StopAction};
use crate::gui::menubar::settings::Settings;
use crate::gui::table::Table;
use crate::gui::windows::title_updates::TitleUpdatesWindow;
use crate::gui::windows::version_manager::VersionManager;
use crate::versions::version_label;
use eframe::egui;
use eframe::egui::ImageSource;

#[derive(Default)]
pub struct Toolbar {
    settings: Settings,
    title_updates_window: TitleUpdatesWindow,
    version_manager: VersionManager,
}

impl Toolbar {
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        state: &mut State,
        table: &mut Table,
        game_log: &mut GameLog,
    ) -> bool {
        state.is_busy = state.scan.is_running() || state.compatibility.is_running();
        egui::Panel::top("toolbar").show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.group(|ui| {
                    ui.horizontal(|ui| {
                        let play = !game_log.is_running() && table.selected_title(state).is_some();
                        let resume = game_log.can_resume();
                        if playback_button(
                            ui,
                            play || resume,
                            if resume { "Resume" } else { "Play" },
                            egui::include_image!("../assets/toolbar/play.svg"),
                        ) {
                            if resume {
                                game_log.resume();
                            } else if let Some(title) = table.selected_title(state) {
                                table.stop_background_music();
                                game_log.launch(title, &state.launcher.versions, LaunchConfig::PerGame);
                            }
                        }
                        if playback_button(
                            ui,
                            game_log.can_pause(),
                            "Pause",
                            egui::include_image!("../assets/toolbar/pause.svg"),
                        ) {
                            game_log.pause();
                        }
                        if playback_button(
                            ui,
                            game_log.can_stop(),
                            "Stop",
                            egui::include_image!("../assets/toolbar/stop.svg"),
                        ) {
                            game_log.stop(StopAction::Stop);
                        }
                        if playback_button(
                            ui,
                            game_log.can_stop(),
                            "Restart",
                            egui::include_image!("../assets/toolbar/restart.svg"),
                        ) {
                            game_log.stop(StopAction::Restart);
                        }
                    });
                });
                ui.add(egui::Separator::default().vertical().shrink(8.0));
                ui.group(|ui| {
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled_ui(!state.is_busy, |ui| {
                                button(
                                    ui,
                                    "Refresh Titles",
                                    egui::include_image!("../assets/toolbar/refresh-titles.svg"),
                                )
                            })
                            .inner
                            .clicked()
                        {
                            state.scan.start(ui.ctx(), &state.config);
                            state.is_busy = state.scan.is_running() || state.compatibility.is_running();
                        }
                        if ui
                            .add_enabled_ui(!state.is_busy, |ui| {
                                button(
                                    ui,
                                    "Refresh Compatibility",
                                    egui::include_image!("../assets/toolbar/refresh-compatibility.svg"),
                                )
                            })
                            .inner
                            .clicked()
                        {
                            state.compatibility.start(ui.ctx());
                            state.is_busy = state.scan.is_running() || state.compatibility.is_running();
                        }
                        if ui
                            .add_enabled_ui(!state.is_busy, |ui| {
                                button(
                                    ui,
                                    "Check title updates",
                                    egui::include_image!("../assets/toolbar/check-title-updates.svg"),
                                )
                            })
                            .inner
                            .clicked()
                        {
                            self.title_updates_window.open(ui.ctx(), state);
                        }
                    });
                });
                ui.add(egui::Separator::default().vertical().shrink(8.0));
                ui.group(|ui| {
                    if button(ui, "Settings", egui::include_image!("../assets/settings.svg")).clicked() {
                        if !self.settings.window.open {
                            self.settings.window.begin_edit(state);
                        }
                        self.settings.window.open = true;
                    };
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let label = "Version Manager";
                    let font = egui::TextStyle::Button.resolve(ui.style());
                    let text_width = ui
                        .painter()
                        .layout_no_wrap(label.to_owned(), font, ui.visuals().text_color())
                        .size()
                        .x;

                    let width = text_width + ui.spacing().button_padding.x * 2.0;
                    let control_height = ui.spacing().interact_size.y;
                    let gap = 8.0;

                    ui.allocate_ui_with_layout(
                        egui::vec2(width, control_height * 2.0 + gap),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.spacing_mut().item_spacing.y = gap;

                            version_selector(ui, &mut state.launcher, width);

                            if ui
                                .add_sized([width, control_height], egui::Button::new(label))
                                .clicked()
                            {
                                self.version_manager.open = true;
                            }
                        },
                    );
                });
            });
        });
        self.title_updates_window.show(ui);
        self.version_manager.show(ui, state);
        self.settings.window.show(ui, state, false);
        let scanned_titles = state.scan.show(ui);
        let updated_titles = state.compatibility.show(ui);
        let was_busy = state.is_busy;
        state.is_busy = state.scan.is_running() || state.compatibility.is_running();
        if state.is_busy != was_busy {
            ui.ctx().request_repaint();
        }
        if let Some(titles) = scanned_titles.or(updated_titles) {
            state.visible_indices = (0..titles.loaded_titles.len()).collect();
            state.loaded_titles = titles;
            true
        } else {
            false
        }
    }
}

fn playback_button(ui: &mut egui::Ui, enabled: bool, label: &str, image: ImageSource) -> bool {
    ui.add_enabled_ui(enabled, |ui| button(ui, label, image))
        .inner
        .on_disabled_hover_text(label)
        .clicked()
}

fn version_selector(ui: &mut egui::Ui, launcher: &mut Launcher, width: f32) {
    let versions = &launcher.versions.installed_version;
    let selected = launcher.versions.default_installation();
    let name = selected.map_or("None", |version| version_label(&version.name));
    let mut choice = None;
    let response = ui
        .add_enabled_ui(versions.iter().any(|version| !version.default), |ui| {
            egui::ComboBox::from_id_salt("installed_versions")
                .width(width)
                .truncate()
                .selected_text(name)
                .show_ui(ui, |ui| {
                    for (index, version) in versions
                        .iter()
                        .enumerate()
                        .filter(|(_, version)| !version.default)
                    {
                        if ui.selectable_label(false, version_label(&version.name)).clicked() {
                            choice = Some(index);
                            ui.close();
                        }
                    }
                })
                .response
        })
        .inner;
    if selected.is_some() {
        response.on_hover_text(name).on_disabled_hover_text(name);
    } else if versions.is_empty() {
        response.on_disabled_hover_text("No installed version found");
    }

    if let Some(index) = choice {
        if let Err(error) = launcher.set_default_version(index) {
            eprintln!("Could not save the default version: {error}");
        }
        ui.ctx().request_repaint();
    }
}

fn button(ui: &mut egui::Ui, hover: &str, image: ImageSource) -> egui::response::Response {
    let size = egui::vec2(48.0, 48.0);
    ui.add(
        egui::Button::image(egui::Image::new(image).fit_to_exact_size(size))
            .image_tint_follows_text_color(true),
    )
    .on_hover_text(hover)
}
