//! The window: one small window in three states (set up, recording, done), and the list of earlier runs.

use eframe::egui::{self, Color32, CornerRadius, RichText, Sense, Stroke, Vec2};
use recorder::config::{self, Choices, Length, Place};
use recorder::session::{self, Outcome, Phase, Session};
use recorder::{modes, platform, presentmon, send};
use std::sync::{Arc, Mutex};

const BG: Color32 = Color32::from_rgb(0x0f, 0x12, 0x16);
const FIELD: Color32 = Color32::from_rgb(0x16, 0x1a, 0x20);
const LINE: Color32 = Color32::from_rgb(0x23, 0x27, 0x2e);
const EDGE: Color32 = Color32::from_rgb(0x3a, 0x40, 0x49);
const INK: Color32 = Color32::from_rgb(0xf1, 0xf3, 0xf5);
const MUT: Color32 = Color32::from_rgb(0x9a, 0xa3, 0xad);
const AMBER: Color32 = Color32::from_rgb(0xf0, 0xa0, 0x4b);
const ON_AMBER: Color32 = Color32::from_rgb(0x14, 0x11, 0x0a);
const GREEN: Color32 = Color32::from_rgb(0x1f, 0xb8, 0x50);
const RED: Color32 = Color32::from_rgb(0xff, 0x6b, 0x6b);

const PRESENTMON_RELEASES: &str = "https://github.com/GameTechDev/PresentMon/releases";

/// Whether a newer recorder is out, as far as this window has been told: by the person's own "Check for a newer
/// one" on the first screen, or by a server's answer to a Send. Nothing is asked in the background, ever (Luka,
/// 11 Dec 2026: the check is the person's to trigger).
#[derive(Clone)]
enum Update {
    NotAsked,
    Asking,
    Newest,
    Newer(send::Current),
    NotSaid,
    Failed(String),
}

enum Sent {
    No,
    Sending,
    Opened(String),
    Failed(String),
}

enum View {
    Setup,
    Running(Session),
    Done(Outcome, Arc<Mutex<Sent>>),
    Failed(String),
    /// The recordings kept on this PC, newest first, read when the list is opened.
    Runs(Vec<session::Kept>),
}

/// The open map list: a search line, then every map by its kind of match in two columns. With something typed,
/// the maps that fit it, best first; Enter takes the first. A map that is not listed (newer than this recorder)
/// can be kept as it was typed.
fn map_list(ui: &mut egui::Ui, map: &mut String, typed: &mut String, opened_now: bool) {
    use recorder::maps::{self, Kind};
    ui.set_min_width(372.0);
    let search = ui.add(egui::TextEdit::singleline(typed).hint_text("Type a few letters, Enter takes the first").desired_width(f32::INFINITY).char_limit(40));
    // The cursor stays in the search line for as long as the list is open: letters typed at any moment find a map,
    // and Enter never lands on the button that opened the list (which would shut it).
    if opened_now || !search.has_focus() {
        search.request_focus();
    }
    let enter = ui.input(|i| i.key_pressed(egui::Key::Enter)); // the cursor is always in the search line while this is open
    let wanted = typed.trim().to_string();
    let mut pick: Option<String> = None;
    ui.add_space(4.0);
    ui.spacing_mut().item_spacing = Vec2::new(8.0, 1.0); // tight rows: all 31 maps without scrolling
    ui.spacing_mut().button_padding = Vec2::new(8.0, 3.0);
    if wanted.is_empty() {
        ui.columns(2, |c| {
            for (i, kinds) in [[Kind::Control, Kind::Push, Kind::Flashpoint].as_slice(), [Kind::Escort, Kind::Hybrid].as_slice()].into_iter().enumerate() {
                for kind in kinds {
                    c[i].label(RichText::new(kind.name().to_uppercase()).size(10.5).color(MUT));
                    for m in maps::MAPS.iter().filter(|m| m.kind == *kind) {
                        if c[i].selectable_label(map.trim() == m.name, m.name).clicked() {
                            pick = Some(m.name.to_string());
                        }
                    }
                    c[i].add_space(7.0);
                }
            }
        });
        if !map.trim().is_empty() && ui.selectable_label(false, RichText::new("Not said").color(MUT)).clicked() {
            pick = Some(String::new());
        }
    } else {
        let found = maps::matching(&wanted);
        for (i, m) in found.iter().enumerate() {
            let line = ui.horizontal(|ui| {
                let r = ui.selectable_label(i == 0, m.name);
                ui.label(RichText::new(m.kind.name()).size(11.0).color(MUT));
                r
            });
            if line.inner.clicked() || (i == 0 && enter) {
                pick = Some(m.name.to_string());
            }
        }
        if found.is_empty() {
            ui.label(RichText::new("Not one of the listed maps.").size(12.0).color(MUT));
            if ui.selectable_label(true, format!("Keep \u{201c}{}\u{201d} as typed", wanted)).clicked() || enter {
                pick = Some(wanted);
            }
        }
    }
    match pick {
        Some(p) => {
            *map = p;
            typed.clear();
            ui.close();
        }
        None => {}
    }
}

/// A server's address as it is said in a sentence: "fpstick.com" for https://fpstick.com, the address as it is for plain http.
/// A server's address as it is said on screen: "fpstick.com".
fn shown_host(base: &str) -> &str {
    base.strip_prefix("https://").unwrap_or(base)
}

fn shown(t: &send::Target) -> String {
    match t {
        send::Target::ThisPc => "this PC".into(),
        send::Target::Server(base) => base.strip_prefix("https://").unwrap_or(base).to_string(),
    }
}

