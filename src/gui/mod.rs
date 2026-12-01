use crate::app::State;
use eframe::egui;

pub mod dialogs;
pub mod footer;
mod game_log;
pub mod menubar;
pub mod settings;
pub mod sidebar;
pub mod table;
pub mod toolbar;
pub mod widgets;
pub mod windows;

#[derive(Default)]
pub struct Gui {
    menubar: menubar::MenuBar,
    toolbar: toolbar::Toolbar,
    sidebar: sidebar::Sidebar,
    table: table::Table,
    footer: footer::Footer,
    game_log: game_log::GameLog,
}

impl Gui {
    pub fn show(&mut self, ui: &mut egui::Ui, state: &mut State) {
        self.game_log.receive_output();
        self.menubar.show(ui, state);
        if self.sidebar.show(ui, &mut state.launcher) {
            state.visible_indices = self.sidebar.search(state);
            self.table.sort_titles(state);
        }
        if self.toolbar.show(ui, state, &mut self.table, &mut self.game_log) {
            state.visible_indices = self.sidebar.search(state);
            self.table.sort_titles(state);
        }
        self.footer.show(ui, state);
        self.game_log.show(ui);
        if self.table.show(ui, state, &mut self.game_log) {
            state.visible_indices = self.sidebar.search(state);
            self.table.sort_titles(state);
            ui.ctx().request_repaint();
        }
    }
}
