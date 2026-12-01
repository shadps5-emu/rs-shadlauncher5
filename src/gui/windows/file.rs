use eframe::egui;

#[derive(Default)]
pub struct FileWindow {
    pub open: bool,
}

impl FileWindow {
    pub fn show(&mut self, ui: &mut egui::Ui) {
        if ! self.open {
            return
        }

        egui::Window::new("Install PKGs")
            .open(&mut self.open)
            .default_size(egui::vec2(500.0, 200.0))
            .collapsible(false)
            .show(ui.ctx(), |ui| {
                ui.label("Coming soon");
            });
    }
}