pub struct App {
    choices: Choices,
    view: View,
    /// Waiting for the next key or mouse button, to become the stop key.
    choosing_key: bool,
    /// The last key pressed while choosing was one that cannot be the stop key.
    key_refused: bool,
    show_command: bool,
    note: Option<String>,
    go: bool,
    /// Redraw without pause (`--show spin`): gives PresentMon something to record when testing without a game.
    spin: bool,
    /// What has been typed into the map list to find a map, and whether that list was open in the last frame.
    map_typed: String,
    map_open: bool,
    /// How many recordings are kept on this PC, for the number on the "Your runs" tab.
    kept: usize,
    update: Arc<Mutex<Update>>,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, go: bool, show: Option<&str>) -> Self {
        let mut v = egui::Visuals::dark();
        v.panel_fill = BG;
        v.window_fill = BG;
        v.extreme_bg_color = FIELD;
        v.override_text_color = Some(INK);
        v.selection.bg_fill = AMBER;
        v.selection.stroke = Stroke::new(1.0, ON_AMBER);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
        v.widgets.inactive.bg_fill = FIELD;
        v.widgets.inactive.weak_bg_fill = FIELD;
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, EDGE);
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x1c, 0x21, 0x28);
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, MUT);
        v.widgets.active.weak_bg_fill = Color32::from_rgb(0x22, 0x28, 0x30);
        v.hyperlink_color = INK;
        // The window has one look, a dark one, whatever Windows is set to. Left to itself the window library follows
        // Windows: on a PC in light mode it switched to its own light look, for which none of the above was set,
        // and drew dark text on this dark window (Sabina's PC, 16 Nov 2026, the first PC in light mode to run it).
        // So the dark look is asked for outright, and the same colours are given to both looks.
        cc.egui_ctx.set_theme(egui::ThemePreference::Dark);
        cc.egui_ctx.set_visuals_of(egui::Theme::Dark, v.clone());
        cc.egui_ctx.set_visuals_of(egui::Theme::Light, v);
        // For checking the look as it is on a PC whose Windows is set to its light mode, where there is none to hand.
        if std::env::var_os("RECORDER_AS_IF_LIGHT").is_some() {
            cc.egui_ctx.set_theme(egui::ThemePreference::Light);
        }
        cc.egui_ctx.all_styles_mut(|s| {
            s.spacing.item_spacing = Vec2::new(8.0, 7.0);
            s.spacing.button_padding = Vec2::new(10.0, 6.0);
            s.spacing.default_area_size.y = 720.0; // room for the map list to show every map at once
        });
        let mut app = App { choices: Choices::load(), view: View::Setup, choosing_key: false, key_refused: false, show_command: false, note: None, go, spin: matches!(show, Some("spin") | Some("spin-net")), map_typed: String::new(), map_open: false, kept: session::kept_runs(&platform::recordings_dir()).len(), update: Arc::new(Mutex::new(Update::NotAsked)) };
        if show == Some("spin-net") {
            // for testing the network record without a game: 64 times a second, a small packet to an address set
            // aside for documentation (192.0.2.1), which no machine has, and a larger one to this program itself,
            // so there is something arriving as well as leaving
            std::thread::spawn(|| {
                let (Ok(out), Ok(me)) = (std::net::UdpSocket::bind("0.0.0.0:0"), std::net::UdpSocket::bind("127.0.0.1:0")) else { return };
                let _ = me.set_nonblocking(true);
                let Ok(my_addr) = me.local_addr() else { return };
                let mut buf = [0u8; 2048];
                loop {
                    let _ = out.send_to(&[0u8; 75], "192.0.2.1:9");
                    let _ = me.send_to(&[0u8; 420], my_addr);
                    while me.recv_from(&mut buf).is_ok() {}
                    std::thread::sleep(std::time::Duration::from_micros(15_625));
                }
            });
        }
        if let Some(state) = show {
            app.show(state);
        }
        app
    }

    /// Puts the window into one of its states with made-up content, without recording anything (`--show STATE`).
    fn show(&mut self, state: &str) {
        self.choices = Choices { map: "King's Row".into(), mode: "Quick Play 6v6".into(), ..Choices::default() };
        let exe = "C:\\Program Files\\Intel\\PresentMon\\PresentMonConsoleApplication\\PresentMon-2.6.0-x64.exe";
        let folder = std::path::PathBuf::from("C:\\Users\\you\\Documents\\Recorder\\2026-11-11_164713");
        let command = presentmon::shown(exe, &presentmon::record_args("Overwatch.exe", &folder.join("frames.csv"), None));
        let still = |phase: Phase, seconds: f64| View::Running(Session::still(session::Status { net: true, since: "18:26:17".into(), phase, seconds, command: command.clone(), outcome: None }));
        // "done-new": the finished screen as a first-time user meets it, with nothing chosen yet
        let state = if state == "done-new" { self.choices = Choices::default(); "done" } else { state };
        self.view = match state {
            "countdown" => still(Phase::Countdown, 3.2),
            "recording" => still(Phase::Recording, 0.0),
            "finishing" => still(Phase::Finishing, 557.0),
            "done" => View::Done(Outcome { game_settings: Some(serde_json::json!({"section": "Render.13", "values": {"TextureDetail": "1"}, "changed_while_recording": false})), packed: folder.join("frames.fpsf"), folder, recording_bytes: 38_300_000, packed_bytes: 6_310_000, frames: 167_865, recorded_s: 557.0, captured_at: "2026-11-11T16:47:13".into(), cpu: Some("AMD Ryzen 7 9850X3D 8-Core Processor".into()), gpu: Some("NVIDIA GeForce RTX 5090".into()), gpu_driver: Some("621.01".into()), memory: Some("32 GB RAM".into()), display: Some("2560 x 1440 at 360 Hz".into()), net: Some(recorder::net::NetSummary { datagrams: 106_512, received: 35_310, sent: 35_600, flows: 3, flow1_share: 0.666, events_lost: 0, ipv6: 0 }), net_note: None }, Arc::new(Mutex::new(Sent::No))),
            "failed" => View::Failed("Overwatch is not running. Start the game, then press Record again.".into()),
            "runs" => View::Runs(session::kept_runs(&platform::recordings_dir())),
            "command" => {
                self.show_command = true;
                View::Setup
            }
            _ => View::Setup,
        };
    }

    fn record(&mut self, ctx: &egui::Context) {
        self.note = None;
        self.choices.forget_what_was_played();
        self.choices.save();
        let Some(exe) = platform::find_presentmon() else {
            self.note = Some("Intel's PresentMon was not found on this PC. Install it, then press Record again.".into());
            return;
        };
        if !platform::is_elevated() {
            // Recording needs administrator rights. Windows asks once; the window then comes back already counting down.
            if platform::relaunch_elevated("--go") {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            } else {
                self.note = Some("Windows did not give permission, so nothing was recorded.".into());
            }
            return;
        }
        let ctx = ctx.clone();
        self.view = View::Running(session::start(self.choices.clone(), exe, platform::recordings_dir(), move || ctx.request_repaint()));
    }
}

