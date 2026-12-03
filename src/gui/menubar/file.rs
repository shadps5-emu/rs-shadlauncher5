use crate::config::emulator::Config;
use crate::gui::windows::file::FileWindow;
use eframe::egui;
use eframe::egui::Button;

#[derive(Default)]
pub struct File {
    file_window: FileWindow,
}

impl File {
    pub fn show(&mut self, ui: &mut egui::Ui, config: &Config) {
        ui.menu_button("File", |ui| {
            if ui
                .add(
                    Button::image_and_text(
                        egui::include_image!("../../assets/menubar/file/install.svg"),
                        "Install PKGs",
                    )
                    .image_tint_follows_text_color(true),
                )
                .clicked()
            {
                self.file_window.open(config);
            }
            if ui
                .add(
                    Button::image_and_text(
                        egui::include_image!("../../assets/menubar/file/exit.svg"),
                        "Exit",
                    )
                    .image_tint_follows_text_color(true),
                )
                .clicked()
            {
                ui.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
        self.file_window.show(ui)
    }
}
