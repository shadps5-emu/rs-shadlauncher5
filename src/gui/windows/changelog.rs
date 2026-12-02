use crate::github::{MergedPullRequest, Repository};
use eframe::egui;
use egui_extras::{Column, TableBuilder};

pub fn show(ui: &mut egui::Ui, repository: Repository, pull_requests: Result<&[MergedPullRequest], &String>) {
    match pull_requests {
        Ok(pulls) => {
            list_box(ui, |ui| {
                if pulls.is_empty() {
                    ui.label("No pull requests were merged between these commits.");
                }
                for pull in pulls {
                    ui.horizontal_top(|ui| {
                        commit_link(ui, repository, &pull.merge_commit);
                        ui.hyperlink_to(format!("#{}", pull.number), repository.pull_url(pull.number));
                        ui.add(egui::Label::new(&pull.title).wrap());
                    });
                }
            });
        }
        Err(error) => {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
    }
}

pub fn show_table(
    ui: &mut egui::Ui,
    repository: Repository,
    pull_requests: Result<&[MergedPullRequest], &String>,
) {
    let pulls = match pull_requests {
        Ok(pulls) => pulls,
        Err(error) => {
            ui.colored_label(ui.visuals().error_fg_color, error);
            return;
        }
    };

    ui.scope(|ui| {
        *ui.visuals_mut() = egui::Visuals::dark();
        egui::Frame::group(ui.style())
            .fill(ui.visuals().extreme_bg_color)
            .show(ui, |ui| {
                let row_height = ui.spacing().interact_size.y;
                TableBuilder::new(ui)
                    .id_salt("pre_release_pull_requests")
                    .cell_layout(egui::Layout::left_to_right(egui::Align::Center))
                    .auto_shrink([false, true])
                    .min_scrolled_height(0.0)
                    .max_scroll_height(240.0)
                    .column(Column::exact(64.0))
                    .column(Column::remainder().clip(true))
                    .header(row_height, |mut header| {
                        header.col(|ui| {
                            ui.strong("PR");
                        });
                        header.col(|ui| {
                            ui.strong("Title");
                        });
                    })
                    .body(|body| {
                        body.rows(row_height, pulls.len(), |mut row| {
                            let pull = &pulls[row.index()];
                            row.col(|ui| {
                                ui.hyperlink_to(
                                    format!("#{}", pull.number),
                                    repository.pull_url(pull.number),
                                );
                            });
                            row.col(|ui| {
                                ui.add(egui::Label::new(&pull.title).truncate())
                                    .on_hover_text(&pull.title);
                            });
                        });
                    });
                if pulls.is_empty() {
                    ui.label("No pull requests were merged between these commits.");
                }
            });
    });
}

fn list_box(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui)) {
    list_frame(ui, |ui| {
        egui::ScrollArea::vertical()
            .max_height(240.0)
            .auto_shrink([false, true])
            .show(ui, content);
    });
}

fn list_frame(ui: &mut egui::Ui, content: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(egui::Color32::from_gray(24))
        .stroke(egui::Stroke::new(1.0, egui::Color32::from_gray(62)))
        .corner_radius(4.0)
        .inner_margin(8.0)
        .show(ui, |ui| {
            ui.visuals_mut().override_text_color = Some(egui::Color32::from_gray(225));
            ui.visuals_mut().hyperlink_color = egui::Color32::from_rgb(100, 181, 255);
            content(ui);
        });
}

pub fn commit_link(ui: &mut egui::Ui, repository: Repository, sha: &str) {
    if sha == "unknown" {
        ui.monospace("Unknown");
        return;
    }
    ui.hyperlink_to(
        egui::RichText::new(sha.get(..7).unwrap_or(sha))
            .monospace()
            .color(ui.visuals().hyperlink_color),
        repository.commit_url(sha),
    )
    .on_hover_text(sha);
}