fn label(ui: &mut egui::Ui, text: &str) {
    ui.add_space(6.0);
    ui.label(RichText::new(text.to_uppercase()).size(11.0).strong().color(MUT));
}

fn note(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(12.0).color(MUT));
}

/// A row of choices of which one is picked, drawn as one bar.
fn segments<T: PartialEq + Copy>(ui: &mut egui::Ui, current: T, options: &[(T, &str)]) -> Option<T> {
    let mut picked = None;
    egui::Frame::new().fill(FIELD).corner_radius(CornerRadius::same(10)).inner_margin(4.0).show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let w = (ui.available_width() - 4.0 * (options.len() as f32 - 1.0)) / options.len() as f32;
        ui.horizontal(|ui| {
            for (value, text) in options {
                let on = *value == current;
                let b = egui::Button::new(RichText::new(*text).size(13.0).color(if on { ON_AMBER } else { INK }).strong())
                    .fill(if on { AMBER } else { Color32::TRANSPARENT })
                    .stroke(Stroke::NONE)
                    .corner_radius(CornerRadius::same(7))
                    .min_size(Vec2::new(w, 30.0));
                if ui.add(b).clicked() && !on {
                    picked = Some(*value);
                }
            }
        });
    });
    picked
}

/// An on/off switch with a round knob: green when on.
fn switch(ui: &mut egui::Ui, on: &mut bool, usable: bool) -> egui::Response {
    let (rect, mut response) = ui.allocate_exact_size(Vec2::new(40.0, 22.0), if usable { Sense::click() } else { Sense::hover() });
    if usable && response.clicked() {
        *on = !*on;
        response.mark_changed();
    }
    let how_on = ui.ctx().animate_bool_responsive(response.id, *on);
    let fill = if *on { GREEN } else { EDGE };
    ui.painter().rect_filled(rect, CornerRadius::same(11), if usable { fill } else { fill.gamma_multiply(0.45) });
    let x = egui::lerp((rect.left() + 11.0)..=(rect.right() - 11.0), how_on);
    ui.painter().circle_filled(egui::pos2(x, rect.center().y), 9.0, if usable { Color32::WHITE } else { MUT });
    response
}

fn what_row(ui: &mut egui::Ui, on: &mut bool, usable: bool, name: &str, tag: &str, what: &str, help: &str) {
    ui.horizontal(|ui| {
        switch(ui, on, usable);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.horizontal(|ui| {
                ui.label(RichText::new(name).size(14.0).strong().color(if usable || *on { INK } else { MUT }));
                if !tag.is_empty() {
                    ui.label(RichText::new(tag).size(11.0).color(MUT));
                }
            });
            ui.label(RichText::new(what).size(12.0).color(MUT));
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.add(egui::Label::new(RichText::new(" ? ").size(12.0).color(MUT)).sense(Sense::hover())).on_hover_text(help);
        });
    });
}

fn primary(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add_sized(Vec2::new(ui.available_width(), 40.0), egui::Button::new(RichText::new(text).size(15.0).strong().color(ON_AMBER)).fill(AMBER).stroke(Stroke::NONE).corner_radius(CornerRadius::same(9)))
}

fn secondary(ui: &mut egui::Ui, text: &str, width: f32) -> egui::Response {
    ui.add_sized(Vec2::new(width, 38.0), egui::Button::new(RichText::new(text).size(14.0).strong()).fill(Color32::TRANSPARENT).stroke(Stroke::new(1.0, EDGE)).corner_radius(CornerRadius::same(9)))
}

fn clock(s: f64) -> String {
    let s = s.max(0.0) as u64;
    format!("{}:{:02}", s / 60, s % 60)
}

fn span(s: f64) -> String {
    let s = s.round() as u64;
    if s >= 60 {
        format!("{} min {} s", s / 60, s % 60)
    } else {
        format!("{} s", s)
    }
}

fn size(bytes: u64) -> String {
    if bytes >= 1_000_000 {
        format!("{:.1} MB", bytes as f64 / 1e6)
    } else {
        format!("{} KB", (bytes as f64 / 1e3).round().max(1.0))
    }
}

