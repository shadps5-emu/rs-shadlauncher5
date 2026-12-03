use eframe::egui;

pub struct Utilities;

impl Utilities {
    pub fn show(ui: &mut egui::Ui) {
        ui.menu_button("Utilities", |ui| {
            let _ = ui.button("Export Title List");
            let _ = ui.button("Configure Hotkeys");
            ui.add(egui::Button::image_and_text(
                egui::include_image!("../../assets/toolbar/world.svg"),
                "Network Host Override",
            ));
        });
    }
}
