pub mod dark;
pub mod light;

use crate::launcher::themes::dark::dark;
use crate::launcher::themes::light::light;
use eframe::egui::Visuals;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum AppTheme {
    Light = 0,
    Dark = 1,
}

impl AppTheme {
    pub const ALL: &'static [AppTheme] = &[AppTheme::Light, AppTheme::Dark];

    pub fn from_id(id: u32) -> Option<AppTheme> {
        Self::ALL
            .iter()
            .copied()
            .find(|app_theme| *app_theme as u32 == id)
    }

    pub fn label(app_theme: AppTheme) -> String {
        String::from(match app_theme {
            AppTheme::Dark => "Dark",
            AppTheme::Light => "Light",
        })
    }

    pub fn visuals(&self) -> Visuals {
        match self {
            Self::Light => light(),
            Self::Dark => dark(),
        }
    }
}

// Apply translucent selection
pub fn table_visuals(ui: &mut eframe::egui::Ui) {
    let visuals = ui.visuals_mut();
    let [r, g, b, _] = visuals.selection.bg_fill.to_srgba_unmultiplied();
    visuals.table.selected_row_fill = Some(eframe::egui::Color32::from_rgba_unmultiplied(r, g, b, 103));
    let [r, g, b, _] = visuals.widgets.hovered.bg_fill.to_srgba_unmultiplied();
    visuals.table.hovered_row_fill = Some(eframe::egui::Color32::from_rgba_unmultiplied(r, g, b, 103));
}