impl App {
    fn setup(&mut self, ui: &mut egui::Ui) {
        label(ui, "Where are you?");
        if let Some(p) = segments(ui, self.choices.place, &[(Place::InQueue, "In queue or menu"), (Place::InMatch, "Already in a match")]) {
            self.choices.pick_place(p);
        }
        note(ui, match (self.choices.place, self.choices.network) {
            (Place::InQueue, true) => "Records the whole match. Everything before the doors open is cut off for you.",
            (Place::InQueue, false) => "Records the whole match, menus included: without the network stats nothing can tell where play begins.",
            (Place::InMatch, _) => "Records from five seconds after you press Record, for the length you pick.",
        });

        label(ui, "What to record");
        let (mut always, mut later) = (true, false);
        what_row(ui, &mut always, false, "Frame rate performance", "always", "FPS, FPS stability, PC latency",
            "Intel's PresentMon records when each frame started and how long it took. Windows asks for administrator rights for this.");
        what_row(ui, &mut self.choices.network, true, "Game network stats", "", "Server updates and how many arrive late",
            "Windows' own record of the packets the game sends and receives: their times and sizes, never their contents. Addresses are used while recording and never written to a file.");
        what_row(ui, &mut later, false, "Your inputs", "later", "Mouse and key timing", "Not recorded.");

        label(ui, "How long");
        if let Some(l) = segments(ui, self.choices.length, &[(Length::Minutes(1), "1 min"), (Length::Minutes(2), "2 min"), (Length::Minutes(5), "5 min"), (Length::WholeMatch, "Whole match")]) {
            self.choices.length = l;
        }

        label(ui, "Stop key");
        ui.horizontal(|ui| {
            let text = if self.choosing_key { "Press the key or mouse button…".to_string() } else { config::key_name(self.choices.stop_key) };
            let w = ui.available_width() - 86.0;
            egui::Frame::new().fill(FIELD).stroke(Stroke::new(1.0, if self.choosing_key { AMBER } else { LINE })).corner_radius(CornerRadius::same(6)).inner_margin(egui::Margin::symmetric(10, 7)).show(ui, |ui| {
                ui.set_width(w - 22.0);
                ui.label(RichText::new(text).size(13.0));
            });
            if secondary(ui, if self.choosing_key { "Cancel" } else { "Change" }, 74.0).clicked() {
                (self.choosing_key, self.key_refused) = (!self.choosing_key, false);
            }
        });
        if self.choosing_key {
            // The new stop key is the next key or mouse button pressed in this window, heard as any program hears
            // what is pressed in its own window. Nothing asks Windows about the keyboard as a whole: until 0.1.2 every
            // key was asked about in turn while this waited, which is also how a keylogger listens.
            let heard = ui.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Key { key: egui::Key::Escape, pressed: true, .. } => Some(Err(false)),
                    egui::Event::Key { key, pressed: true, repeat: false, .. } => Some(config::key_from_window(key.name()).ok_or(true)),
                    egui::Event::PointerButton { button, pressed: true, .. } => match button {
                        egui::PointerButton::Middle => config::key_from_mouse_button(3).map(Ok),
                        egui::PointerButton::Extra1 => config::key_from_mouse_button(4).map(Ok),
                        egui::PointerButton::Extra2 => config::key_from_mouse_button(5).map(Ok),
                        _ => None,
                    },
                    _ => None,
                })
            });
            match heard {
                Some(Ok(vk)) => {
                    self.choices.stop_key = vk;
                    (self.choosing_key, self.key_refused) = (false, false);
                }
                Some(Err(refused)) => (self.choosing_key, self.key_refused) = (refused, refused),
                None => {}
            }
        }
        if self.key_refused {
            note(ui, "That key cannot be the stop key. Use a letter, a digit, an F key, or a side button of the mouse.");
        }
        ui.horizontal(|ui| {
            switch(ui, &mut self.choices.hold_to_stop, true);
            ui.label(RichText::new("Hold for 1 second, so a press in a fight does not end it").size(13.0));
        });
        note(ui, &format!("It also stops after {} minutes, or when the game closes.", config::CAP_S / 60));

        note(ui, "Also read from this PC when a recording ends: the CPU and graphics card model, the graphics driver's version, how much memory is fitted, and the screen's mode.");

        ui.add_space(8.0);
        let record = primary(ui, "    Record");
        ui.painter().circle_filled(egui::pos2(record.rect.center().x - 30.0, record.rect.center().y), 5.5, Color32::from_rgb(0xb3, 0x26, 0x1e));
        if record.clicked() {
            let ctx = ui.ctx().clone();
            self.record(&ctx);
        }
        ui.vertical_centered(|ui| {
            note(ui, "Starts 5 seconds after you press it, with a sound. Windows asks for permission once.");
            if let Some(n) = &self.note {
                ui.label(RichText::new(n).size(13.0).color(RED));
                if n.contains("PresentMon was not found") {
                    ui.hyperlink_to("Intel's PresentMon releases", PRESENTMON_RELEASES);
                }
            }
            if ui.link(RichText::new(if self.show_command { "Hide what will run" } else { "Don't trust us? See exactly what will run" }).size(13.0)).clicked() {
                self.show_command = !self.show_command;
            }
            ui.add_space(6.0);
            Self::update_line(&self.update, &self.choices.send_to, ui);
        });
        if self.show_command {
            let exe = platform::find_presentmon().map(|p| p.display().to_string()).unwrap_or_else(|| "PresentMon.exe (not found on this PC)".into());
            let out = platform::recordings_dir().join("<date and time>").join("frames.csv");
            command_box(ui, &presentmon::shown(&exe, &presentmon::record_args(&self.choices.process, &out, self.choices.seconds())));
            note(ui, "That is Intel's PresentMon, unchanged. This program starts it, waits for your stop key, then reads the file it wrote. Nothing is sent anywhere until you press Send.");
        }
    }

    /// "Version 0.1.7 is out", with the way to it, once that is known.
    fn newer_notice(update: &Arc<Mutex<Update>>, ui: &mut egui::Ui) {
        let Update::Newer(c) = update.lock().unwrap().clone() else { return };
        ui.label(RichText::new(format!("Recorder version {} is out. This one is {}.", c.version, send::MINE)).size(13.0).color(AMBER));
        if ui.link(RichText::new("Open the download").size(13.0)).on_hover_text(c.page()).clicked() {
            platform::open_url(&c.page());
        }
    }

    /// The foot of the first screen: this version, and the one request the recorder makes that is not a Send. It
    /// asks the server recordings are sent to (FPStick's own unless another is typed in) which version is current,
    /// and only on this click.
    fn update_line(update: &Arc<Mutex<Update>>, send_to: &str, ui: &mut egui::Ui) {
        let state = update.lock().unwrap().clone();
        let base = match send::target(send_to) {
            Ok(send::Target::Server(base)) => base,
            _ => send::HOME.to_string(),
        };
        match &state {
            Update::Asking => return note(ui, &format!("Asking {} which version is current…", shown_host(&base))),
            Update::Newer(_) => return Self::newer_notice(update, ui),
            Update::Newest => note(ui, &format!("Version {} is the newest.", send::MINE)),
            Update::NotSaid => note(ui, &format!("{} does not say which version is current.", shown_host(&base))),
            Update::Failed(why) => {
                ui.label(RichText::new(why).size(12.0).color(AMBER));
            }
            Update::NotAsked => {}
        }
        let text = if matches!(state, Update::NotAsked) { format!("Version {} · Check for a newer one", send::MINE) } else { "Check again".to_string() };
        if ui.link(RichText::new(text).size(12.0).color(MUT)).on_hover_text(format!("Asks {} once which version is current. Nothing about you or this PC goes with the question, and nothing is asked unless you click.", shown_host(&base))).clicked() {
            *update.lock().unwrap() = Update::Asking;
            let (update, ctx) = (update.clone(), ui.ctx().clone());
            std::thread::spawn(move || {
                let now = match send::ask_current(&base) {
                    Ok(Some(c)) if c.is_newer() => Update::Newer(c),
                    Ok(Some(_)) => Update::Newest,
                    Ok(None) => Update::NotSaid,
                    Err(why) => Update::Failed(why),
                };
                *update.lock().unwrap() = now;
                ctx.request_repaint();
            });
        }
    }

    fn running(&mut self, ui: &mut egui::Ui) -> Option<View> {
        let View::Running(s) = &self.view else { return None };
        let st = s.get();
        match &st.phase {
            Phase::Done => return st.outcome.clone().map(|o| View::Done(o, Arc::new(Mutex::new(Sent::No)))),
            Phase::Failed(why) => return Some(View::Failed(why.clone())),
            Phase::Cancelled => {
                self.note = None;
                return Some(View::Setup);
            }
            _ => {}
        }
        let key = config::key_name(self.choices.stop_key);
        let key = key.split(" · ").next().unwrap_or(&key).to_string();
        let how_to_stop = if self.choices.hold_to_stop { format!("To stop, hold {} for a second.", key) } else { format!("To stop, press {}.", key) };
        if st.phase == Phase::Recording {
            // While the game is played this window is drawn once and then left alone: no timer, no progress, no
            // redraw until something is clicked. Everything on it is dimmed to say so.
            ui.add_space(26.0);
            ui.vertical_centered(|ui| {
                ui.horizontal(|ui| {
                    ui.add_space((ui.available_width() - 110.0).max(0.0) / 2.0);
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 6.0, RED.gamma_multiply(0.6));
                    ui.label(RichText::new("Recording").size(15.0).strong().color(MUT));
                });
                ui.label(RichText::new(format!("since {}", st.since)).size(30.0).strong().color(MUT));
                note(ui, if st.net { "Frame rate performance · Game network stats" } else { "Frame rate performance" });
                ui.add_space(16.0);
                egui::Frame::new().fill(FIELD).stroke(Stroke::new(1.0, LINE)).corner_radius(CornerRadius::same(8)).inner_margin(12.0).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new("This window is paused while you play").size(14.0).strong());
                    note(ui, "Nothing here updates until the recording ends: no timer, no counters, no redrawing. The recorder only checks your stop key and lets PresentMon and Windows do the recording.");
                });
                ui.add_space(10.0);
                ui.label(RichText::new(how_to_stop.as_str()).size(14.0).color(MUT));
                note(ui, match self.choices.seconds() {
                    Some(n) => format!("It stops by itself after {}, or when the game closes. You will hear a sound.", span(n as f64)),
                    None => format!("You will hear a sound when it stops. It also stops after {} minutes, or when the game closes.", config::CAP_S / 60),
                }
                .as_str());
            });
        } else {
            ui.add_space(26.0);
            ui.vertical_centered(|ui| {
                let (dot, title, big) = match st.phase {
                    Phase::Countdown => (AMBER, "Get back into the game", format!("{}", st.seconds.ceil() as u64)),
                    Phase::Starting => (AMBER, "Starting…", String::new()),
                    _ => (MUT, "Finishing…", clock(st.seconds)),
                };
                ui.horizontal(|ui| {
                    ui.add_space((ui.available_width() - 190.0).max(0.0) / 2.0);
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(12.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 6.0, dot);
                    ui.label(RichText::new(title).size(15.0).strong());
                });
                ui.label(RichText::new(big).size(58.0).strong());
                ui.add_space(8.0);
                ui.label(RichText::new(how_to_stop.as_str()).size(14.0));
                note(ui, "You will hear a sound when the recording starts and when it stops.");
            });
        }
        ui.add_space(12.0);
        ui.columns(2, |c| {
            let w = c[0].available_width();
            if secondary(&mut c[0], "Stop now", w).clicked() {
                s.stop();
            }
            if secondary(&mut c[1], "Cancel and delete", w).clicked() {
                s.cancel();
            }
        });
        if !st.command.is_empty() {
            label(ui, "Exactly what is running");
            command_box(ui, &st.command);
            note(ui, "Frames: Intel's PresentMon, unchanged. When each frame started and how long it took.");
            if st.net {
                note(ui, "Network: Windows' own record of the packets Overwatch.exe sends and receives. Their times and sizes, never their contents.");
            }
        }
        None
    }

    fn done(&mut self, ui: &mut egui::Ui) -> Option<View> {
        let View::Done(o, sent) = &self.view else { return None };
        let mut next = None;
        ui.add_space(8.0);
        ui.label(RichText::new(format!("Recorded {}", span(o.recorded_s))).size(22.0).strong());
        note(ui, &format!("{} frames", o.frames));

        // what was played is asked now, when it is known, not before the match
        // It is asked for plainly and cannot be overlooked (Luka, 11 Dec 2026, after the first stranger sent two
        // runs with no mode: the heading had said "optional" and the prompt was grey). Until a mode is chosen every
        // mode is a button on the screen, and the Send button says what is missing; sending without it is still
        // possible, by a small link, so a first try is never refused.
        ui.add_space(6.0);
        ui.label(RichText::new("What did you record?").size(16.0).strong().color(INK));
        note(ui, "Your page is named by it, and runs are compared by it.");
        ui.add_space(2.0);
        // The mode comes first and is chosen from the game's own list: whether there is a map to name depends on
        // it (Luka, 15 Nov 2026). Two fields to a row: four to a row cut a map's name short ("Practice Rang").
        let colour = |f: modes::Family| { let (r, g, b) = f.rgb(); Color32::from_rgb(r, g, b) };
        if modes::find(&self.choices.mode).is_none() {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(5.0, 4.0);
                ui.spacing_mut().button_padding = Vec2::new(7.0, 3.0);
                for m in modes::MODES.iter() {
                    let b = egui::Button::new(RichText::new(m.name).size(13.0).color(colour(m.family))).fill(FIELD).stroke(Stroke::new(1.0, colour(m.family).gamma_multiply(0.55))).corner_radius(CornerRadius::same(7));
                    if ui.add(b).clicked() {
                        self.choices.mode = m.name.to_string();
                    }
                }
            });
        } else {
        ui.columns(2, |c| {
            c[0].label(RichText::new("Mode").size(11.0).color(MUT));
            let chosen = modes::find(&self.choices.mode);
            let shown = match chosen {
                Some(m) => RichText::new(m.name).color(colour(m.family)),
                None => RichText::new("Choose the mode").color(AMBER).strong(),
            };
            let width = c[0].available_width();
            egui::ComboBox::from_id_salt("mode").selected_text(shown).width(width).height(460.0).show_ui(&mut c[0], |ui| {
                ui.spacing_mut().item_spacing.y = 1.0; // tight rows: every mode without scrolling
                ui.spacing_mut().button_padding = Vec2::new(8.0, 3.0);
                ui.selectable_value(&mut self.choices.mode, String::new(), RichText::new("Not said").color(MUT));
                let mut family = None;
                for m in modes::MODES.iter() {
                    if family != Some(m.family) {
                        ui.separator(); // one group for each tab of the game's Play menu
                        family = Some(m.family);
                    }
                    // the chosen row is filled with the highlight colour, where the family's colour would not read
                    let text = if self.choices.mode == m.name { RichText::new(m.name) } else { RichText::new(m.name).color(colour(m.family)) };
                    ui.selectable_value(&mut self.choices.mode, m.name.to_string(), text);
                }
            });

            c[1].label(RichText::new(if modes::has_code(&self.choices.mode) { "Import code" } else { "Map" }).size(11.0).color(MUT));
            if modes::has_map(&self.choices.mode) {
                // One click opens every map of the 5v5 and 6v6 queues at once, in the game's kinds of match; a
                // second click takes one. Or a few letters and Enter: the list opens with the cursor in its
                // search line (Luka, 15 Nov 2026: as easy as it can be made).
                let said = self.choices.map.trim().to_string();
                let no_map = said.is_empty();
                let shown = if no_map { RichText::new("Choose the map").color(AMBER).strong() } else { RichText::new(said) };
                let (width, opened_now) = (c[1].available_width(), !self.map_open);
                let (map, typed) = (&mut self.choices.map, &mut self.map_typed);
                let list = egui::ComboBox::from_id_salt("map").selected_text(shown).width(width).height(660.0).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show_ui(&mut c[1], |ui| map_list(ui, map, typed, opened_now));
                self.map_open = list.inner.is_some();
                if no_map {
                    c[1].painter().rect_stroke(list.response.rect.expand(1.0), CornerRadius::same(6), Stroke::new(1.5, AMBER), egui::StrokeKind::Outside);
                }
                if !self.map_open {
                    self.map_typed.clear();
                }
            } else if modes::has_code(&self.choices.mode) {
                // a custom game is started from an import code; that names it better than a map would
                self.map_open = false;
                c[1].add(egui::TextEdit::singleline(&mut self.choices.code).hint_text("Import code, such as VAXTA").desired_width(f32::INFINITY).char_limit(8));
                self.choices.code = modes::code_shown(&self.choices.code);
            } else {
                self.map_open = false;
                c[1].add_space(5.0);
                c[1].label(RichText::new(if chosen.is_some() { "Asked for 5v5 and 6v6 only" } else { "Choose the mode first" }).size(13.0).color(MUT));
            }
        });
        }
        // Hero and frame limit are no longer asked (Luka, 15 Nov 2026: they confuse more than they add; choices
        // saved with them are still read, the two are dropped). A frame limit set in the game is still read from
        // the game's own settings file.

        let to = send::target(&self.choices.send_to);
        label(ui, "Will be sent if you press Send");
        // a filled green dot for what goes, an empty grey ring for what stays
        let item = |ui: &mut egui::Ui, goes: bool, text: String| {
            ui.horizontal_wrapped(|ui| {
                let (r, _) = ui.allocate_exact_size(Vec2::new(12.0, 16.0), Sense::hover());
                if goes {
                    ui.painter().circle_filled(r.center(), 4.5, GREEN);
                } else {
                    ui.painter().circle_stroke(r.center(), 4.0, Stroke::new(1.5, MUT));
                }
                ui.label(RichText::new(text).size(13.0));
            });
        };
        item(ui, true, format!("Frame timing, packed: {}", size(o.packed_bytes)));
        let card = o.gpu.clone().map(|g| match &o.gpu_driver {
            Some(d) => format!("{} (driver {})", g, d),
            None => g,
        });
        let parts: Vec<String> = [o.cpu.clone(), card, o.memory.clone(), o.display.clone()].into_iter().flatten().collect();
        if !parts.is_empty() {
            item(ui, true, format!("Read from this PC: {}", parts.join(" · ")));
        }
        let net_line = o.net.as_ref().map(|n| format!("Times and sizes of {} of the game's packets", n.datagrams));
        if let Some(line) = &net_line {
            item(ui, true, line.clone());
        }
        if o.game_settings.is_some() {
            item(ui, true, "Your Overwatch graphics settings, to make comparisons fair".into());
        }
        item(ui, true, if modes::has_code(&self.choices.mode) { "What you chose: mode and import code" } else { "What you chose: mode and map" }.into());
        if let Some(why) = &o.net_note {
            ui.label(RichText::new(format!("No network stats: {}", why)).size(13.0).color(AMBER));
        }

        label(ui, "Stays on this PC");
        item(ui, false, format!("The recording itself ({}), kept in {} until you delete it", size(o.recording_bytes), o.folder.display()));
        if o.net.is_some() {
            item(ui, false, "What was in the packets, and the server's address".into());
        }
        item(ui, false, "File names, folders, your Windows user name, the PC's name".into());

        ui.add_space(10.0);
        let state = sent.lock().unwrap();
        match &*state {
            Sent::No | Sent::Failed(_) => {
                if let Sent::Failed(why) = &*state {
                    ui.label(RichText::new(why).size(13.0).color(RED));
                }
                drop(state);
                let no_mode = modes::find(&self.choices.mode).is_none();
                let missing = no_mode || (modes::has_map(&self.choices.mode) && self.choices.map.trim().is_empty());
                let go = if missing {
                    ui.add_sized(Vec2::new(ui.available_width(), 40.0), egui::Button::new(RichText::new(if no_mode { "Choose the mode to send" } else { "Choose the map to send" }).size(15.0).strong().color(MUT)).fill(FIELD).stroke(Stroke::new(1.0, EDGE)).corner_radius(CornerRadius::same(9)));
                    ui.vertical_centered(|ui| ui.add(egui::Button::new(RichText::new("Send without saying what it was").size(12.0).color(MUT).underline()).frame(false)).clicked()).inner
                } else {
                    primary(ui, "Send and open my run page").clicked()
                };
                if go {
                    self.choices.save();
                    session::save_scene(&o.folder, &self.choices);
                    *sent.lock().unwrap() = Sent::Sending;
                    let (sent, ctx, o, c, update) = (sent.clone(), ui.ctx().clone(), o.clone(), self.choices.clone(), self.update.clone());
                    std::thread::spawn(move || {
                        let code = c.code_said();
                        let label = [c.map_said(), code.as_str(), c.mode.as_str()].iter().filter(|s| !s.trim().is_empty()).cloned().collect::<Vec<_>>().join(", ");
                        let data = std::fs::read(&o.packed).map_err(|e| format!("The packed file could not be read: {}", e));
                        let result = match (send::target(&c.send_to), data) {
                            (Err(why), _) | (_, Err(why)) => Err(why),
                            (Ok(send::Target::ThisPc), Ok(data)) => send::send_local(&data, &o.packed.display().to_string(), &label, c.map_said(), &c.mode, "", o.net.is_some()).map(|url| (url.clone(), url)),
                            (Ok(send::Target::Server(host)), Ok(data)) => {
                                let (resolution, refresh_hz) = send::screen(o.display.as_deref());
                                let info = serde_json::json!({
                                    "declared": {"map": c.map_said(), "mode": c.mode.trim(), "code": code},
                                    "read": {"cpu": o.cpu, "gpu": o.gpu, "gpu_driver": o.gpu_driver, "memory": o.memory, "resolution": resolution, "refresh_hz": refresh_hz},
                                    "captured_at": o.captured_at,
                                    "game_settings": o.game_settings,
                                });
                                let net = if o.net.is_some() { send::network_block(&o.packed, &data) } else { None };
                                send::send_server(&host, &data, &info, net.as_deref()).map(|kept| {
                                    // the server's answer names the current recorder: no question of its own is needed for it
                                    if let Some(c) = kept.current.clone().filter(|c| c.is_newer()) {
                                        *update.lock().unwrap() = Update::Newer(c);
                                    }
                                    session::save_sent(&o.folder, &kept.page, &kept.delete_key);
                                    // the delete key rides after the "#": the browser keeps it, no server ever sees it
                                    (format!("{}#k={}", kept.page, kept.delete_key), kept.page)
                                })
                            }
                        };
                        *sent.lock().unwrap() = match result {
                            Ok((open, shown)) => {
                                platform::open_url(&open);
                                Sent::Opened(shown)
                            }
                            Err(why) => Sent::Failed(why),
                        };
                        ctx.request_repaint();
                    });
                }
                if secondary(ui, "Keep it on this PC", ui.available_width()).clicked() {
                    self.choices.save();
                    session::save_scene(&o.folder, &self.choices);
                    next = Some(View::Setup);
                }
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Send to").size(11.0).color(MUT));
                    ui.add(egui::TextEdit::singleline(&mut self.choices.send_to).hint_text("fpstick.com").desired_width(f32::INFINITY).char_limit(120));
                });
                match &to {
                    Ok(send::Target::ThisPc) => ui.vertical_centered(|ui| note(ui, "Nothing has left this PC yet. Send goes to the run-page program on this same PC and no further.")),
                    Ok(t @ send::Target::Server(_)) if t.plain() => ui.vertical_centered(|ui| note(ui, &format!("Nothing has left this PC yet. Send goes to the run-page server at {}, a server on your own network, over plain http.", shown(t)))),
                    Ok(t) => ui.vertical_centered(|ui| note(ui, &format!("Nothing has left this PC yet. Send goes to {} over an encrypted connection.", shown(t)))),
                    Err(why) => ui.vertical_centered(|ui| {
                        ui.label(RichText::new(why).size(12.0).color(AMBER));
                    }),
                };
            }
            Sent::Sending => {
                ui.vertical_centered(|ui| {
                    ui.spinner();
                    note(ui, "Sending and working out the run…");
                });
            }
            Sent::Opened(url) => {
                ui.label(RichText::new("Sent. Your run page is open in the browser.").size(14.0).color(GREEN));
                ui.hyperlink(url);
                drop(state);
                Self::newer_notice(&self.update, ui);
                if secondary(ui, "Record another", ui.available_width()).clicked() {
                    next = Some(View::Setup);
                }
                if secondary(ui, "Your runs", ui.available_width()).clicked() {
                    next = Some(View::Runs(session::kept_runs(&platform::recordings_dir())));
                }
            }
        }
        next
    }
}

