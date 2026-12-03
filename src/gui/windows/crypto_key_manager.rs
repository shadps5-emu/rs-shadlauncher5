use crate::config::keys::{Keys, Keyset};
use eframe::egui;

#[derive(Default)]
pub struct CryptoKeyManagerWindow {
    open: bool,
    selected_tab: Tabs,
    draft: Keys,
    error: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
enum Tabs {
    #[default]
    Hmac,
    TrophyKey,
    FakeKeyset,
    DebugRifKeyset,
    PkgDerivedKey3,
}

impl CryptoKeyManagerWindow {
    pub fn open(&mut self, keys: &Keys) {
        if !self.open {
            self.draft = keys.clone();
            self.error = None;
            self.open = true;
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui, keys: &mut Keys) {
        if !self.open {
            return;
        }

        let mut load = false;
        let mut save = false;
        egui::Window::new("Crypto Key Manager")
            .open(&mut self.open)
            .default_size(egui::vec2(620.0, 620.0))
            .collapsible(false)
            .show(ui.ctx(), |ui| {
                egui::Panel::bottom("crypto_key_manager_footer")
                    .resizable(false)
                    .show(ui, |ui| {
                        if let Some(error) = &self.error {
                            ui.colored_label(ui.visuals().error_fg_color, error);
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Cancel").clicked() {
                                ui.close_kind(egui::UiKind::Window);
                            }
                            save = ui.button("Save").clicked();
                            load = ui.button("Load Keys").clicked();
                        });
                    });
                ui.horizontal_wrapped(|ui| {
                    for (tab, label) in [
                        (Tabs::Hmac, "HMAC"),
                        (Tabs::TrophyKey, "Trophy Key"),
                        (Tabs::FakeKeyset, "Fake Keyset"),
                        (Tabs::DebugRifKeyset, "Debug RIF Keyset"),
                        (Tabs::PkgDerivedKey3, "PKG Derived Key 3"),
                    ] {
                        ui.selectable_value(&mut self.selected_tab, tab, label);
                    }
                });
                ui.separator();
                ui.push_id(self.selected_tab, |ui| match self.selected_tab {
                    Tabs::Hmac => Hmac::show(ui, &mut self.draft.hmac_key),
                    Tabs::TrophyKey => TrophyKey::show(ui, &mut self.draft.trophy_key_set.release_trophy_key),
                    Tabs::FakeKeyset => show_keyset(ui, &mut self.draft.fake_keyset),
                    Tabs::DebugRifKeyset => show_keyset(ui, &mut self.draft.debug_rif_keyset),
                    Tabs::PkgDerivedKey3 => show_keyset(ui, &mut self.draft.pkg_derived_key3_keyset),
                });
            });

        if load {
            match Keys::try_load() {
                Ok(draft) => {
                    self.draft = draft;
                    self.error = None;
                }
                Err(error) => self.error = Some(format!("Could not load keys: {error}")),
            }
        } else if save {
            match self.draft.save() {
                Ok(()) => {
                    keys.clone_from(&self.draft);
                    self.open = false;
                }
                Err(error) => self.error = Some(format!("Could not save keys: {error}")),
            }
        }
    }
}

struct Hmac;
impl Hmac {
    pub fn show(ui: &mut egui::Ui, key: &mut String) {
        ui.label(egui::RichText::new("HMAC key").strong());
        ui.add(
            egui::TextEdit::singleline(key)
                .desired_width(f32::INFINITY)
                .hint_text("Enter a hexadecimal key"),
        );
        ui.label("Used to check if a title has an update.");
    }
}

struct TrophyKey;
impl TrophyKey {
    pub fn show(ui: &mut egui::Ui, key: &mut String) {
        ui.label(egui::RichText::new("Trophy key").strong());
        ui.add(
            egui::TextEdit::singleline(key)
                .desired_width(f32::INFINITY)
                .hint_text("Enter a hexadecimal key"),
        );
        ui.label("Used for trophy decryption.");
    }
}

fn show_keyset(ui: &mut egui::Ui, keyset: &mut Keyset) {
    egui::ScrollArea::vertical()
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.label("Enter each RSA component as an even-length hexadecimal string.");
            let mut fields = [
                ("Coefficient", &mut keyset.coefficient),
                ("Exponent 1", &mut keyset.exponent1),
                ("Exponent 2", &mut keyset.exponent2),
                ("Modulus", &mut keyset.modulus),
                ("Prime 1", &mut keyset.prime1),
                ("Prime 2", &mut keyset.prime2),
                ("Private Exponent", &mut keyset.private_exponent),
                ("Public Exponent", &mut keyset.public_exponent),
            ];
            egui::Frame::group(ui.style()).show(ui, |ui| {
                egui::Grid::new("rsa_key_components")
                    .num_columns(2)
                    .spacing([12.0, 8.0])
                    .show(ui, |ui| {
                        for (label, value) in &mut fields {
                            let label_response = ui.label(*label);
                            let edit = ui.add(
                                egui::TextEdit::multiline(*value)
                                    .id_salt(*label)
                                    .desired_width(f32::INFINITY)
                                    .desired_rows(3)
                                    .font(egui::TextStyle::Monospace)
                                    .hint_text(format!("Enter {label}")),
                            );
                            edit.labelled_by(label_response.id);
                            ui.end_row();
                        }
                    });
            });
            if fields.iter().any(|(_, value)| {
                !value.len().is_multiple_of(2) || !value.bytes().all(|byte| byte.is_ascii_hexdigit())
            }) {
                ui.colored_label(
                    ui.visuals().error_fg_color,
                    "Each field must have an even number of hexadecimal digits.",
                );
            } else if fields.iter().all(|(_, value)| value.is_empty()) {
                ui.label("All fields empty.");
            } else if fields.iter().any(|(_, value)| value.is_empty()) {
                ui.label("Some fields are empty.");
            } else {
                ui.label("All fields contain valid hexadecimal strings.");
            }
        });
}
