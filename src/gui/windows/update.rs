use crate::gui::windows::changelog;
use crate::launcher::update::{self, CheckResult, Download, Update};
use eframe::egui;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
    mpsc::{self, Receiver, Sender, TryRecvError},
};

#[derive(Default, PartialEq, Eq, Clone, Copy)]
enum Phase {
    #[default]
    Idle,
    Checking,
    Downloading,
    Installing,
}

enum Event {
    Checked(Result<CheckResult, String>),
    Progress(f32),
    Downloaded(Result<Download, String>),
    Installed(Result<(), String>),
}

#[derive(Default)]
pub struct UpdateWindow {
    pub open: bool,
    phase: Phase,
    receiver: Option<Receiver<Event>>,
    cancel: Arc<AtomicBool>,
    update: Option<Arc<Update>>,
    notice: Option<&'static str>,
    progress: f32,
    error: Option<String>,
    silent: bool,
}

impl UpdateWindow {
    pub fn start(&mut self, ctx: &egui::Context) {
        self.begin(ctx, false);
    }

    pub fn check_at_startup(&mut self, ctx: &egui::Context) {
        self.begin(ctx, true);
    }

    fn begin(&mut self, ctx: &egui::Context, silent: bool) {
        self.silent = silent;
        self.open = !silent;
        if self.receiver.is_some() {
            return;
        }
        self.update = None;
        self.notice = None;
        self.spawn(ctx, Phase::Checking, move |sender, ctx, cancel| {
            let result = update::check(&cancel);
            let _ = sender.send(Event::Checked(result));
            ctx.request_repaint();
        });
        ctx.request_repaint();
    }

    fn spawn(
        &mut self,
        ctx: &egui::Context,
        phase: Phase,
        task: impl FnOnce(Sender<Event>, egui::Context, Arc<AtomicBool>) + Send + 'static,
    ) {
        let (sender, receiver) = mpsc::channel();
        self.cancel = Arc::new(AtomicBool::new(false));
        let cancel = self.cancel.clone();
        let ctx = ctx.clone();
        self.error = None;
        match std::thread::Builder::new()
            .name("launcher-update".into())
            .spawn(move || task(sender, ctx, cancel))
        {
            Ok(_) => {
                self.receiver = Some(receiver);
                self.phase = phase;
            }
            Err(error) => self.fail(format!("Could not start the update worker: {error}")),
        }
    }

    fn fail(&mut self, error: String) {
        self.receiver = None;
        self.phase = Phase::Idle;
        if self.silent {
            eprintln!("Launcher update: {error}");
        }
        self.error = Some(error);
    }