/// The list of earlier runs: every recording kept on this PC, newest first, each with the way back to its run page.
/// Nothing is asked of any server to draw it: it is read from the recordings' own folders.
fn runs_list(ui: &mut egui::Ui, runs: &[session::Kept]) -> Option<View> {
    ui.add_space(4.0);
    let sent = runs.iter().filter(|r| r.sent.is_some()).count();
    note(ui, &match runs.len() {
        0 => "No recordings on this PC yet. Each one you make is listed here, with the way back to its run page.".to_string(),
        n => format!("{} recorded on this PC, {} of them sent. Newest first.", n, sent),
    });
    ui.add_space(4.0);
    for r in runs {
        egui::Frame::new().fill(FIELD).stroke(Stroke::new(1.0, LINE)).corner_radius(CornerRadius::same(8)).inner_margin(egui::Margin::symmetric(12, 9)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.horizontal(|ui| {
                ui.label(RichText::new(session::when_shown(&r.captured_at)).size(14.0).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if r.recorded_s > 0.0 {
                        ui.label(RichText::new(span(r.recorded_s)).size(12.0).color(MUT));
                    }
                });
            });
            // what was played, as it was said after the match: the mode in the game's colour, then the map or the code
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                let place = if !r.map.is_empty() { r.map.clone() } else if !r.code.is_empty() { format!("Code {}", r.code) } else { String::new() };
                match (modes::find(&r.mode), r.mode.is_empty()) {
                    (Some(m), _) => { let (red, g, b) = m.family.rgb(); ui.label(RichText::new(m.name).size(13.0).color(Color32::from_rgb(red, g, b))); }
                    (None, false) => { ui.label(RichText::new(&r.mode).size(13.0)); }
                    (None, true) if place.is_empty() => { ui.label(RichText::new("Mode and map not said").size(13.0).color(MUT)); }
                    (None, true) => {}
                }
                if !place.is_empty() {
                    ui.label(RichText::new(place).size(13.0));
                }
            });
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                match (&r.sent, r.page_with_key()) {
                    (Some((page, _)), Some(open)) => {
                        if ui.add(egui::Button::new(RichText::new("Open run page").size(13.0).strong().color(ON_AMBER)).fill(AMBER).stroke(Stroke::NONE).corner_radius(CornerRadius::same(7))).clicked() {
                            platform::open_url(&open);
                        }
                        // the address without the key: this is the one to give to someone else
                        if ui.add(egui::Button::new(RichText::new("Copy link").size(13.0)).fill(Color32::TRANSPARENT).stroke(Stroke::new(1.0, EDGE)).corner_radius(CornerRadius::same(7))).on_hover_text("The page's address, to give to someone else. It does not let them delete the run.").clicked() {
                            ui.ctx().copy_text(page.clone());
                        }
                    }
                    _ => {
                        ui.label(RichText::new("Kept on this PC, not sent").size(13.0).color(MUT));
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.link(RichText::new("Folder").size(12.0).color(MUT)).on_hover_text(r.folder.display().to_string()).clicked() {
                        platform::open_url(&r.folder.display().to_string());
                    }
                });
            });
        });
    }
    if !runs.is_empty() {
        ui.add_space(4.0);
        note(ui, "Open run page also brings the Delete button back in your browser. Deleting a recording's folder takes it off this list, not off the site.");
    }
    None
}

