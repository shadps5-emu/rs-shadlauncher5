use crate::app::State;
use eframe::egui;
use egui_extras::{Size, StripBuilder};

#[derive(Default)]
pub struct VersionManager {
    pub open: bool,
}

impl VersionManager {
    pub fn show(&mut self, ui: &mut egui::Ui, state: &mut State) {
        if !self.open {
            return;
        }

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
                            if ui.button("Browse").clicked() {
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
                    .size(Size::remainder().at_least(150.0)) // left: installed
                    .size(Size::exact(12.0)) // gap
                    .size(Size::exact(240.0)) // right: download
                    .clip(true)
                    .horizontal(|mut strip| {
                        // Left column
                        strip.cell(|ui| {
                            StripBuilder::new(ui)
                                .size(Size::exact(22.0)) // label
                                .size(Size::remainder()) // list
                                .size(Size::exact(32.0)) // buttons
                                .clip(true)
                                .vertical(|mut strip| {
                                    strip.cell(|ui| {
                                        ui.label("Installed");
                                    });
                                    strip.cell(|ui| list_frame(ui, "installed_versions_list"));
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

                        strip.empty(); // gap

                        // Right column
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
                                        ui.label("Download");
                                    });
                                    strip.cell(|ui| {
                                        full_width_button(ui, "Refresh List");
                                    });
                                    strip.cell(|ui| list_frame(ui, "download_versions_list"));
                                    strip.cell(|ui| {
                                        ui.add_space(6.0);
                                        let (mut a, mut b) = (false, false);
                                        ui.checkbox(&mut a, "Check for Pre-release updates at startup");
                                        ui.checkbox(&mut b, "Always Show Changelog");
                                    });
                                    strip.cell(|ui| {
                                        ui.add_space(6.0);
                                        full_width_button(ui, "Check for Pre-release Updates");
                                    });
                                });
                        });
                    });
            });
    }
}

fn list_frame(ui: &mut egui::Ui, id: &str) {
    let frame = egui::Frame::group(ui.style()).fill(ui.visuals().extreme_bg_color);
    let inner_size = ui.available_size() - frame.total_margin().sum();

    frame.show(ui, |ui| {
        ui.set_min_size(inner_size);
        ui.set_max_size(inner_size);
        egui::ScrollArea::vertical()
            .id_salt(id)
            .auto_shrink(false)
            .show(ui, |_ui| {});
    });
}

fn full_width_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add_sized([ui.available_width(), 24.0], egui::Button::new(text))
}
