use crate::emulation::process::{self, Control, Event, LaunchConfig};
use crate::library::title::Title;
use crate::versions::{InstalledVersion, Versions};
use eframe::egui::{self, Color32, FontId, TextStyle, Ui, text::LayoutJob, text::TextFormat};
use std::collections::VecDeque;
use std::sync::mpsc::TryRecvError;
use std::time::Duration;

const LOG_LINES: usize = 2_000;

#[derive(Default)]
pub struct GameLog {
    active: Option<ActiveGame>,
    title: String,
    lines: VecDeque<LogLine>,
    streams: [AnsiStyle; 2],
}

struct ActiveGame {
    session: process::Session,
    title: Title,
    version: InstalledVersion,
    config: LaunchConfig,
    controls_ready: bool,
    paused: bool,
    stopping: Option<StopAction>,
}

#[derive(Clone, Copy)]
pub enum StopAction {
    Stop,
    Restart,
}

impl GameLog {
    pub fn is_running(&self) -> bool {
        self.active.is_some()
    }

    pub fn can_resume(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|game| game.paused && game.stopping.is_none())
    }

    pub fn can_pause(&self) -> bool {
        self.active
            .as_ref()
            .is_some_and(|game| game.controls_ready && !game.paused && game.stopping.is_none())
    }

    pub fn can_stop(&self) -> bool {
        self.active.as_ref().is_some_and(|game| game.stopping.is_none())
    }

    pub fn pause(&mut self) {
        if self.can_pause()
            && let Some(game) = &mut self.active
            && game.session.control(Control::Pause)
        {
            game.paused = true;
        }
    }

    pub fn resume(&mut self) {
        if self.can_resume()
            && let Some(game) = &mut self.active
            && game.session.control(Control::Resume)
        {
            game.paused = false;
        }
    }

    pub fn stop(&mut self, action: StopAction) {
        if self.can_stop()
            && let Some(game) = &mut self.active
            && game.session.control(Control::Stop)
        {
            game.stopping = Some(action);
        }
    }

    pub fn launch(&mut self, title: &Title, versions: &Versions, config: LaunchConfig) {
        if self.is_running() {
            return;
        }
        let Some(version) = versions.default_installation() else {
            self.reset_log(title);
            self.push_message("Select a default shadPS5 version in Version Manager.".into(), true);
            return;
        };
        self.start(title.clone(), version.clone(), config);
    }

    fn reset_log(&mut self, title: &Title) {
        self.title.clone_from(&title.title_name);
        self.lines.clear();
        self.streams = Default::default();
    }

    fn start(&mut self, title: Title, version: InstalledVersion, config: LaunchConfig) {
        self.reset_log(&title);
        match process::launch(version.clone(), title.clone(), config) {
            Ok(session) => {
                self.push_message(format!("Launching with {}", version.name), false);
                self.active = Some(ActiveGame {
                    session,
                    title,
                    version,
                    config,
                    controls_ready: false,
                    paused: false,
                    stopping: None,
                });
            }
            Err(error) => self.push_message(format!("Could not start the game: {error}"), true),
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        if self.is_running() {
            ui.ctx().request_repaint_after(Duration::from_millis(32));
        }

        egui::Panel::bottom("game_log")
            .default_size(132.0)
            .size_range(70.0..=280.0)
            .resizable(!self.lines.is_empty())
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.strong("Game log");
                    if !self.title.is_empty() {
                        ui.add(egui::Label::new(&self.title).truncate());
                    }
                });
                ui.separator();
                if self.lines.is_empty() {
                    ui.weak("Double-click a game to launch it.");
                    return;
                }
                let font = TextStyle::Monospace.resolve(ui.style());
                let row_height = ui.fonts_mut(|fonts| fonts.row_height(&font));
                egui::ScrollArea::both()
                    .auto_shrink([false, false])
                    .stick_to_bottom(true)
                    .show_rows(ui, row_height, self.lines.len(), |ui, rows| {
                        let dark = ui.visuals().dark_mode;
                        let text_color = ui.visuals().text_color();
                        for row in rows {
                            let job = self.lines[row].layout(&font, dark, text_color);
                            ui.add(egui::Label::new(job).extend());
                        }
                    });
            });
    }

    pub fn receive_output(&mut self) {
        for _ in 0..1024 {
            let Some(game) = &mut self.active else { break };
            match game.session.events.try_recv() {
                Ok(Event::Output { text, stderr }) => {
                    let line = self.streams[usize::from(stderr)].parse(&text, stderr);
                    self.push(line);
                }
                Ok(Event::ControlsReady(ready)) => {
                    game.controls_ready = ready;
                    game.paused = false;
                }
                Ok(Event::ControlFailed { control, error }) => {
                    match control {
                        Control::Pause => game.paused = false,
                        Control::Resume => game.paused = true,
                        Control::Stop => game.stopping = None,
                    }
                    self.push_message(error, true);
                }
                Ok(Event::Finished(result)) => {
                    let game = self.active.take().expect("finished game is active");
                    match (result, game.stopping) {
                        (Ok(_), Some(StopAction::Restart)) => {
                            self.start(game.title, game.version, game.config)
                        }
                        (Ok(_), Some(StopAction::Stop)) => self.push_message("Game stopped.".into(), false),
                        (Ok(status), None) if status.success() => {
                            self.push_message("Game exited.".into(), false)
                        }
                        (Ok(status), None) => {
                            self.push_message(format!("shadPS5 exited with {status}."), true)
                        }
                        (Err(error), _) => self.push_message(error, true),
                    }
                }
                Err(TryRecvError::Disconnected) => {
                    self.active = None;
                    self.push_message("The shadPS5 session ended unexpectedly.".into(), true);
                }
                Err(TryRecvError::Empty) => break,
            }
        }
    }

    fn push_message(&mut self, text: String, error: bool) {
        self.push(AnsiStyle::default().parse(&text, error));
    }

    fn push(&mut self, line: LogLine) {
        if self.lines.len() == LOG_LINES {
            self.lines.pop_front();
        }
        self.lines.push_back(line);
    }
}