/// One of the window's tabs: its name, a count beside it if it has one, and a line under it when it is the open one.
/// True when it was clicked.
fn tab(ui: &mut egui::Ui, text: &str, count: Option<usize>, open: bool) -> bool {
    let name = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(16.0), INK);
    let number = count.map(|n| ui.painter().layout_no_wrap(n.to_string(), egui::FontId::proportional(11.5), INK));
    let pill = number.as_ref().map(|g| Vec2::new(g.size().x + 12.0, 18.0));
    let width = name.size().x + pill.map(|p| p.x + 7.0).unwrap_or(0.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 36.0), Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    let ink = if open || resp.hovered() { INK } else { MUT };
    let p = ui.painter();
    p.galley_with_override_text_color(egui::pos2(rect.left(), rect.center().y - name.size().y / 2.0 - 1.0), name.clone(), ink);
    if let (Some(g), Some(size)) = (number, pill) {
        let r = egui::Rect::from_min_size(egui::pos2(rect.left() + name.size().x + 7.0, rect.center().y - size.y / 2.0 - 1.0), size);
        p.rect_filled(r, CornerRadius::same(9), if open { AMBER } else { LINE });
        p.galley_with_override_text_color(egui::pos2(r.center().x - g.size().x / 2.0, r.center().y - g.size().y / 2.0), g.clone(), if open { ON_AMBER } else { ink });
    }
    if open {
        p.hline(rect.left()..=rect.right(), rect.bottom() - 1.5, Stroke::new(3.0, AMBER));
    }
    resp.clicked()
}

