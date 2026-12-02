use crate::config::keys::Keys;
use crate::gui::windows::crypto_key_manager::CryptoKeyManagerWindow;
use eframe::egui;

#[derive(Default)]
pub struct Utilities {
    crypto_key_manager: CryptoKeyManagerWindow,
}

impl Utilities {
    pub fn show(&mut self, ui: &mut egui::Ui, keys: &mut Keys) {
        ui.menu_button("Utilities", |ui| {
            let _ = ui.button("Export Title List");
            if ui
                .add(
                    egui::Button::image_and_text(
                        egui::include_image!("../../assets/toolbar/key.svg"),
                        "Crypto Key Manager",
                    )
                    .image_tint_follows_text_color(true),
                )
                .clicked()
            {
                self.crypto_key_manager.open(keys);
                ui.close();
            }
            let _ = ui.button("Configure Hotkeys");
            ui.add(egui::Button::image_and_text(
                egui::include_image!("../../assets/toolbar/world.svg"),
                "Network Host Override",
            ));
        });
        self.crypto_key_manager.show(ui, keys);
    }
}
