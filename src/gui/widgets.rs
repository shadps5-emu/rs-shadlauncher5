use crate::config::emulator::Config;
use crate::config::launcher::Launcher;
use crate::emulation::process::LaunchConfig;
use crate::gui::windows::compatibility_report::{CompatibilityReport, ISSUES_URL};
use crate::gui::windows::settings::SettingsWindow;
use crate::library::cache::LoadedTitle;
use crate::library::compatibility::{Compatibility, Status};
use crate::library::title::Title;
use eframe::egui;
use eframe::egui::{Direction, RichText, Ui};
use std::path::Path;

pub struct RowWidget;
pub struct PanelWidget;

impl RowWidget {
    pub fn icon(ui: &mut Ui, loaded_title: &LoadedTitle) {
        let size = egui::Vec2::splat(55.0);
        let corner_radius = 6;
        ui.with_layout(
            egui::Layout::centered_and_justified(Direction::LeftToRight).with_main_align(egui::Align::Center),
            |ui| {
                if let Some(icon) = &loaded_title.icon {
                    ui.add(
                        egui::Image::from_bytes(
                            format!("bytes://{}/icon.png", loaded_title.title.title_id),
                            icon.clone(),
                        )
                        .fit_to_exact_size(size)
                        .corner_radius(corner_radius),
                    );
                } else {
                    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
                    ui.painter()
                        .rect_filled(rect, corner_radius, ui.visuals().widgets.inactive.bg_fill);
                    egui::Image::new(egui::include_image!("../assets/table/icon/questionmark.svg"))
                        .tint(ui.visuals().text_color())
                        .paint_at(ui, egui::Rect::from_center_size(rect.center(), egui::Vec2::splat(32.0)));
                    response.on_hover_text("Icon unavailable");
                }
            },
        );
    }

    pub fn compatibility(ui: &mut Ui, compatibility: &Compatibility) {
        ui.add_space(8.0);
        let (rect, _) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
        ui.painter()
            .circle_filled(rect.center(), 5.0, compatibility.color());
        ui.add(
            egui::Label::new(compatibility.label())
                .truncate()
                .selectable(false),
        );
    }

    pub fn label(ui: &mut Ui, text: &str, is_custom: bool) {
        ui.add_space(8.0);
        if is_custom {
            ui.add(
                egui::Image::new(egui::include_image!("../assets/settings.svg"))
                    .fit_to_exact_size(egui::vec2(20.0, 20.0))
                    .tint(ui.visuals().text_color())
                    .alt_text("Game-specific settings"),
            )
            .on_hover_text("Game-specific settings");
        }
        let text = if text.is_empty() {
            RichText::new("Unknown").italics()
        } else {
            RichText::new(text)
        };
        ui.add(
            egui::Label::new(text)
                .truncate()
                .halign(egui::Align::LEFT)
                .selectable(false),
        );
    }

    pub fn region(ui: &mut Ui, title: &Title) {
        let (region, flag) = match title.content_id.get(..2) {
            None if title.content_id.is_empty() => {
                ("System App", egui::include_image!("../assets/table/regions/wr.svg"))
            }
            _ if title.title_id.starts_with("NPXS") => {
                ("System App", egui::include_image!("../assets/table/regions/wr.svg"))
            }
            Some("UP" | "UB" | "UT" | "US") => {
                ("USA", egui::include_image!("../assets/table/regions/us.svg"))
            }
            Some("EP" | "EB") => ("Europe", egui::include_image!("../assets/table/regions/eu.svg")),
            Some("JP" | "JB") => ("Japan", egui::include_image!("../assets/table/regions/jp.svg")),
            Some("HP" | "HB") => ("Asia", egui::include_image!("../assets/table/regions/cn.svg")),
            Some("IP") => ("World", egui::include_image!("../assets/table/regions/wr.svg")),
            _ => ("Unknown", egui::include_image!("../assets/table/regions/xx.svg")),
        };

        ui.with_layout(egui::Layout::centered_and_justified(egui::Direction::LeftToRight), |ui| {
            ui.add(
                egui::Image::new(flag)
                    .fit_to_exact_size(egui::vec2(32.0, 32.0))
                    .alt_text(region),
            )
            .on_hover_text(region);
        });
    }