fn command_box(ui: &mut egui::Ui, command: &str) {
    egui::Frame::new().fill(FIELD).stroke(Stroke::new(1.0, LINE)).corner_radius(CornerRadius::same(8)).inner_margin(10.0).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.add(egui::Label::new(RichText::new(command).monospace().size(11.0)).wrap().selectable(true));
    });
    if ui.small_button("Copy").clicked() {
        ui.ctx().copy_text(command.to_string());
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        if self.spin {
            ui.ctx().request_repaint();
        }
        if self.go {
            self.go = false;
            let ctx = ui.ctx().clone();
            self.record(&ctx);
        }
        egui::CentralPanel::default().frame(egui::Frame::new().fill(BG).inner_margin(16.0)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("FPStick Recorder").size(15.0).strong());
                egui::Frame::new().stroke(Stroke::new(1.0, EDGE)).corner_radius(CornerRadius::same(4)).inner_margin(egui::Margin::symmetric(6, 1)).show(ui, |ui| ui.label(RichText::new("Beta").size(11.0).color(MUT)));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(match &self.view {
                        View::Setup | View::Runs(_) => "",
                        View::Running(_) => "recording",
                        View::Done(..) => "finished",
                        View::Failed(_) => "stopped",
                    }).size(13.0).color(MUT));
                });
            });
            // The window's two places, as two tabs: Record, and Your runs (Luka, 16 Nov 2026: a link in the corner
            // read as flavour text). They are offered only where leaving loses nothing: not while recording, and not
            // on the finished screen, whose recording is not yet sent or kept.
            let line_y = if matches!(self.view, View::Setup | View::Runs(_) | View::Failed(_)) {
                let on_runs = matches!(self.view, View::Runs(_));
                let (mut to_record, mut to_runs) = (false, false);
                ui.add_space(4.0);
                let row = ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 22.0;
                    to_record = tab(ui, "Record", None, !on_runs) && on_runs;
                    to_runs = tab(ui, "Your runs", Some(self.kept), on_runs) && !on_runs;
                });
                if to_record {
                    self.view = View::Setup;
                }
                if to_runs {
                    let runs = session::kept_runs(&platform::recordings_dir());
                    self.kept = runs.len();
                    self.view = View::Runs(runs);
                }
                row.response.rect.bottom()
            } else {
                ui.add_space(6.0);
                ui.cursor().top()
            };
            let across = ui.max_rect();
            ui.painter().hline(across.left()..=across.right(), line_y - 0.5, Stroke::new(1.0, LINE));
            ui.add_space(6.0);
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let next = match &self.view {
                    View::Setup => {
                        self.setup(ui);
                        None
                    }
                    View::Running(_) => self.running(ui),
                    View::Done(..) => self.done(ui),
                    View::Runs(runs) => runs_list(ui, runs),
                    View::Failed(why) => {
                        ui.add_space(20.0);
                        ui.label(RichText::new("Nothing was recorded").size(20.0).strong());
                        ui.label(RichText::new(why.as_str()).size(14.0));
                        ui.add_space(10.0);
                        if primary(ui, "Back").clicked() { Some(View::Setup) } else { None }
                    }
                };
                if let Some(v) = next {
                    self.view = v;
                    // a recording may just have been made or sent: count again what is kept
                    self.kept = session::kept_runs(&platform::recordings_dir()).len();
                }
            });
        });
    }
}