#[derive(Clone, Copy)]
enum LogColor {
    Indexed(u8),
    Rgb(u8, u8, u8),
}

impl LogColor {
    fn resolve(self, dark: bool) -> Color32 {
        const DARK: [[u8; 3]; 16] = [
            [105, 105, 105],
            [226, 94, 94],
            [110, 179, 105],
            [213, 176, 76],
            [108, 151, 240],
            [205, 124, 206],
            [83, 183, 199],
            [203, 203, 203],
            [149, 149, 149],
            [255, 117, 117],
            [150, 216, 128],
            [255, 215, 110],
            [151, 180, 255],
            [238, 158, 234],
            [130, 224, 232],
            [240, 240, 240],
        ];
        const LIGHT: [[u8; 3]; 16] = [
            [32, 32, 32],
            [155, 32, 32],
            [36, 110, 42],
            [126, 87, 0],
            [33, 75, 156],
            [124, 53, 125],
            [0, 105, 125],
            [52, 52, 52],
            [94, 94, 94],
            [175, 42, 42],
            [42, 129, 53],
            [135, 95, 0],
            [40, 85, 173],
            [145, 55, 135],
            [0, 114, 132],
            [48, 48, 48],
        ];
        let [red, green, blue] = match self {
            Self::Indexed(index @ 0..=15) => (if dark { DARK } else { LIGHT })[usize::from(index)],
            Self::Indexed(index @ 16..=231) => {
                let level = [0, 95, 135, 175, 215, 255];
                let index = usize::from(index - 16);
                [level[index / 36], level[index / 6 % 6], level[index % 6]]
            }
            Self::Indexed(index) => [8 + (index - 232) * 10; 3],
            Self::Rgb(red, green, blue) => [red, green, blue],
        };
        Color32::from_rgb(red, green, blue)
    }
}

#[derive(Default)]
struct AnsiStyle {
    foreground: Option<LogColor>,
    bright: bool,
}

struct LogLine(Vec<(String, Option<LogColor>)>);

impl LogLine {
    fn layout(&self, font: &FontId, dark: bool, text_color: Color32) -> LayoutJob {
        let mut job = LayoutJob::default();
        for (text, color) in &self.0 {
            let color = color.map_or(text_color, |color| color.resolve(dark));
            job.append(text, 0.0, TextFormat::simple(font.clone(), color));
        }
        job
    }
}

impl AnsiStyle {
    fn parse(&mut self, mut text: &str, stderr: bool) -> LogLine {
        let mut spans = Vec::new();
        let fallback = severity_color(text, stderr);
        while let Some((before, control)) = text.split_once("\x1b[") {
            if !before.is_empty() {
                spans.push((before.to_owned(), self.color().or(fallback)));
            }
            let Some(end) = control.find(|ch: char| ('@'..='~').contains(&ch)) else {
                text = "";
                break;
            };
            if control.as_bytes()[end] == b'm' {
                self.apply(&control[..end]);
            }
            text = &control[end + 1..];
        }
        if !text.is_empty() || spans.is_empty() {
            spans.push((text.to_owned(), self.color().or(fallback)));
        }
        LogLine(spans)
    }

    fn color(&self) -> Option<LogColor> {
        match self.foreground {
            Some(LogColor::Indexed(index @ 0..=7)) if self.bright => Some(LogColor::Indexed(index + 8)),
            color => color,
        }
    }

    fn apply(&mut self, parameters: &str) {
        let mut codes = parameters.split(';').map(|code| {
            if code.is_empty() {
                Some(0)
            } else {
                code.parse::<u8>().ok()
            }
        });
        while let Some(code) = codes.next() {
            match code {
                Some(0) => *self = Self::default(),
                Some(1) => self.bright = true,
                Some(22) => self.bright = false,
                Some(code @ 30..=37) => self.foreground = Some(LogColor::Indexed(code - 30)),
                Some(code @ 90..=97) => self.foreground = Some(LogColor::Indexed(code - 90 + 8)),
                Some(39) => self.foreground = None,
                Some(38) => match codes.next().flatten() {
                    Some(5) => self.foreground = codes.next().flatten().map(LogColor::Indexed),
                    Some(2) => {
                        if let (Some(red), Some(green), Some(blue)) =
                            (codes.next().flatten(), codes.next().flatten(), codes.next().flatten())
                        {
                            self.foreground = Some(LogColor::Rgb(red, green, blue));
                        }
                    }
                    _ => {}
                },
                _ => {}
            }
        }
    }
}

fn severity_color(text: &str, stderr: bool) -> Option<LogColor> {
    let level = text
        .strip_prefix('[')
        .and_then(|text| text.split_once("] <"))
        .and_then(|(_, text)| text.split_once('>'))
        .map(|(level, _)| level.to_ascii_lowercase());
    match level.as_deref() {
        Some("trace") => Some(LogColor::Indexed(8)),
        Some("debug") => Some(LogColor::Indexed(6)),
        Some("warning" | "warn") => Some(LogColor::Indexed(11)),
        Some("error") => Some(LogColor::Indexed(9)),
        Some("critical") => Some(LogColor::Indexed(13)),
        None if stderr => Some(LogColor::Indexed(9)),
        _ => None,
    }
}
