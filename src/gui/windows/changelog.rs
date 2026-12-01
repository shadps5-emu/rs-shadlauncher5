use crate::github::{MergedPullRequest, Repository};
use eframe::egui;

pub fn show(ui: &mut egui::Ui, repository: Repository, pull_requests: Result<&[MergedPullRequest], &String>) {
    match pull_requests {
        Ok(pulls) => {
            egui::Frame::new()
                .fill(egui::Color32::from_gray(24))
                .stroke(egui::Stroke::new(1.0, egui::Color32::from_gray(62)))
                .corner_radius(4.0)
                .inner_margin(8.0)
                .show(ui, |ui| {
                    ui.visuals_mut().override_text_color = Some(egui::Color32::from_gray(225));
                    ui.visuals_mut().hyperlink_color = egui::Color32::from_rgb(100, 181, 255);
                    egui::ScrollArea::vertical()
                        .max_height(240.0)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            if pulls.is_empty() {
                                ui.label("No pull requests were merged between these commits.");
                            }
                            for pull in pulls {
                                ui.horizontal_top(|ui| {
                                    commit_link(ui, repository, &pull.merge_commit);
                                    ui.hyperlink_to(
                                        format!("#{}", pull.number),
                                        repository.pull_url(pull.number),
                                    );
                                    ui.add(egui::Label::new(&pull.title).wrap());
                                });
                            }
                        });
                });
        }
        Err(error) => {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
    }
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