    pub fn features(ui: &mut Ui, title: &Title) {
        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 4.0;

            if title.supports_pro {
                ui.add(
                    egui::Image::new(egui::include_image!("../assets/table/features/pro.svg"))
                        .fit_to_exact_size(egui::vec2(32.0, 32.0))
                        .tint(ui.visuals().text_color()),
                )
                .on_hover_text("PS5 Pro enhancements");
            }

            if title.supports_vr2 {
                ui.add(
                    egui::Image::new(egui::include_image!("../assets/table/features/vr.svg"))
                        .fit_to_exact_size(egui::vec2(32.0, 32.0))
                        .tint(ui.visuals().text_color()),
                )
                .on_hover_text("PS VR2 support");
            }
        });
    }

    pub fn dialog(
        ui: &mut Ui,
        global_config: &Config,
        launcher: &mut Launcher,
        loaded_title: &mut LoadedTitle,
        custom_settings_window: &mut SettingsWindow,
        can_launch: bool,
        compatibility_report: &mut CompatibilityReport,
    ) -> (bool, Option<LaunchConfig>) {
        let launch = ui
            .menu_button("Launch", |ui| {
                for (label, config) in [
                    ("Launch with game specific configs (default)", LaunchConfig::PerGame),
                    ("Launch with global configs only", LaunchConfig::Global),
                    ("Launch with default settings", LaunchConfig::Clean),
                ] {
                    if matches!(config, LaunchConfig::PerGame) && !loaded_title.has_custom_config {
                        continue;
                    }
                    if ui.add_enabled(can_launch, egui::Button::new(label)).clicked() {
                        ui.close();
                        return Some(config);
                    }
                }
                None
            })
            .inner
            .flatten();
        ui.menu_button("Open Folder", |ui| {
            let title = &loaded_title.title;
            open_folder_button(ui, "Game Folder", title.app_path.as_deref());
            if let Some(path) = title.patch_path.as_deref() {
                open_folder_button(ui, "Patch folder", Some(path));
            }
            let _ = ui.button("Log Folder");
            ui.add_enabled(false, egui::Button::new("Save Data folder"))
                .on_disabled_hover_text("Coming soon");
        });
        ui.menu_button("Game Specific Settings", |ui| {
            let serial = &loaded_title.title.title_id;

            if loaded_title.has_custom_config {
                if ui.button("Configure Game-Specific settings").clicked() {
                    match Config::load_custom(serial) {
                        Ok(config) => {
                            custom_settings_window.begin_custom_edit(serial, launcher, config);
                            custom_settings_window.open = true;
                            ui.close();
                        }
                        Err(error) => {
                            eprintln!("Failed to load settings for {serial}: {error}");
                        }
                    }
                }
                if ui.button("Delete Game-Specific settings").clicked() {
                    match Config::delete_custom(&loaded_title.title.title_id) {
                        Ok(()) => {
                            loaded_title.has_custom_config = false;
                        }
                        Err(error) => {
                            eprintln!("Could not delete config: {error}");
                        }
                    }
                }
            } else {
                if ui
                    .button("Create Game-Specific config from Global settings")
                    .clicked()
                {
                    custom_settings_window.begin_custom_edit(serial, launcher, global_config.clone());
                    custom_settings_window.open = true;
                    ui.close();
                }

                if ui
                    .button("Create Game-Specific config from Default settings")
                    .clicked()
                {
                    custom_settings_window.begin_custom_edit(serial, launcher, Config::default());
                    custom_settings_window.open = true;
                    ui.close();
                }
            }
        });
        let serial = &loaded_title.title.title_id;
        let added = ui
            .menu_button("Add to folder", |ui| folder_menu(ui, launcher, serial, false))
            .inner
            .unwrap_or(false);
        let removed = launcher
            .folders
            .iter()
            .any(|folder| folder.contains_title(serial))
            && ui
                .menu_button("Remove from folder", |ui| folder_menu(ui, launcher, serial, true))
                .inner
                .unwrap_or(false);
        ui.add_enabled(false, egui::Button::new("Cheats/Patches"));
        ui.add_enabled(false, egui::Button::new("Trophy Viewer"));
        ui.add_enabled(false, egui::Button::new("SFO Viewer"))
            .on_disabled_hover_text("SFO Viewer is not implemented yet.");
        ui.menu_button("Copy Info", |ui| {
            for (label, value) in [
                ("Name", &loaded_title.title.title_name),
                ("Serial", &loaded_title.title.title_id),
                ("Publisher ID", &loaded_title.title.content_id),
            ] {
                if ui.button(label).clicked() {
                    ui.ctx().copy_text(value.clone());
                    ui.close();
                }
            }
        });
        ui.menu_button("Compatibility", |ui| {
            let compatibility = &loaded_title.compatibility;
            if compatibility.status == Status::Unknown {
                if ui.button("Submit a report").clicked() {
                    compatibility_report.start(ui.ctx(), &loaded_title.title);
                    ui.close();
                }
            } else {
                let issue = compatibility
                    .issue_number
                    .as_deref()
                    .and_then(|number| number.trim().parse::<u64>().ok())
                    .filter(|&number| number != 0);
                if ui
                    .add_enabled(issue.is_some(), egui::Button::new("Update report"))
                    .clicked()
                    && let Some(issue) = issue
                {
                    ui.ctx()
                        .open_url(egui::OpenUrl::new_tab(format!("{ISSUES_URL}/{issue}")));
                    ui.close();
                }
            }
        });
        ui.add_enabled(false, egui::Button::new("ZAR compression"));
        (added || removed, launch)
    }
}