    fn poll(&mut self, ctx: &egui::Context) {
        while let Some(receiver) = &self.receiver {
            match receiver.try_recv() {
                Ok(Event::Progress(fraction)) => self.progress = fraction,
                Ok(Event::Checked(result)) => {
                    self.receiver = None;
                    self.phase = Phase::Idle;
                    match result {
                        Ok(CheckResult::Available(update)) => {
                            self.open = true;
                            self.update = Some(Arc::from(update));
                        }
                        Ok(CheckResult::UpToDate) => {
                            self.notice = Some("You’re already on the latest launcher release.");
                            self.open = !self.silent;
                        }
                        Ok(CheckResult::ReleaseOnly) => {
                            self.notice =
                                Some("The launcher updater is only available on published stable releases.");
                            self.open = !self.silent;
                        }
                        Err(error) => self.fail(error),
                    }
                    break;
                }
                Ok(Event::Downloaded(result)) => {
                    self.receiver = None;
                    match result {
                        Ok(download) => self.spawn(ctx, Phase::Installing, |sender, ctx, _| {
                            let result = update::install(download);
                            let _ = sender.send(Event::Installed(result));
                            ctx.request_repaint();
                        }),
                        Err(error) => self.fail(error),
                    }
                    break;
                }
                Ok(Event::Installed(result)) => {
                    self.receiver = None;
                    match result {
                        Ok(()) => {
                            self.open = false;
                            self.phase = Phase::Idle;
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        Err(error) => self.fail(error),
                    }
                    break;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.fail("The update worker stopped unexpectedly. Try again.".into());
                    break;
                }
            }
        }
    }

    pub fn show(&mut self, ui: &mut egui::Ui) {
        self.poll(ui.ctx());
        if !self.open {
            return;
        }
        if let Some(notice) = self.notice {
            show_notice(ui.ctx(), &mut self.open, notice);
            return;
        }
        let installing = self.phase == Phase::Installing;
        if installing && ui.ctx().input(|input| input.viewport().close_requested()) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        let mut open = self.open;
        let mut download = false;
        let mut retry = false;
        let mut cancel = false;
        let mut window = egui::Window::new("Update Launcher")
            .auto_sized()
            .default_size(egui::vec2(560.0, 0.0))
            .max_width(560.0)
            .collapsible(false);
        if !installing {
            window = window.open(&mut open);
        }
        window.show(ui.ctx(), |ui| {
            if let Some(update) = &self.update {
                egui::Grid::new("launcher_update_versions")
                    .spacing([16.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("Current:");
                        changelog::commit_link(ui, update::REPOSITORY, update::CURRENT_COMMIT);
                        ui.label(update::CURRENT_VERSION);
                        ui.label(update::CURRENT_DATE.get(..10).unwrap_or("Unknown date"));
                        ui.end_row();

                        ui.label("Latest:");
                        changelog::commit_link(ui, update::REPOSITORY, &update.commit);
                        ui.hyperlink_to(&update.version, &update.release_url);
                        ui.label(if update.date.is_empty() {
                            "Unknown date"
                        } else {
                            &update.date
                        });
                        ui.end_row();
                    });
                ui.add_space(8.0);
                changelog::show(ui, update::REPOSITORY, update.pull_requests.as_deref());
                if let Some(error) = &update.install_error {
                    ui.add(egui::Label::new(error).wrap());
                } else {
                    ui.label("The launcher will restart after updating.");
                }
            }
            match self.phase {
                Phase::Checking => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Checking for updates…");
                    });
                }
                Phase::Downloading => {
                    ui.add(
                        egui::ProgressBar::new(self.progress)
                            .show_percentage()
                            .text("Downloading update"),
                    );
                }
                Phase::Installing => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Preparing installation and restart…");
                    });
                }
                Phase::Idle => {}
            }
            if let Some(error) = &self.error {
                ui.add(
                    egui::Label::new(egui::RichText::new(error).color(ui.visuals().error_fg_color)).wrap(),
                );
            }
            ui.add_space(4.0);
            ui.separator();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                let can_update = self.phase == Phase::Idle
                    && self
                        .update
                        .as_ref()
                        .is_some_and(|update| update.install_error.is_none());
                if self.error.is_some() {
                    retry = ui.button("Retry").clicked();
                } else if self.update.is_some() {
                    download = ui.add_enabled(can_update, egui::Button::new("Update")).clicked();
                }
                cancel = ui.add_enabled(!installing, egui::Button::new("Cancel")).clicked();
            });
        });
        if !installing && (cancel || !open || ui.ctx().input(|input| input.key_pressed(egui::Key::Escape))) {
            self.cancel.store(true, Ordering::Relaxed);
            self.receiver = None;
            self.phase = Phase::Idle;
            self.open = false;
        } else if retry {
            self.start(ui.ctx());
        } else if download {
            if let Some(update) = self.update.clone() {
                self.silent = false;
                self.progress = 0.0;
                self.spawn(ui.ctx(), Phase::Downloading, move |sender, ctx, cancel| {
                    let result = update::download(&update, &cancel, |progress| {
                        let _ = sender.send(Event::Progress(progress));
                        ctx.request_repaint();
                    });
                    let _ = sender.send(Event::Downloaded(result));
                    ctx.request_repaint();
                });
            }
        }
    }
}

fn show_notice(ctx: &egui::Context, open: &mut bool, notice: &str) {
    let mut close = false;
    egui::Window::new("Launcher Update")
        .id(egui::Id::unique("launcher_update_notice"))
        .open(open)
        .collapsible(false)
        .auto_sized()
        .default_width(420.0)
        .max_width(420.0)
        .show(ctx, |ui| {
            ui.add(egui::Label::new(notice).wrap());
            ui.add_space(8.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                close = ui.button("OK").clicked();
            });
        });
    if close || ctx.input(|input| input.key_pressed(egui::Key::Escape)) {
        *open = false;
    }
}

impl Drop for UpdateWindow {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}
