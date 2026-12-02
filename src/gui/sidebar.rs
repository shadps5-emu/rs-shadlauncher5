use crate::app::State;
use crate::config::launcher::Launcher;
use crate::library::folders::Folder;
use crate::library::title::Title;
use eframe::egui;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum Filter {
    #[default]
    All,
    Demos,
    International,
    TV,
    VR,
    Neo,
}

impl Filter {
    pub fn label(self) -> String {
        match self {
            Filter::All => String::from("All"),
            Filter::Demos => String::from("Demos"),
            Filter::International => String::from("Default Apps"),
            Filter::TV => String::from("TV Apps"),
            Filter::VR => String::from("VR Support"),
            Filter::Neo => String::from("Pro Support"),
        }
    }

    pub fn matches(self, title: &Title) -> bool {
        match self {
            Self::All => true,
            Self::Demos => title.app_type == Some(3),
            Self::International => title.publisher_id.starts_with("IP"),
            Self::TV => matches!(title.category.as_str(), "media" | "gde" | "gpe"),
            Self::VR => title.supports_vr,
            Self::Neo => title.supports_neo,
        }
    }
}

#[derive(Default)]
pub struct Sidebar {
    pub search: String,
    pub filter: Filter,
    pub indices: Vec<usize>,
    selected_folder: Option<usize>,
    new_folder: Option<NewFolder>,
    folder_save_error: Option<String>,
}

#[derive(Default)]
struct NewFolder {
    name: String,
    save_error: Option<String>,
}

impl Sidebar {
    pub fn show(&mut self, ui: &mut egui::Ui, launcher: &mut Launcher) -> bool {
        let mut changed = false;
        let mut open_new_folder = false;
        let mut delete_folder = None;
        egui::Panel::left("sidebar")
            .default_size(175.0)
            .max_size(250.0)
            .resizable(true)
            .show(ui, |ui| {
                ui.heading("Search");
                if ui
                    .add(
                        egui::TextEdit::singleline(&mut self.search)
                            .id_salt("game_search")
                            .hint_text("Title or CUSA")
                            .desired_width(f32::INFINITY),
                    )
                    .changed()
                {
                    changed = true;
                };
                ui.separator();
                ui.heading("Filters");
                for filter in [
                    Filter::All,
                    Filter::Demos,
                    Filter::International,
                    Filter::TV,
                    Filter::VR,
                    Filter::Neo,
                ] {
                    if ui
                        .add_sized(
                            [ui.available_width(), 28.0],
                            egui::Button::new(filter.label())
                                .selected(self.selected_folder.is_none() && self.filter == filter),
                        )
                        .clicked()
                        && (self.selected_folder.is_some() || self.filter != filter)
                    {
                        self.selected_folder = None;
                        self.filter = filter;
                        changed = true;
                    }
                }
                ui.separator();
                open_new_folder = ui
                    .add_sized([ui.available_width(), 28.0], egui::Button::new("New +"))
                    .clicked();
                if let Some(error) = &self.folder_save_error {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                }
                egui::ScrollArea::vertical().show(ui, |ui| {
                    for (index, folder) in launcher.folders.iter().enumerate() {
                        let (select, delete) =
                            folder_button(ui, &folder.name, self.selected_folder == Some(index));
                        if delete.clicked() {
                            delete_folder = Some(index);
                        } else if select.clicked() {
                            self.selected_folder = Some(index);
                            changed = true;
                        }
                    }
                });
            });

        if let Some(index) = delete_folder {
            match launcher.delete_folder(index) {
                Ok(()) => {
                    self.folder_save_error = None;
                    self.selected_folder = match self.selected_folder {
                        Some(selected) if selected == index => {
                            self.filter = Filter::All;
                            None
                        }
                        Some(selected) if selected > index => Some(selected - 1),
                        selected => selected,
                    };
                    changed = true;
                    ui.ctx().request_repaint();
                }
                Err(error) => self.folder_save_error = Some(format!("Could not delete the folder: {error}")),
            }
        }
        if open_new_folder {
            self.new_folder = Some(NewFolder::default());
        }
        if let Some(draft) = &mut self.new_folder {
            if draft.show(ui.ctx(), launcher, open_new_folder) {
                self.new_folder = None;
            }
        }
        changed
    }