fn open_folder_button(ui: &mut Ui, label: &str, path: Option<&Path>) {
    if ui.add_enabled(path.is_some(), egui::Button::new(label)).clicked()
        && let Some(path) = path
    {
        if !path.is_dir() {
            eprintln!("Folder is unavailable: {}", path.display());
        } else if let Err(error) = open::that_detached(path) {
            eprintln!("Could not open folder {}: {error}", path.display());
        }
        ui.close();
    }
}

fn folder_menu(ui: &mut Ui, launcher: &mut Launcher, serial: &str, remove: bool) -> bool {
    ui.set_width(175.0);
    if launcher.folders.is_empty() {
        ui.add(egui::Label::new("Create a folder using New + in the sidebar.").wrap());
        return false;
    }

    let error_id = ui.scope_id().with(("folder_save_error", serial, remove));
    let mut selected_folder = None;
    for (index, folder) in launcher.folders.iter().enumerate() {
        let already_added = folder.contains_title(serial);
        if remove && !already_added {
            continue;
        }
        if ui
            .add_enabled(remove || !already_added, egui::Button::new(&folder.name).truncate())
            .on_disabled_hover_text("Already in this folder")
            .clicked()
        {
            selected_folder = Some(index);
        }
    }

    if let Some(index) = selected_folder {
        let result = if remove {
            launcher.remove_title_from_folder(index, serial)
        } else {
            launcher.add_title_to_folder(index, serial)
        };
        match result {
            Ok(()) => {
                ui.data_mut(|data| data.remove::<String>(error_id));
                ui.close();
                return true;
            }
            Err(error) => ui.data_mut(|data| {
                data.insert_temp(error_id, format!("Could not save the folder: {error}"));
            }),
        }
    }
    if let Some(error) = ui.data(|data| data.get_temp::<String>(error_id)) {
        ui.add(egui::Label::new(egui::RichText::new(error).color(ui.visuals().error_fg_color)).wrap());
    }
    false
}