    pub fn search(&self, state: &State) -> Vec<usize> {
        let query = self.search.trim().to_lowercase();
        let folder = self
            .selected_folder
            .and_then(|index| state.launcher.folders.get(index));
        let visible_indices: Vec<usize> = state
            .loaded_titles
            .loaded_titles
            .iter()
            .enumerate()
            .filter(|(_, title)| {
                folder.map_or_else(
                    || self.filter.matches(&title.title),
                    |folder| folder.contains_title(&title.title.serial),
                ) && (query.is_empty()
                    || title.title.name.to_lowercase().contains(&query)
                    || title.title.serial.to_lowercase().contains(&query))
            })
            .map(|(index, _)| index)
            .collect();
        visible_indices
    }
}

fn folder_button(ui: &mut egui::Ui, name: &str, selected: bool) -> (egui::Response, egui::Response) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 28.0), egui::Sense::hover());
    let (name_rect, trash_rect) = rect.split_left_right_at_x((rect.right() - 28.0).max(rect.left()));
    let name_background = ui.painter().add(egui::Shape::Noop);
    let trash_background = ui.painter().add(egui::Shape::Noop);
    let select = ui.place(name_rect, egui::Button::new(name).truncate().frame(false).selected(selected));
    let text_color = if selected {
        ui.visuals().selection.stroke.color
    } else {
        ui.visuals().text_color()
    };
    let trash = egui::Image::new(egui::include_image!("../assets/trash.svg"))
        .fit_to_exact_size(egui::Vec2::splat(16.0))
        .tint(text_color);
    let delete = ui
        .place(trash_rect, egui::Button::image(trash).frame(false))
        .on_hover_text("Delete folder");
    delete.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), format!("Delete {name}"))
    });

    let name_visuals = ui.style().interact_selectable(&select, selected);
    let trash_visuals = ui.style().interact_selectable(&delete, selected);
    let name_corners = egui::CornerRadius {
        ne: 0,
        se: 0,
        ..name_visuals.corner_radius
    };
    let trash_corners = egui::CornerRadius {
        nw: 0,
        sw: 0,
        ..trash_visuals.corner_radius
    };
    for (background, rect, corners, visuals) in [
        (name_background, name_rect, name_corners, name_visuals),
        (trash_background, trash_rect, trash_corners, trash_visuals),
    ] {
        ui.painter().set(
            background,
            egui::epaint::RectShape::new(
                rect,
                corners,
                visuals.weak_bg_fill,
                visuals.bg_stroke,
                egui::StrokeKind::Inside,
            ),
        );
    }
    (select, delete)
}

impl NewFolder {
    fn show(&mut self, ctx: &egui::Context, launcher: &mut Launcher, opened: bool) -> bool {
        let dialog = egui::Modal::new(egui::Id::unique("new_library_folder")).show(ctx, |ui| {
            ui.set_width(280.0);
            ui.heading("New folder");
            let label = ui.label("Folder name");
            let name = ui
                .add(egui::TextEdit::singleline(&mut self.name).desired_width(f32::INFINITY))
                .labelled_by(label.id);
            if opened {
                name.request_focus();
            }
            if let Some(error) = &self.save_error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }

            let trimmed_name = self.name.trim();
            let enter_pressed = name.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            let (cancel, create) = ui
                .horizontal(|ui| {
                    let cancel = ui.button("Cancel").clicked();
                    let selection = ui.visuals().selection;
                    let create = ui
                        .add_enabled(
                            !trimmed_name.is_empty(),
                            egui::Button::new(
                                egui::RichText::new("Create folder").color(selection.stroke.color),
                            )
                            .fill(selection.bg_fill),
                        )
                        .clicked();
                    (cancel, create)
                })
                .inner;
            if cancel {
                return true;
            }
            if (create || enter_pressed) && !trimmed_name.is_empty() {
                launcher.folders.push(Folder::new(trimmed_name.to_owned()));
                match launcher.save() {
                    Ok(()) => return true,
                    Err(error) => {
                        launcher.folders.pop();
                        self.save_error = Some(format!("Could not save the folder: {error}"));
                    }
                }
            }
            false
        });
        dialog.inner || dialog.should_close()
    }
}
