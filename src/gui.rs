//! The window. Only draws and reacts to clicks; all real work happens in
//! `worker` on a background thread and comes back as `Event`s.
//!
//! The window is borderless (we draw our own title bar) but always opaque:
//! transparent windows are what cause black screens with OpenGL on Windows 10.

use crate::config::{self, AppDef};
use crate::engine::{self, Ctx, Event, Level, Phase, SearchHit};
use crate::portable;
use crate::tray;
use crate::updater;
use crate::worker::{self, Job};
use egui::{
    Align, Color32, CornerRadius, CursorIcon, Frame, Id, Layout, Margin, Pos2, Rect, ResizeDirection, RichText, Sense,
    Stroke, StrokeKind, Vec2, ViewportCommand,
};
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Instant;

// Palette: neutral near-black surfaces, one indigo accent, soft status colours.
const BG: Color32 = Color32::from_rgb(15, 16, 19);
const TITLE_BG: Color32 = Color32::from_rgb(12, 13, 15);
const SURFACE: Color32 = Color32::from_rgb(22, 23, 27);
const RAISED: Color32 = Color32::from_rgb(28, 29, 34);
const BORDER: Color32 = Color32::from_rgb(38, 40, 46);
const TEXT: Color32 = Color32::from_rgb(232, 233, 237);
const SOFT: Color32 = Color32::from_rgb(190, 193, 200);
const DIM: Color32 = Color32::from_rgb(135, 139, 150);
const FAINT: Color32 = Color32::from_rgb(92, 96, 106);
const ACCENT: Color32 = Color32::from_rgb(99, 102, 241);
const ACCENT_SOFT: Color32 = Color32::from_rgb(165, 168, 255);
const GREEN: Color32 = Color32::from_rgb(52, 211, 153);
const YELLOW: Color32 = Color32::from_rgb(251, 191, 36);
const RED: Color32 = Color32::from_rgb(248, 113, 113);
const CLOSE_RED: Color32 = Color32::from_rgb(196, 43, 28);
const BLUE: Color32 = Color32::from_rgb(96, 165, 250);
const LOG_LIMIT: usize = 5000;
const DEFAULT_DIR: &str = r"D:\My Software Collection";
const TITLE_H: f32 = 34.0;
const EDGE: f32 = 6.0;

#[derive(Serialize, Deserialize)]
struct Settings {
    dir: Option<String>,
    force: bool,
    #[serde(default)]
    log_open: bool,
    /// Closing the window keeps Personal Installer running in the tray.
    #[serde(default = "yes")]
    tray: bool,
    /// Check for updates in the background and notify.
    #[serde(default = "yes")]
    auto_check: bool,
    /// Install new versions of Personal Installer without a click.
    #[serde(default = "yes")]
    auto_update: bool,
    /// Where the OBS Mic Filter folder is, if chosen by hand.
    #[serde(default)]
    mic_dir: Option<String>,
    /// Where your portable apps live.
    #[serde(default)]
    portable_dir: Option<String>,
    /// Apps you unticked (kept unticked next time). IDM, qBittorrent and the two PowerToys apps start unticked.
    #[serde(default = "default_unticked")]
    unticked: Vec<String>,
}

fn default_unticked() -> Vec<String> {
    ["Tonec.InternetDownloadManager", "qBittorrent.qBittorrent", "Microsoft.PowerToys", "lin-ycv.EverythingPowerToys"].map(String::from).to_vec()
}

fn yes() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Settings { dir: None, force: false, log_open: false, tray: true, auto_check: true, auto_update: true, mic_dir: None, portable_dir: None, unticked: default_unticked() }
    }
}

#[derive(Default, Clone)]
struct Row {
    selected: bool,
    /// None = not checked yet, Some(None) = not installed.
    installed: Option<Option<String>>,
    local_file: Option<String>,
    local_ver: Option<String>,
    latest: Option<String>,
    phase: Option<Phase>,
    progress: Option<f32>,
    icon: Option<egui::TextureHandle>,
    /// Live download text ("12.3 / 40.0 MB") and speed in MB/s.
    detail: String,
    speed: f32,
    details: Option<Box<engine::AppDetails>>,
    details_loading: bool,
}

impl Row {
    fn new() -> Self {
        Row { selected: true, ..Default::default() }
    }
    fn not_installed(&self) -> bool {
        matches!(self.installed, Some(None))
    }
    fn installer_outdated(&self, app: &AppDef) -> bool {
        !app.store
            && self.latest.as_deref().is_some_and(|l| self.local_ver.as_deref().is_none_or(|v| engine::compare_versions(v, l) < 0))
    }
    fn app_outdated(&self) -> bool {
        match (&self.installed, &self.latest) {
            (Some(Some(v)), Some(l)) => v != "installed" && engine::compare_versions(v, l) < 0,
            _ => false,
        }
    }
    fn has_update(&self, app: &AppDef) -> bool {
        self.installer_outdated(app) || self.app_outdated()
    }
}

#[derive(Default, PartialEq, Clone, Copy)]
enum View {
    #[default]
    MyApps,
    Browse,
    Portable,
    Mic,
}

#[derive(Default)]
struct SearchState {
    /// Website icons for Browse cards, by lowercase winget Id.
    icons: std::collections::HashMap<String, egui::TextureHandle>,
    icons_requested: bool,
    category: usize,
    /// Apps picked on the Browse page: (name, id, store).
    picked: Vec<(String, String, bool)>,
    query: String,
    /// When the query last changed (for the typing pause before searching).
    edited_at: Option<f64>,
    pending: Option<String>,
    shown_for: String,
    hits: Vec<SearchHit>,
}

pub struct VibeApp {
    dir: PathBuf,
    apps: Vec<AppDef>,
    rows: Vec<Row>,
    log: Vec<(Level, String, String)>,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    log_file: Arc<Mutex<Option<File>>>,
    cancel: Arc<AtomicBool>,
    busy: Option<&'static str>,
    overall: Option<(usize, usize, String)>,
    last_check: Option<Instant>,
    force: bool,
    admin: bool,
    arch: String,
    winget: Option<Option<String>>,
    show_tips: bool,
    log_open: bool,
    search: SearchState,
    view: View,
    confirm_remove: Option<usize>,
    egui: egui::Context,
    sized: bool,
    /// Detail panel for this row.
    info: Option<usize>,
    show_settings: bool,
    portable_dir: PathBuf,
    portable_checked: bool,
    /// Icon textures for portable apps: (icon_rev, texture).
    portable_tex: Vec<Option<(u32, egui::TextureHandle)>>,
    unticked: Vec<String>,
    /// OBS mic filter: status, toolkit folder (None = not looked yet), chosen folder.
    mic: Option<engine::MicStatus>,
    mic_kit: Option<Option<PathBuf>>,
    mic_dir: Option<PathBuf>,
    confirm_mic_remove: bool,
    tray_mode: bool,
    auto_check: bool,
    auto_update: bool,
    autostart: bool,
    start_hidden: bool,
    /// Last self-update message written to the log (so it's logged once).
    upd_logged: String,
    told_tray: bool,
}

impl VibeApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        setup_style(&cc.egui_ctx);
        let settings: Settings = cc.storage.and_then(|s| eframe::get_value(s, "settings")).unwrap_or_default();
        // `--dir <folder>` on the command line overrides the saved folder.
        let mut args = std::env::args().skip_while(|a| a != "--dir").skip(1);
        let dir = args
            .next()
            .or(settings.dir)
            .map(PathBuf::from)
            .filter(|d| d.is_dir())
            // Portable: an exe sitting in a folder with apps.json manages that folder.
            .or_else(|| std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)).filter(|d| config::path(d).is_file()))
            .or_else(|| Some(PathBuf::from(DEFAULT_DIR)).filter(|d| d.is_dir()))
            .or_else(|| std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)))
            .unwrap_or_else(|| PathBuf::from("."));
        let (tx, rx) = channel();
        let mut app = VibeApp {
            dir: PathBuf::new(),
            apps: vec![],
            rows: vec![],
            log: vec![],
            tx,
            rx,
            log_file: Arc::new(Mutex::new(None)),
            cancel: Arc::new(AtomicBool::new(false)),
            busy: None,
            overall: None,
            last_check: None,
            force: settings.force,
            admin: crate::is_admin(),
            arch: crate::os_arch(),
            winget: None,
            show_tips: false,
            log_open: settings.log_open,
            search: SearchState::default(),
            view: View::MyApps,
            confirm_remove: None,
            egui: cc.egui_ctx.clone(),
            sized: false,
            info: None,
            show_settings: false,
            mic: None,
            mic_kit: None,
            mic_dir: settings.mic_dir.map(PathBuf::from),
            portable_dir: settings.portable_dir.map(PathBuf::from).filter(|d| d.is_dir()).unwrap_or_else(portable::default_dir),
            portable_checked: false,
            portable_tex: vec![],
            unticked: settings.unticked,
            confirm_mic_remove: false,
            tray_mode: settings.tray,
            auto_check: settings.auto_check,
            auto_update: settings.auto_update,
            autostart: tray::autostart(),
            start_hidden: std::env::args().any(|a| a == "--tray"),
            upd_logged: String::new(),
            told_tray: false,
        };
        tray::set_auto(settings.auto_check);
        updater::set_auto(settings.auto_update);
        app.set_dir(dir);
        if !app.admin {
            app.push_log(Level::Warn, "Not running as administrator: installs may fail. Click \"Not admin\" to restart as admin.");
        }
        app
    }

    /// Switches to a folder: opens its log file, loads its apps.json, refreshes.
    fn set_dir(&mut self, dir: PathBuf) {
        self.dir = dir;
        let f = OpenOptions::new().create(true).append(true).open(self.dir.join("Update-And-Install.log")).ok();
        *self.log_file.lock().unwrap() = f;
        self.reload_apps();
    }

    fn reload_apps(&mut self) {
        let (apps, msg) = config::load(&self.dir);
        self.rows = apps
            .iter()
            .map(|a| {
                let mut r = Row::new();
                r.selected = !self.unticked.iter().any(|u| u.eq_ignore_ascii_case(&a.id));
                if let Some(px) = engine::cached_icon(a) {
                    let img = egui::ColorImage::from_rgba_unmultiplied([32, 32], &px);
                    r.icon = Some(self.egui.load_texture(format!("icon-{}", a.id), img, egui::TextureOptions::LINEAR));
                }
                r
            })
            .collect();
        self.apps = apps;
        self.info = None;
        tray::set_apps(&self.apps);
        self.push_log(Level::Info, format!("Folder: {} ({} apps)", self.dir.display(), self.apps.len()));
        match msg {
            Some(Ok(m)) => self.push_log(Level::Info, m),
            Some(Err(m)) => self.push_log(Level::Err, m),
            None => {}
        }
        if self.apps.is_empty() {
            self.view = View::Browse;
        }
        self.start(Job::Refresh(None));
    }

    fn save_apps(&mut self) {
        tray::set_apps(&self.apps);
        if let Err(e) = config::save(&self.dir, &self.apps) {
            self.push_log(Level::Err, format!("Could not save apps.json: {e}"));
        }
    }

    fn remove_app(&mut self, i: usize) {
        if self.busy.is_some() || i >= self.apps.len() {
            return;
        }
        let app = self.apps.remove(i);
        self.rows.remove(i);
        self.info = None;
        self.save_apps();
        self.push_log(Level::Info, format!("Removed {} from your list (it was not uninstalled).", app.name));
    }

    fn push_log(&mut self, lvl: Level, msg: impl Into<String>) {
        let msg = msg.into();
        engine::write_log_file(&self.log_file, &msg);
        self.log.push((lvl, chrono::Local::now().format("%H:%M:%S").to_string(), msg));
    }

    fn ctx(&self) -> Ctx {
        Ctx {
            dir: self.dir.clone(),
            arch: self.arch.clone(),
            tx: self.tx.clone(),
            log_file: self.log_file.clone(),
            egui: self.egui.clone(),
            cancel: self.cancel.clone(),
        }
    }

    fn start(&mut self, job: Job) {
        // The app is about to restart into its new version.
        if self.busy.is_some() || updater::installing() {
            return;
        }
        self.busy = Some(job.title());
        self.cancel.store(false, Ordering::Relaxed);
        for r in &mut self.rows {
            r.phase = None;
            r.progress = None;
        }
        if !matches!(job, Job::Refresh(_)) {
            self.push_log(Level::Head, format!("=== {} ===", job.title()));
        }
        worker::spawn(job, self.apps.clone(), self.ctx());
    }

    fn selected(&self) -> Vec<usize> {
        (0..self.rows.len()).filter(|&i| self.rows[i].selected).collect()
    }

    fn handle(&mut self, ev: Event) {
        // Indices can go stale if an app was removed; ignore those events.
        let n = self.rows.len();
        match ev {
            Event::Log(l, t, m) => {
                self.log.push((l, t, m));
                if self.log.len() > LOG_LIMIT {
                    self.log.drain(..self.log.len() - LOG_LIMIT);
                }
            }
            Event::Installed(i, v) if i < n => self.rows[i].installed = Some(v),
            Event::Local(i, f, v) if i < n => {
                self.rows[i].local_file = f;
                self.rows[i].local_ver = v;
            }
            Event::Latest(i, v) if i < n => self.rows[i].latest = v,
            Event::Phase(i, p) if i < n => self.rows[i].phase = if p == Phase::Idle { None } else { Some(p) },
            Event::Progress(i, p) if i < n => self.rows[i].progress = p,
            Event::Overall(d, t, l) => self.overall = Some((d, t, l)),
            Event::Winget(v) => self.winget = Some(v),
            Event::MicStatus(s) => self.mic = Some(s),
            Event::Detail(i, d, sp) if i < n => {
                self.rows[i].detail = d;
                self.rows[i].speed = sp;
            }
            Event::Details(i, d) if i < n => {
                self.rows[i].details = Some(d);
                self.rows[i].details_loading = false;
            }
            Event::WebIcon(id, px) => {
                let img = egui::ColorImage::from_rgba_unmultiplied([32, 32], &px);
                let t = self.egui.load_texture(format!("web-{id}"), img, egui::TextureOptions::LINEAR);
                self.search.icons.insert(id.to_ascii_lowercase(), t);
            }
            Event::Icon(i, px) if i < n => {
                let img = egui::ColorImage::from_rgba_unmultiplied([32, 32], &px);
                let name = format!("icon-{}", self.apps[i].id);
                self.rows[i].icon = Some(self.egui.load_texture(name, img, egui::TextureOptions::LINEAR));
            }
            Event::Search(q, hits) => {
                if self.search.pending.as_deref() == Some(q.as_str()) {
                    self.search.pending = None;
                }
                if q == self.search.query.trim() {
                    self.search.hits = hits;
                    self.search.shown_for = q;
                }
            }
            Event::Finished => {
                self.busy = None;
                self.overall = None;
                self.last_check = Some(Instant::now());
                for r in &mut self.rows {
                    if matches!(r.phase, Some(Phase::Queued | Phase::Checking | Phase::Downloading | Phase::Installing)) {
                        r.phase = None;
                    }
                    r.progress = None;
                    r.detail.clear();
                    r.speed = 0.0;
                    if matches!(r.phase, Some(Phase::Copying)) {
                        r.phase = None;
                    }
                }
                // Versions may have changed: reload details next time.
                if let Some(i) = self.info {
                    if let Some(r) = self.rows.get_mut(i) {
                        r.details = None;
                    }
                }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------ title bar

    fn title_bar(&mut self, ui: &mut egui::Ui) {
        let rect = ui.max_rect();
        let maximized = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));

        // The whole bar drags the window; widgets drawn on top take their own clicks.
        let bar = ui.interact(rect, Id::unique("title_drag"), Sense::click_and_drag());
        if bar.drag_started_by(egui::PointerButton::Primary) {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if bar.double_clicked() {
            ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!maximized));
        }

        ui.horizontal_centered(|ui| {
            ui.add_space(12.0);
            logo(ui);
            ui.add_space(4.0);
            ui.label(RichText::new("Personal Installer").size(14.5).strong().color(TEXT));
            ui.add_space(6.0);
            let folder = self.dir.display().to_string();
            let idle = self.busy.is_none();
            if ui
                .add_enabled(idle, ghost_small(&shorten(&folder, 40)))
                .on_hover_text(format!("{folder}\nClick to choose another installers folder"))
                .clicked()
            {
                if let Some(d) = rfd::FileDialog::new().set_directory(&self.dir).pick_folder() {
                    self.set_dir(d);
                }
            }

            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                if window_button(ui, WinBtn::Close).clicked() {
                    ui.ctx().send_viewport_cmd(ViewportCommand::Close);
                }
                let mx = if maximized { WinBtn::Restore } else { WinBtn::Maximize };
                if window_button(ui, mx).clicked() {
                    ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!maximized));
                }
                if window_button(ui, WinBtn::Minimize).clicked() {
                    ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true));
                }
                ui.add_space(8.0);
                ui.spacing_mut().item_spacing.x = 2.0;
                if icon_button(ui, "⚙", "Settings, tray and offline pack").clicked() {
                    self.show_settings = !self.show_settings;
                }
                if icon_button(ui, "?", "After-install tips").clicked() {
                    self.show_tips = !self.show_tips;
                }
                if icon_button(ui, "↗", "Open the installers folder").clicked() {
                    open(&self.dir);
                }
                ui.add_space(6.0);
                self.update_pill(ui);
                if !self.admin {
                    let b = egui::Button::new(RichText::new("Not admin").size(11.5).color(YELLOW))
                        .fill(YELLOW.gamma_multiply(0.14))
                        .corner_radius(CornerRadius::same(9));
                    if ui
                        .add(b)
                        .on_hover_text("Installs need administrator rights. Click to restart as administrator.")
                        .clicked()
                        && crate::relaunch_elevated()
                    {
                        self.tray_mode = false;
                        ui.ctx().send_viewport_cmd(ViewportCommand::Close);
                    }
                }
                if let Some(None) = self.winget {
                    ui.label(RichText::new("winget missing").size(11.5).color(RED));
                }
            });
        });
    }

    // ------------------------------------------------------------ header

    /// Stats on the left, actions on the right, all in one row.
    /// One row: tabs on the left, the actions for My apps on the right.
    fn list_header(&mut self, ui: &mut egui::Ui) {
        let idle = self.busy.is_none();
        let can = idle && self.rows.iter().any(|r| r.selected);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let mine = format!("My apps  {}", self.rows.len());
            if tab(ui, &mine, self.view == View::MyApps).clicked() {
                self.view = View::MyApps;
            }
            if tab(ui, "Browse apps", self.view == View::Browse).clicked() {
                self.view = View::Browse;
            }
            if tab(ui, "Portable apps", self.view == View::Portable).clicked() {
                self.view = View::Portable;
            }
            if tab(ui, "Mic filter", self.view == View::Mic).clicked() {
                self.view = View::Mic;
                self.refresh_mic();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if self.view != View::MyApps || self.apps.is_empty() {
                    if let Some(t) = self.progress_text() {
                        ui.label(RichText::new(t).size(12.0).color(SOFT));
                    }
                    return;
                }
                let checked = match self.last_check {
                    None => "Not checked yet".to_string(),
                    Some(t) => {
                        let m = t.elapsed().as_secs() / 60;
                        if m == 0 { "Checked just now".into() } else if m < 60 { format!("Checked {m} min ago") } else { format!("Checked {} h ago", m / 60) }
                    }
                };
                if ui.add_enabled(idle, secondary("↻").min_size(Vec2::new(32.0, 30.0))).on_hover_text(format!("Check versions again\n{checked}")).clicked() {
                    self.start(Job::Refresh(None));
                }
                if ui.add_enabled(can, secondary("Install")).on_hover_text("Install the selected apps that are not installed yet.").clicked() {
                    self.start(Job::Install(self.selected(), self.force));
                }
                if ui.add_enabled(can, secondary("Update")).on_hover_text("Download the newest installers into the folder. Installs nothing.").clicked() {
                    self.start(Job::Update(self.selected()));
                }
                if self.busy.is_some() {
                    let stopping = self.cancel.load(Ordering::Relaxed);
                    let b = egui::Button::new(RichText::new(if stopping { "Stopping…" } else { "Stop" }).color(RED))
                        .fill(RED.gamma_multiply(0.14))
                        .min_size(Vec2::new(116.0, 30.0));
                    if ui.add_enabled(!stopping, b).on_hover_text("Stops after the current app finishes.").clicked() {
                        self.cancel.store(true, Ordering::Relaxed);
                    }
                } else {
                    let primary = egui::Button::new(RichText::new("Update + Install").color(Color32::WHITE)).fill(ACCENT).min_size(Vec2::new(116.0, 30.0));
                    if ui.add_enabled(can, primary).on_hover_text("Download newer installers, then install the selected apps that are missing.").clicked() {
                        self.start(Job::UpdateInstall(self.selected(), self.force));
                    }
                }
                ui.add_space(2.0);
                ui.add_enabled(idle, egui::Checkbox::new(&mut self.force, RichText::new("Force").size(12.0).color(DIM)))
                    .on_hover_text("Reinstall apps even if they are already installed.");
            });
        });
    }

    /// "3/8 done · 2 downloading · 4.1 MB/s" while a job runs.
    fn progress_text(&self) -> Option<String> {
        let ((d, t, l), Some(_)) = (self.overall.as_ref()?, self.busy) else { return None };
        let active: Vec<&Row> = self.rows.iter().filter(|r| r.speed > 0.0).collect();
        Some(if active.is_empty() {
            format!("{}/{} · {l}", (*d).min(*t), t)
        } else {
            let total: f32 = active.iter().map(|r| r.speed).sum();
            format!("{}/{} done · {} downloading · {total:.1} MB/s", (*d).min(*t), t, active.len())
        })
    }

    /// Select all + quick picks on the left, live progress on the right.
    fn select_row(&mut self, ui: &mut egui::Ui) {
        let idle = self.busy.is_none();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.add_space(2.0);
            let mut all = !self.rows.is_empty() && self.rows.iter().all(|r| r.selected);
            if round_check(ui, &mut all, idle).on_hover_text("Select all").changed() {
                self.rows.iter_mut().for_each(|r| r.selected = all);
            }
            ui.add_space(8.0);
            let n_sel = self.rows.iter().filter(|r| r.selected).count();
            ui.label(RichText::new(format!("{n_sel} selected")).size(12.0).color(DIM));
            ui.add_space(10.0);
            if idle {
                let mut pick: Option<fn(&Row, &AppDef) -> bool> = None;
                if ui.add(ghost_small("All")).clicked() {
                    pick = Some(|_, _| true);
                }
                if ui.add(ghost_small("None")).clicked() {
                    pick = Some(|_, _| false);
                }
                if ui.add(ghost_small("Missing")).clicked() {
                    pick = Some(|r, _| r.not_installed());
                }
                if ui.add(ghost_small("Updates")).clicked() {
                    pick = Some(|r, a| r.has_update(a));
                }
                if let Some(f) = pick {
                    for (r, a) in self.rows.iter_mut().zip(&self.apps) {
                        r.selected = f(r, a);
                    }
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if let Some(t) = self.progress_text() {
                    ui.label(RichText::new(t).size(12.0).color(SOFT));
                } else {
                    let updates = self.rows.iter().zip(&self.apps).filter(|(r, a)| r.has_update(a)).count();
                    let missing = self.rows.iter().filter(|r| r.not_installed()).count();
                    let mut parts = vec![];
                    if updates > 0 {
                        parts.push(format!("{updates} update{}", if updates == 1 { "" } else { "s" }));
                    }
                    if missing > 0 {
                        parts.push(format!("{missing} not installed"));
                    }
                    if !parts.is_empty() {
                        ui.label(RichText::new(parts.join(" · ")).size(12.0).color(FAINT));
                    }
                }
            });
        });
    }

    // ------------------------------------------------------------ table

    /// My apps as cards, as many per row as fit (3 at the normal size).
    fn app_grid(&mut self, ui: &mut egui::Ui) {
        let idle = self.busy.is_none();
        let open_info = self.info;
        let mut remove = None;
        let mut clicked_info = None;
        let apps = &self.apps;
        let rows = &mut self.rows;
        egui::ScrollArea::vertical().id_salt("apps_grid").auto_shrink(false).show(ui, |ui| {
            let gap = 8.0;
            let cols = ((ui.available_width() + gap) / 236.0).floor().max(1.0) as usize;
            let card_w = ((ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32).floor();
            for (k, chunk) in apps.chunks(cols).enumerate() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (off, app) in chunk.iter().enumerate() {
                        let i = k * cols + off;
                        match my_app_card(ui, card_w, i, app, &mut rows[i], idle, open_info == Some(i)) {
                            CardAct::Info => clicked_info = Some(i),
                            CardAct::Remove => remove = Some(i),
                            CardAct::None => {}
                        }
                    }
                });
                ui.add_space(4.0);
            }
        });
        if remove.is_some() {
            self.confirm_remove = remove;
        }
        if let Some(i) = clicked_info {
            self.open_info(i);
        }
    }

    // ------------------------------------------------------------ browse

    /// Store-like page: search all of winget, or pick from categories. Pick
    /// several, then add them (or add and install) in one click. No files to edit.
    fn browse_page(&mut self, ui: &mut egui::Ui) {
        if !self.search.icons_requested {
            self.search.icons_requested = true;
            let list = config::CATALOG
                .iter()
                .filter(|c| !c.4.is_empty())
                .map(|c| (c.1.to_string(), c.4.to_string()))
                .collect();
            worker::web_icons(list, self.ctx());
        }
        // Search after a short pause in typing, so each keystroke doesn't run winget.
        let now = ui.ctx().input(|i| i.time);
        let q = self.search.query.trim().to_string();
        if let Some(t) = self.search.edited_at {
            if now - t > 0.45 {
                self.search.edited_at = None;
                if q.chars().count() >= 2 && q != self.search.shown_for && self.search.pending.as_deref() != Some(q.as_str()) {
                    self.search.pending = Some(q.clone());
                    worker::search(q.clone(), self.ctx());
                }
            } else {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        let searching = q.chars().count() >= 2;

        ui.horizontal_wrapped(|ui| {
            let edit = egui::TextEdit::singleline(&mut self.search.query)
                .hint_text("⌕   Search any app")
                .desired_width(200.0)
                .margin(Margin::symmetric(10, 6));
            let resp = ui.add(edit);
            if resp.changed() {
                self.search.edited_at = Some(now);
            }
            if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                self.search.edited_at = Some(now - 1.0);
            }
            if self.search.pending.is_some() {
                ui.add(egui::Spinner::new().size(14.0).color(DIM));
            }
            if searching && ui.add(ghost_small("Clear")).clicked() {
                self.search.query.clear();
            }
            if !searching {
                ui.add_space(8.0);
                ui.spacing_mut().item_spacing.x = 4.0;
                for (k, cat) in config::CATEGORIES.iter().enumerate() {
                    if chip(ui, cat, self.search.category == k).clicked() {
                        self.search.category = k;
                    }
                }
            }
        });
        ui.add_space(8.0);

        // Cards: (name, id, description, store)
        let items: Vec<(String, String, String, bool)> = if searching {
            if self.search.shown_for == q {
                self.search
                    .hits
                    .iter()
                    .map(|h| {
                        let what = if h.store { "Microsoft Store".to_string() } else { format!("v{}", h.version) };
                        (h.name.clone(), h.id.clone(), format!("{what} · {}", h.id), h.store)
                    })
                    .collect()
            } else {
                vec![]
            }
        } else {
            let cat = config::CATEGORIES[self.search.category];
            config::CATALOG
                .iter()
                .filter(|(_, _, c, _, _)| cat == "All" || *c == cat)
                .map(|(n, id, _, d, _)| (n.to_string(), id.to_string(), d.to_string(), false))
                .collect()
        };

        let bar_h = if self.search.picked.is_empty() { 0.0 } else { 52.0 };
        let mut toggle = None;
        egui::ScrollArea::vertical()
            .id_salt("browse_scroll")
            .auto_shrink(false)
            .max_height((ui.available_height() - bar_h).max(60.0))
            .show(ui, |ui| {
                if searching && items.is_empty() {
                    ui.add_space(20.0);
                    let msg = if self.search.pending.is_some() { "Searching…" } else { "No apps found. Try another name." };
                    ui.vertical_centered(|ui| faint(ui, msg));
                }
                let cols = ((ui.available_width() + 8.0) / 236.0).floor().max(1.0) as usize;
                let card_w = ((ui.available_width() - 8.0 * (cols as f32 - 1.0)) / cols as f32).floor();
                for chunk in items.chunks(cols) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 8.0;
                        for (name, id, desc, store) in chunk {
                            let have = self.apps.iter().any(|a| a.id.eq_ignore_ascii_case(id));
                            let picked = self.search.picked.iter().any(|(_, p, _)| p.eq_ignore_ascii_case(id));
                            // Your installed app's own icon first, else the website's.
                            let lower = id.to_ascii_lowercase();
                            let icon = self
                                .apps
                                .iter()
                                .position(|a| a.id.eq_ignore_ascii_case(id))
                                .and_then(|k| self.rows[k].icon.as_ref())
                                .or_else(|| self.search.icons.get(&lower));
                            if app_card(ui, card_w, name, desc, icon, have, picked).clicked() && !have {
                                toggle = Some((name.clone(), id.clone(), *store));
                            }
                        }
                    });
                    ui.add_space(8.0);
                }
            });
        if let Some((n, id, store)) = toggle {
            if let Some(k) = self.search.picked.iter().position(|(_, p, _)| *p == id) {
                self.search.picked.remove(k);
            } else {
                self.search.picked.push((n, id, store));
            }
        }

        // Action bar for the picked apps.
        if !self.search.picked.is_empty() {
            ui.add_space(4.0);
            let n = self.search.picked.len();
            let mut go: Option<bool> = None;
            let mut clear = false;
            let idle = self.busy.is_none();
            let names: Vec<String> = self.search.picked.iter().map(|(n, _, _)| n.clone()).collect();
            Frame::new().fill(RAISED).corner_radius(CornerRadius::same(10)).inner_margin(Margin::symmetric(12, 7)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{n} selected")).color(TEXT));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let install = egui::Button::new(RichText::new("Add and install").color(Color32::WHITE)).fill(ACCENT).min_size(Vec2::new(0.0, 30.0));
                        if ui.add_enabled(idle, install).on_hover_text("Add to your apps, then download and install them now").clicked() {
                            go = Some(true);
                        }
                        if ui.add(secondary("Add to my apps")).clicked() {
                            go = Some(false);
                        }
                        if ui.add(ghost_small("Clear")).clicked() {
                            clear = true;
                        }
                        ui.add(egui::Label::new(RichText::new(names.join(", ")).size(12.0).color(DIM)).truncate());
                    });
                });
            });
            if clear {
                self.search.picked.clear();
            } else if let Some(install) = go {
                self.add_picked(install);
            }
        }
    }

    fn add_picked(&mut self, install: bool) {
        let picked = std::mem::take(&mut self.search.picked);
        let first_new = self.apps.len();
        for (name, id, store) in &picked {
            if self.apps.iter().any(|a| a.id.eq_ignore_ascii_case(id)) {
                continue;
            }
            let app = config::from_search(name, id, *store);
            self.push_log(Level::Ok, format!("Added {} to your apps.", app.name));
            self.apps.push(app);
            self.rows.push(Row::new());
        }
        self.save_apps();
        let new: Vec<usize> = (first_new..self.apps.len()).collect();
        self.view = View::MyApps;
        if new.is_empty() {
            return;
        }
        if install {
            self.start(Job::UpdateInstall(new, false));
        } else {
            self.start(Job::Refresh(Some(new)));
        }
    }

    // ------------------------------------------------------------ details

    fn open_info(&mut self, i: usize) {
        if self.info == Some(i) {
            self.info = None;
            return;
        }
        self.info = Some(i);
        let r = &mut self.rows[i];
        if r.details.is_none() && !r.details_loading {
            r.details_loading = true;
            worker::details(i, self.apps[i].clone(), self.ctx());
        }
    }

    /// Right-hand panel: what the app is, what's new, signature, rollback.
    fn info_panel(&mut self, ui: &mut egui::Ui, i: usize) {
        let app = self.apps[i].clone();
        let idle = self.busy.is_none();
        let mut close = false;
        let mut rollback = false;
        {
            let r = &self.rows[i];
            ui.horizontal(|ui| {
                app_icon(ui, &app.name, r.icon.as_ref(), 40.0);
                ui.add_space(6.0);
                ui.vertical(|ui| {
                    ui.add(egui::Label::new(RichText::new(&app.name).size(16.0).color(TEXT)).truncate());
                    let publisher = r.details.as_ref().map(|d| d.publisher.clone()).filter(|p| !p.is_empty());
                    faint(ui, publisher.as_deref().unwrap_or(if app.store { "Microsoft Store" } else { &app.id }));
                });
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    if icon_button(ui, "✕", "Close").clicked() {
                        close = true;
                    }
                });
            });
            ui.add_space(8.0);

            // Version line.
            let installed = match &r.installed {
                Some(Some(v)) => v.clone(),
                Some(None) => "not installed".into(),
                None => "…".into(),
            };
            let latest = r.latest.clone().or_else(|| r.details.as_ref().map(|d| d.latest.clone())).unwrap_or_else(|| "—".into());
            egui::Grid::new("info_versions").num_columns(2).spacing([12.0, 4.0]).show(ui, |ui| {
                kv(ui, "Installed", &installed, if r.app_outdated() { BLUE } else { SOFT });
                kv(ui, "Latest", &latest, SOFT);
                if let Some(d) = &r.details {
                    if !d.release_date.is_empty() {
                        kv(ui, "Released", &d.release_date, SOFT);
                    }
                    if !d.license.is_empty() {
                        kv(ui, "License", &d.license, SOFT);
                    }
                    if !d.installer_type.is_empty() {
                        kv(ui, "Installer", &d.installer_type, SOFT);
                    }
                }
            });
            ui.add_space(8.0);

            match &r.details {
                None => {
                    ui.horizontal(|ui| {
                        ui.add(egui::Spinner::new().size(14.0).color(DIM));
                        faint(ui, "Loading details from winget…");
                    });
                }
                Some(d) => {
                    ui.horizontal_wrapped(|ui| {
                        if !d.homepage.is_empty() {
                            ui.hyperlink_to(RichText::new("Website ↗").size(12.5).color(ACCENT_SOFT), &d.homepage);
                        }
                        if !d.release_notes_url.is_empty() {
                            ui.hyperlink_to(RichText::new("Release notes ↗").size(12.5).color(ACCENT_SOFT), &d.release_notes_url);
                        }
                    });
                    ui.add_space(6.0);

                    // Installer and its signature.
                    section(ui, "INSTALLER");
                    match (&d.local_file, app.store) {
                        (_, true) => faint(ui, "Installed and updated by the Microsoft Store."),
                        (None, _) => faint(ui, "No installer in the folder yet."),
                        (Some(f), _) => {
                            ui.add(egui::Label::new(RichText::new(f).size(12.0).color(SOFT)).truncate()).on_hover_text(f);
                            match &d.local_sig {
                                Some(sg) if sg.valid() => {
                                    ui.label(RichText::new(format!("✓ Signed by {}", sg.signer)).size(12.0).color(GREEN))
                                        .on_hover_text("Windows confirmed the publisher's digital signature: the file is unchanged since they signed it.");
                                }
                                Some(sg) if sg.status == "NotSigned" => {
                                    ui.label(RichText::new("Not signed by the publisher").size(12.0).color(YELLOW))
                                        .on_hover_text("Common for open-source apps. The download was still checked against winget's checksum.");
                                }
                                Some(sg) => {
                                    ui.label(RichText::new(format!("⚠ Signature problem: {}", sg.status)).size(12.0).color(RED));
                                }
                                None => faint(ui, "Signature not checked"),
                            }
                        }
                    }
                    ui.add_space(6.0);

                    // Rollback.
                    if !app.store {
                        section(ui, "PREVIOUS VERSION");
                        match &d.previous {
                            None => faint(ui, "None kept yet. The next update keeps the old installer here so you can roll back."),
                            Some((f, v)) => {
                                ui.add(egui::Label::new(RichText::new(v.clone().unwrap_or_else(|| f.clone())).size(12.5).color(SOFT)).truncate())
                                    .on_hover_text(f);
                                let b = egui::Button::new(RichText::new("↺  Roll back to this version").size(12.5).color(TEXT)).min_size(Vec2::new(0.0, 28.0));
                                if ui
                                    .add_enabled(idle, b)
                                    .on_hover_text("Installs the previous installer over the current version. Some apps refuse to downgrade; then uninstall first.")
                                    .clicked()
                                {
                                    rollback = true;
                                }
                            }
                        }
                        ui.add_space(6.0);
                    }

                    egui::ScrollArea::vertical().id_salt("info_scroll").auto_shrink(false).show(ui, |ui| {
                        if !d.release_notes.is_empty() {
                            section(ui, "WHAT'S NEW");
                            ui.label(RichText::new(&d.release_notes).size(12.5).color(SOFT));
                            ui.add_space(8.0);
                        }
                        if !d.description.is_empty() {
                            section(ui, "ABOUT");
                            ui.label(RichText::new(&d.description).size(12.5).color(DIM));
                        }
                    });
                }
            }
        }
        if close {
            self.info = None;
        }
        if rollback {
            self.start(Job::Rollback(i));
        }
    }

    // ------------------------------------------------------------ self-update

    /// Title bar button: "Update to x.y" or the progress of an update.
    fn update_pill(&mut self, ui: &mut egui::Ui) {
        let (text, tip, click) = match updater::state() {
            updater::State::Available(r) => {
                let notes = if r.notes.is_empty() { String::new() } else { format!("\n\n{}", r.notes) };
                (format!("⬆ Update to {}", r.version), format!("A new version of Personal Installer is ready. Click to update; it restarts by itself.{notes}"), Some(r))
            }
            updater::State::Downloading(p) => (
                format!("Updating {}", p.map(|p| format!("{:.0}%", p * 100.0)).unwrap_or_default()),
                "Downloading the new version".into(),
                None,
            ),
            updater::State::Waiting => ("Update ready…".into(), "Restarts into the new version when the current job is done".into(), None),
            updater::State::Installing => ("Restarting…".into(), "Replacing the app's files".into(), None),
            _ => return,
        };
        let b = egui::Button::new(RichText::new(text).size(11.5).color(Color32::WHITE)).fill(ACCENT).corner_radius(CornerRadius::same(9));
        if ui.add(b).on_hover_text(tip).clicked() {
            if let Some(r) = click {
                updater::update_bg(r);
            }
        }
        ui.add_space(4.0);
    }

    fn log_update_state(&mut self) {
        let (lvl, msg) = match updater::state() {
            updater::State::Available(r) => (Level::Action, format!("Personal Installer {} is available (you have {}). Click \"Update\" in the title bar.", r.version, updater::VERSION)),
            updater::State::Waiting => (Level::Info, "The update is downloaded. It installs when the current job is done.".into()),
            updater::State::Installing => (Level::Action, "Installing the update. The app restarts by itself.".into()),
            updater::State::Failed(e) => (Level::Warn, e),
            _ => return,
        };
        if msg != self.upd_logged {
            self.upd_logged = msg.clone();
            self.push_log(lvl, msg);
        }
    }

    // ------------------------------------------------------------ mic filter

    fn refresh_mic(&mut self) {
        self.mic_kit = Some(engine::find_mic_toolkit(&self.dir, self.mic_dir.as_deref()));
        worker::mic_status(self.ctx());
    }

    /// One-click OBS voice setup: status, install/remove, and the filter chain.
    fn portable_page(&mut self, ui: &mut egui::Ui) {
        if !self.portable_checked {
            self.portable_checked = true;
            portable::refresh(self.portable_dir.clone());
        }
        let st = portable::state();
        self.portable_tex.resize(st.len(), None);
        for (k, s) in st.iter().enumerate() {
            if let Some(px) = &s.icon {
                if self.portable_tex[k].as_ref().is_none_or(|(rev, _)| *rev != s.icon_rev) {
                    let img = egui::ColorImage::from_rgba_unmultiplied([32, 32], px);
                    let t = self.egui.load_texture(format!("portable-{k}"), img, egui::TextureOptions::LINEAR);
                    self.portable_tex[k] = Some((s.icon_rev, t));
                }
            }
        }
        let updates: Vec<usize> = st.iter().enumerate().filter(|(_, s)| s.has_update() && s.work.is_none()).map(|(k, _)| k).collect();
        ui.horizontal(|ui| {
            ui.label(RichText::new("Your apps from GitHub, kept up to date").size(12.5).color(DIM));
            ui.add_space(4.0);
            let folder = self.portable_dir.display().to_string();
            if ui.add(ghost_small(&shorten(&folder, 36))).on_hover_text(format!("{folder}\nClick to choose where portable apps go")).clicked() {
                if let Some(d) = rfd::FileDialog::new().set_directory(&self.portable_dir).pick_folder() {
                    self.portable_dir = d;
                    portable::refresh(self.portable_dir.clone());
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 6.0;
                if ui.add(secondary("↻").min_size(Vec2::new(32.0, 30.0))).on_hover_text("Check for new versions").clicked() {
                    portable::refresh(self.portable_dir.clone());
                }
                if !updates.is_empty() {
                    let b = egui::Button::new(RichText::new(format!("Update all ({})", updates.len())).color(Color32::WHITE)).fill(ACCENT).min_size(Vec2::new(0.0, 30.0));
                    if ui.add(b).clicked() {
                        for &k in &updates {
                            portable::install(k, self.portable_dir.clone());
                        }
                    }
                }
            });
        });
        ui.add_space(8.0);
        let dir = self.portable_dir.clone();
        let tex = &self.portable_tex;
        egui::ScrollArea::vertical().id_salt("portable_grid").auto_shrink(false).show(ui, |ui| {
            let gap = 8.0;
            let cols = ((ui.available_width() + gap) / 236.0).floor().max(1.0) as usize;
            let card_w = ((ui.available_width() - gap * (cols as f32 - 1.0)) / cols as f32).floor();
            for (row, chunk) in st.chunks(cols).enumerate() {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (off, s) in chunk.iter().enumerate() {
                        let k = row * cols + off;
                        let icon = tex.get(k).and_then(|t| t.as_ref().map(|(_, t)| t));
                        portable_card(ui, card_w, k, s, icon, &dir);
                    }
                });
                ui.add_space(4.0);
            }
        });
    }

    fn mic_page(&mut self, ui: &mut egui::Ui) {
        if self.mic_kit.is_none() {
            self.refresh_mic();
        }
        let kit = self.mic_kit.clone().flatten();
        let idle = self.busy.is_none();
        let st = self.mic.clone();
        let mut action: Option<bool> = None;
        egui::ScrollArea::vertical().id_salt("mic_scroll").auto_shrink(false).show(ui, |ui| {
            Frame::new().fill(SURFACE).stroke(Stroke::new(1.0, BORDER)).corner_radius(CornerRadius::same(10)).inner_margin(Margin::same(14)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    mic_glyph(ui, 44.0);
                    ui.add_space(8.0);
                    ui.vertical(|ui| {
                        // Title with the setup status beside it.
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("OBS Mic Filter").size(17.0).color(TEXT));
                            ui.add_space(10.0);
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let s = st.clone().unwrap_or_default();
                            let known = st.is_some();
                            for (label, ok) in [("OBS Studio", s.obs), ("TDR plugins", s.plugins), ("VB-Cable", s.cable), ("Filter applied", s.applied)] {
                                status_chip(ui, label, known.then_some(ok));
                            }
                        });
                        ui.label(RichText::new("Studio voice for OBS in one click: noise removal, EQ, compression and a safety limiter.").size(12.5).color(DIM));
                    });
                });
                ui.add_space(10.0);
                match &kit {
                    Some(k) => {
                        ui.horizontal(|ui| {
                            // Say what the click will do.
                            let label = match &st {
                                Some(s) if s.applied => "Reinstall mic filter",
                                Some(s) if !s.obs => "Install OBS + mic filter",
                                _ => "Install mic filter",
                            };
                            let b = egui::Button::new(RichText::new(label).color(Color32::WHITE)).fill(ACCENT).min_size(Vec2::new(0.0, 32.0));
                            if ui.add_enabled(idle, b).on_hover_text("Installs OBS if needed, the TDR plugins and VB-Cable, then sets up the Back Office profile with the filter chain").clicked() {
                                action = Some(false);
                            }
                            if ui.add_enabled(idle, secondary("Remove")).on_hover_text("Removes the Back Office scenes and profile, the TDR plugins and VB-Cable. OBS Studio and your other scenes stay.").clicked() {
                                self.confirm_mic_remove = true;
                            }
                            if ui.add(ghost_small("Open folder")).clicked() {
                                open(k);
                            }
                        });
                        ui.add_space(4.0);
                        faint(ui, if self.admin { "OBS closes and reopens during setup." } else { "OBS closes and reopens during setup. Windows asks for administrator rights." });
                    }
                    None => {
                        ui.label(RichText::new("The \"OBS Mic Filter\" folder wasn't found.").color(YELLOW));
                        ui.label(
                            RichText::new(format!("Put it inside your installers folder ({}), or choose where it is.", self.dir.display()))
                                .size(12.5)
                                .color(DIM),
                        );
                        ui.add_space(4.0);
                        if ui.add(secondary("Choose folder…")).clicked() {
                            if let Some(d) = rfd::FileDialog::new().set_title("Choose the OBS Mic Filter folder").pick_folder() {
                                self.mic_dir = Some(d);
                                self.refresh_mic();
                            }
                        }
                    }
                }
            });
            ui.add_space(12.0);
            section(ui, "FILTER CHAIN  ·  Mic/Aux in OBS");
            ui.add_space(2.0);
            for (k, (name, what, on)) in MIC_CHAIN.iter().enumerate() {
                ui.horizontal(|ui| {
                    let (r, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
                    ui.painter().circle_filled(r.center(), 10.0, if *on { ACCENT.gamma_multiply(0.22) } else { RAISED });
                    ui.painter().text(r.center(), egui::Align2::CENTER_CENTER, (k + 1).to_string(), egui::FontId::proportional(11.5), if *on { ACCENT_SOFT } else { FAINT });
                    ui.add_space(6.0);
                    ui.label(RichText::new(*name).size(13.0).color(if *on { TEXT } else { DIM }));
                    ui.label(RichText::new(*what).size(12.0).color(FAINT));
                });
                ui.add_space(3.0);
            }
        });
        if let (Some(remove), Some(k)) = (action, kit) {
            let script = k.join(if remove { "Uninstall-All.ps1" } else { "Apply-Mic-Filter.ps1" });
            self.start(Job::MicFilter(script, remove));
        }
    }

    fn mic_remove_dialog(&mut self, ctx: &egui::Context) {
        if !self.confirm_mic_remove {
            return;
        }
        let mut choice = None;
        egui::Window::new("Remove mic filter")
            .collapsible(false)
            .resizable(false)
            .title_bar(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(340.0, 0.0))
            .show(ctx, |ui| {
                ui.add_space(4.0);
                ui.label(RichText::new("Remove the mic filter?").size(15.0).color(TEXT));
                ui.add_space(2.0);
                ui.label(
                    RichText::new("Removes the Back Office scenes and profile, the TDR plugins and the VB-Cable driver. OBS Studio and your other scenes and profiles stay.")
                        .size(12.5)
                        .color(DIM),
                );
                ui.add_space(10.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let b = egui::Button::new(RichText::new("Remove").color(Color32::WHITE)).fill(CLOSE_RED);
                    if ui.add(b).clicked() {
                        choice = Some(true);
                    }
                    if ui.add(secondary_small("Cancel")).clicked() {
                        choice = Some(false);
                    }
                });
            });
        if choice.is_some() || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.confirm_mic_remove = false;
        }
        if choice == Some(true) {
            if let Some(k) = self.mic_kit.clone().flatten() {
                self.start(Job::MicFilter(k.join("Uninstall-All.ps1"), true));
            }
        }
    }

    // ------------------------------------------------------------ settings

    fn settings_dialog(&mut self, ctx: &egui::Context) {
        if !self.show_settings {
            return;
        }
        let mut open = true;
        let mut export = false;
        egui::Window::new("Settings")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .fixed_size(Vec2::new(380.0, 0.0))
            .show(ctx, |ui| {
                section(ui, "BACKGROUND");
                if ui.checkbox(&mut self.tray_mode, "Keep running in the tray when I close the window").changed() && !self.tray_mode {
                    self.told_tray = false;
                }
                if ui.checkbox(&mut self.auto_check, "Check for updates in the background and notify me").changed() {
                    tray::set_auto(self.auto_check);
                }
                let mut auto = self.autostart;
                if ui.checkbox(&mut auto, "Start with Windows (quietly, in the tray)").changed() {
                    match tray::set_autostart(auto) {
                        Ok(()) => self.autostart = auto,
                        Err(e) => self.push_log(Level::Err, format!("Could not change \"Start with Windows\": {e}")),
                    }
                }
                ui.horizontal(|ui| {
                    if ui.add(secondary_small("Check now")).on_hover_text("Runs the background check now and shows a notification").clicked() {
                        tray::check_now();
                    }
                    faint(ui, "Checks 2 min after start, then every 12 hours.");
                });
                ui.add_space(10.0);
                section(ui, "APP UPDATES");
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("Version {}", updater::VERSION)).color(TEXT));
                    ui.add_space(6.0);
                    let (text, color) = match updater::state() {
                        updater::State::Idle => (String::new(), DIM),
                        updater::State::Checking => ("Checking…".into(), DIM),
                        updater::State::UpToDate => ("Up to date".into(), GREEN),
                        updater::State::Available(r) => (format!("Version {} is available", r.version), ACCENT_SOFT),
                        updater::State::Downloading(p) => (format!("Downloading {}", p.map(|p| format!("{:.0}%", p * 100.0)).unwrap_or_default()), ACCENT_SOFT),
                        updater::State::Waiting => ("Waiting for the current job…".into(), ACCENT_SOFT),
                        updater::State::Installing => ("Installing…".into(), ACCENT_SOFT),
                        updater::State::Failed(e) => (e, YELLOW),
                    };
                    ui.add(egui::Label::new(RichText::new(text).size(12.0).color(color)).truncate());
                });
                ui.horizontal(|ui| {
                    if let updater::State::Available(r) = updater::state() {
                        let b = egui::Button::new(RichText::new(format!("Update to {}", r.version)).color(Color32::WHITE)).fill(ACCENT);
                        if ui.add(b).on_hover_text("Downloads the new version, replaces the app's files and restarts. Your settings stay.").clicked() {
                            updater::update_bg(r);
                        }
                    }
                    if ui.add_enabled(!updater::busy(), secondary_small("Check for app updates")).clicked() {
                        updater::check_bg();
                    }
                });
                if ui.checkbox(&mut self.auto_update, "Update Personal Installer automatically").on_hover_text("Installs new versions by itself and restarts, never while a job is running. Your settings stay.").changed() {
                    updater::set_auto(self.auto_update);
                }
                faint(ui, "Checked at start and every 12 hours. Downloads come straight from the app's GitHub releases.");
                ui.add_space(10.0);
                section(ui, "OFFLINE PACK");
                ui.label(
                    RichText::new("Copy Personal Installer, the selected apps' installers and their list to a folder or USB stick. Run Personal Installer.exe there to install on any PC without internet.")
                        .size(12.5)
                        .color(DIM),
                );
                ui.add_space(4.0);
                let n = self.rows.iter().zip(&self.apps).filter(|(r, a)| r.selected && !a.store).count();
                let b = egui::Button::new(RichText::new(format!("Export {n} apps to a folder…")).color(Color32::WHITE)).fill(ACCENT).min_size(Vec2::new(0.0, 30.0));
                if ui.add_enabled(self.busy.is_none() && n > 0, b).clicked() {
                    export = true;
                }
            });
        if !open {
            self.show_settings = false;
        }
        if export {
            if let Some(dest) = rfd::FileDialog::new().set_title("Choose a folder or USB drive for the offline pack").pick_folder() {
                let dest = if dest.parent().is_none() { dest.join("Personal Installer pack") } else { dest };
                self.show_settings = false;
                let sel: Vec<usize> = self.selected().into_iter().filter(|&i| !self.apps[i].store).collect();
                self.start(Job::Export(dest, sel));
            }
        }
    }

    // ------------------------------------------------------------ log

    fn log_panel(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            let arrow = if self.log_open { "▾" } else { "▸" };
            if ui.add(ghost_small(&format!("{arrow}  Activity"))).clicked() {
                self.log_open = !self.log_open;
            }
            if !self.log_open {
                if let Some((lvl, _, m)) = self.log.last() {
                    ui.add(egui::Label::new(RichText::new(m).size(12.0).color(level_color(*lvl))).truncate());
                }
            } else {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    if ui.add(ghost_small("Log file")).clicked() {
                        open(&self.dir.join("Update-And-Install.log"));
                    }
                    if ui.add(ghost_small("Copy")).clicked() {
                        let text: String = self.log.iter().map(|(_, t, m)| format!("[{t}] {m}\n")).collect();
                        ui.ctx().copy_text(text);
                    }
                    if ui.add(ghost_small("Clear")).clicked() {
                        self.log.clear();
                    }
                });
            }
        });
        if self.log_open {
            let h = ui.text_style_height(&egui::TextStyle::Monospace);
            egui::ScrollArea::vertical().id_salt("log_scroll").stick_to_bottom(true).auto_shrink(false).show_rows(
                ui,
                h,
                self.log.len(),
                |ui, range| {
                    for (lvl, t, m) in &self.log[range] {
                        let text = RichText::new(format!("{t}  {m}")).monospace().color(level_color(*lvl));
                        ui.add(egui::Label::new(text).wrap_mode(egui::TextWrapMode::Truncate));
                    }
                },
            );
        }
    }

    // ------------------------------------------------------------ dialogs

    fn dialogs(&mut self, ctx: &egui::Context) {
        self.settings_dialog(ctx);
        self.mic_remove_dialog(ctx);
        if let Some(i) = self.confirm_remove {
            let name = self.apps.get(i).map(|a| a.name.clone()).unwrap_or_default();
            let mut keep_open = true;
            let mut choice = None;
            egui::Window::new("Remove app")
                .collapsible(false)
                .resizable(false)
                .title_bar(false)
                .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
                .fixed_size(Vec2::new(320.0, 0.0))
                .open(&mut keep_open)
                .show(ctx, |ui| {
                    ui.add_space(4.0);
                    ui.label(RichText::new(format!("Remove {name} from your list?")).size(15.0).color(TEXT));
                    ui.add_space(2.0);
                    ui.label(RichText::new("It stays installed on this PC. Its installer stays in the folder.").size(12.5).color(DIM));
                    ui.add_space(10.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let b = egui::Button::new(RichText::new("Remove").color(Color32::WHITE)).fill(CLOSE_RED);
                        if ui.add(b).clicked() {
                            choice = Some(true);
                        }
                        if ui.add(secondary_small("Cancel")).clicked() {
                            choice = Some(false);
                        }
                    });
                });
            if choice == Some(true) {
                self.remove_app(i);
            }
            if choice.is_some() || !keep_open || ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.confirm_remove = None;
            }
        }

        let mut open_tips = self.show_tips;
        egui::Window::new("After-install tips")
            .open(&mut open_tips)
            .default_width(460.0)
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, Vec2::ZERO)
            .show(ctx, |ui| {
                ui.label(RichText::new("These steps can't be done silently by an installer:").color(DIM));
                ui.add_space(6.0);
                for line in config::TIPS.lines() {
                    ui.label(line);
                    ui.add_space(3.0);
                }
            });
        self.show_tips = open_tips;
    }
}

// ---------------------------------------------------------------- window chrome

#[derive(Clone, Copy)]
enum WinBtn {
    Minimize,
    Maximize,
    Restore,
    Close,
}

/// Windows-style caption button, drawn with lines so it is crisp at any scale.
fn window_button(ui: &mut egui::Ui, kind: WinBtn) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(46.0, TITLE_H), Sense::click());
    let hovered = resp.hovered();
    let (bg, fg) = match (kind, hovered, resp.is_pointer_button_down_on()) {
        (WinBtn::Close, true, _) => (CLOSE_RED, Color32::WHITE),
        (_, true, true) => (Color32::from_rgb(48, 50, 58), TEXT),
        (_, true, false) => (Color32::from_rgb(36, 38, 44), TEXT),
        _ => (Color32::TRANSPARENT, SOFT),
    };
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::ZERO, bg);
    let c = rect.center();
    let s = Stroke::new(1.0, fg);
    let h = 5.0;
    match kind {
        WinBtn::Minimize => {
            p.hline((c.x - h)..=(c.x + h), c.y, s);
        }
        WinBtn::Maximize => {
            p.rect_stroke(Rect::from_center_size(c, Vec2::splat(2.0 * h)), CornerRadius::same(1), s, StrokeKind::Inside);
        }
        WinBtn::Restore => {
            let back = Rect::from_center_size(c + Vec2::new(2.0, -2.0), Vec2::splat(2.0 * h - 2.0));
            let front = Rect::from_center_size(c + Vec2::new(-1.0, 1.0), Vec2::splat(2.0 * h - 2.0));
            p.rect_stroke(back, CornerRadius::same(1), s, StrokeKind::Inside);
            p.rect_filled(front, CornerRadius::same(1), if hovered { bg } else { BG });
            p.rect_stroke(front, CornerRadius::same(1), s, StrokeKind::Inside);
        }
        WinBtn::Close => {
            p.line_segment([c + Vec2::new(-h, -h), c + Vec2::new(h, h)], s);
            p.line_segment([c + Vec2::new(-h, h), c + Vec2::new(h, -h)], s);
        }
    }
    resp
}

/// The app icon (assets/icon.ico drawn at 64 px), loaded once.
fn logo(ui: &mut egui::Ui) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
    let tex = ui.ctx().data_mut(|d| d.get_temp::<egui::TextureHandle>(egui::Id::unique("vibetool-logo")));
    let tex = tex.unwrap_or_else(|| {
        let img = egui::ColorImage::from_rgba_unmultiplied([64, 64], include_bytes!("../assets/icon_64.rgba"));
        let t = ui.ctx().load_texture("vibetool-logo", img, egui::TextureOptions::LINEAR);
        ui.ctx().data_mut(|d| d.insert_temp(egui::Id::unique("vibetool-logo"), t.clone()));
        t
    });
    egui::Image::new(&tex).fit_to_exact_size(Vec2::splat(22.0)).paint_at(ui, rect);
}

/// Lets the borderless window be resized by dragging its edges.
fn resize_edges(ctx: &egui::Context, win: Rect) {
    if ctx.input(|i| i.viewport().maximized.unwrap_or(false)) {
        return;
    }
    let Some(p) = ctx.input(|i| i.pointer.hover_pos()) else { return };
    let (l, r) = (p.x - win.left() < EDGE, win.right() - p.x < EDGE);
    let (t, b) = (p.y - win.top() < EDGE, win.bottom() - p.y < EDGE);
    let dir = match (l, r, t, b) {
        (true, _, true, _) => Some((ResizeDirection::NorthWest, CursorIcon::ResizeNwSe)),
        (_, true, true, _) => Some((ResizeDirection::NorthEast, CursorIcon::ResizeNeSw)),
        (true, _, _, true) => Some((ResizeDirection::SouthWest, CursorIcon::ResizeNeSw)),
        (_, true, _, true) => Some((ResizeDirection::SouthEast, CursorIcon::ResizeNwSe)),
        (true, ..) => Some((ResizeDirection::West, CursorIcon::ResizeHorizontal)),
        (_, true, ..) => Some((ResizeDirection::East, CursorIcon::ResizeHorizontal)),
        (_, _, true, _) => Some((ResizeDirection::North, CursorIcon::ResizeVertical)),
        (_, _, _, true) => Some((ResizeDirection::South, CursorIcon::ResizeVertical)),
        _ => None,
    };
    if let Some((d, cursor)) = dir {
        ctx.set_cursor_icon(cursor);
        if ctx.input(|i| i.pointer.primary_pressed()) {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(d));
        }
    }
}

// ---------------------------------------------------------------- browse widgets

/// Tab with an accent underline when selected.
fn tab(ui: &mut egui::Ui, text: &str, on: bool) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(14.0), if on { TEXT } else { DIM });
    let size = Vec2::new(galley.size().x + 20.0, 30.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click());
    let p = ui.painter();
    if resp.hovered() && !on {
        p.rect_filled(rect.shrink2(Vec2::new(0.0, 2.0)), CornerRadius::same(7), Color32::from_rgb(30, 31, 36));
    }
    p.galley(Pos2::new(rect.left() + 10.0, rect.center().y - galley.size().y / 2.0 - 1.0), galley, TEXT);
    if on {
        let r = Rect::from_min_max(Pos2::new(rect.left() + 10.0, rect.bottom() - 2.0), Pos2::new(rect.right() - 10.0, rect.bottom()));
        p.rect_filled(r, CornerRadius::same(1), ACCENT);
    }
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

/// Rounded category filter.
fn chip(ui: &mut egui::Ui, text: &str, on: bool) -> egui::Response {
    let (fill, fg) = if on { (ACCENT.gamma_multiply(0.22), TEXT) } else { (Color32::from_rgb(28, 29, 34), DIM) };
    let b = egui::Button::new(RichText::new(text.to_string()).size(12.5).color(fg)).fill(fill).corner_radius(CornerRadius::same(13)).min_size(Vec2::new(0.0, 26.0));
    ui.add(b).on_hover_cursor(CursorIcon::PointingHand)
}

/// Colour picked from the name, so each app keeps the same avatar colour.
fn avatar_color(name: &str) -> Color32 {
    const COLORS: [Color32; 8] = [
        Color32::from_rgb(99, 102, 241),
        Color32::from_rgb(14, 165, 233),
        Color32::from_rgb(16, 185, 129),
        Color32::from_rgb(245, 158, 11),
        Color32::from_rgb(239, 68, 68),
        Color32::from_rgb(168, 85, 247),
        Color32::from_rgb(236, 72, 153),
        Color32::from_rgb(20, 184, 166),
    ];
    let h = name.bytes().fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(b as u32));
    COLORS[(h % COLORS.len() as u32) as usize]
}

/// The app's real icon, or a rounded tile with its first letter.
fn app_icon(ui: &mut egui::Ui, name: &str, icon: Option<&egui::TextureHandle>, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    match icon {
        Some(t) => {
            egui::Image::new(t).fit_to_exact_size(Vec2::splat(size)).paint_at(ui, rect);
        }
        None => {
            let c = avatar_color(name);
            let p = ui.painter();
            p.rect_filled(rect, CornerRadius::same((size * 0.28) as u8), c.gamma_multiply(0.22));
            let letter: String = name.chars().find(|c| c.is_alphanumeric()).unwrap_or('?').to_uppercase().collect();
            p.text(rect.center(), egui::Align2::CENTER_CENTER, letter, egui::FontId::proportional(size * 0.52), c);
        }
    }
}

/// Browse card: avatar, name, description, and an add/selected state.
fn app_card(ui: &mut egui::Ui, w: f32, name: &str, desc: &str, icon: Option<&egui::TextureHandle>, have: bool, picked: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 60.0), Sense::click());
    let hovered = resp.hovered() && !have;
    let (fill, stroke) = match (picked, hovered) {
        (true, _) => (ACCENT.gamma_multiply(0.14), Stroke::new(1.0, ACCENT)),
        (false, true) => (RAISED, Stroke::new(1.0, Color32::from_rgb(56, 58, 66))),
        _ => (SURFACE, Stroke::new(1.0, BORDER)),
    };
    let p = ui.painter().clone();
    p.rect(rect, CornerRadius::same(10), fill, stroke, StrokeKind::Inside);
    let icon_rect = Rect::from_min_size(rect.min + Vec2::new(12.0, 14.0), Vec2::splat(32.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(icon_rect));
    app_icon(&mut child, name, icon, 32.0);
    let text_x = icon_rect.right() + 10.0;
    let max_w = rect.right() - text_x - 34.0;
    let clip = p.with_clip_rect(Rect::from_min_max(Pos2::new(text_x, rect.top()), Pos2::new(text_x + max_w, rect.bottom())));
    clip.text(Pos2::new(text_x, rect.top() + 13.0), egui::Align2::LEFT_TOP, name, egui::FontId::proportional(13.5), TEXT);
    clip.text(Pos2::new(text_x, rect.top() + 32.0), egui::Align2::LEFT_TOP, desc, egui::FontId::proportional(11.5), DIM);
    // State badge on the right: added, picked, or a plus on hover.
    let c = Pos2::new(rect.right() - 20.0, rect.center().y);
    if have {
        p.text(c, egui::Align2::CENTER_CENTER, "✓", egui::FontId::proportional(14.0), GREEN);
    } else if picked {
        p.circle_filled(c, 9.0, ACCENT);
        check_mark(&p, c, 4.0, Color32::WHITE);
    } else {
        p.circle_stroke(c, 9.0, Stroke::new(1.2, if hovered { SOFT } else { FAINT }));
        if hovered {
            // Drawn with lines: a font "+" sits off-centre in the circle.
            let st = Stroke::new(1.5, SOFT);
            p.line_segment([c - Vec2::new(4.0, 0.0), c + Vec2::new(4.0, 0.0)], st);
            p.line_segment([c - Vec2::new(0.0, 4.0), c + Vec2::new(0.0, 4.0)], st);
        }
    }
    let tip = if have { "Already in your apps" } else if picked { "Click to unselect" } else { "Click to select" };
    resp.on_hover_text(tip).on_hover_cursor(if have { CursorIcon::Default } else { CursorIcon::PointingHand })
}

/// One portable app: icon, name, versions, and Install / Update / Open.
fn portable_card(ui: &mut egui::Ui, w: f32, k: usize, s: &portable::PState, icon: Option<&egui::TextureHandle>, dir: &Path) {
    let def = &portable::APPS[k];
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 78.0), Sense::click());
    let hovered = ui.rect_contains_pointer(rect);
    let p = ui.painter().clone();
    let stroke = Stroke::new(1.0, if hovered { Color32::from_rgb(56, 58, 66) } else { BORDER });
    p.rect(rect, CornerRadius::same(10), if hovered { RAISED } else { SURFACE }, stroke, StrokeKind::Inside);

    let icon_rect = Rect::from_min_size(rect.min + Vec2::new(12.0, 12.0), Vec2::splat(32.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(icon_rect));
    app_icon(&mut child, def.name, icon, 32.0);

    let tx = icon_rect.right() + 10.0;
    let clip = p.with_clip_rect(Rect::from_min_max(Pos2::new(tx, rect.top()), Pos2::new(rect.right() - 90.0, rect.bottom())));
    clip.text(Pos2::new(tx, rect.top() + 11.0), egui::Align2::LEFT_TOP, def.name, egui::FontId::proportional(13.5), TEXT);
    let (vt, vc) = match (&s.installed, &s.latest) {
        (None, _) => ("Looking…".to_string(), FAINT),
        (Some(None), Some(l)) => (format!("Not installed · v{}", l.ver), DIM),
        (Some(None), None) => ("Not installed".into(), DIM),
        (Some(Some(v)), Some(l)) if s.has_update() => (if v.is_empty() { format!("Version unknown → v{}", l.ver) } else { format!("v{v} → v{}", l.ver) }, BLUE),
        (Some(Some(v)), _) => (if v.is_empty() { "Installed".into() } else { format!("v{v}") }, DIM),
    };
    clip.text(Pos2::new(tx, rect.top() + 30.0), egui::Align2::LEFT_TOP, vt, egui::FontId::proportional(11.5), vc);

    // Status line: progress while working, else state.
    let srect = Rect::from_min_max(Pos2::new(tx, rect.bottom() - 28.0), Pos2::new(rect.right() - 12.0, rect.bottom() - 8.0));
    let mut st = ui.new_child(egui::UiBuilder::new().max_rect(srect).layout(Layout::left_to_right(Align::Center)));
    st.spacing_mut().item_spacing.x = 6.0;
    let bar_w = (srect.width() - 84.0).max(40.0);
    if let Some((what, prog)) = &s.work {
        match prog {
            Some(f) => {
                anim_bar(&mut st, Id::unique(("pbar", k)), *f, BLUE, Vec2::new(bar_w, 6.0), false);
                st.label(RichText::new(format!("{:.0}%", f * 100.0)).size(11.5).color(SOFT));
            }
            None => {
                anim_bar(&mut st, Id::unique(("pbar", k)), 0.0, ACCENT, Vec2::new(bar_w, 6.0), true);
                st.label(RichText::new(what).size(11.5).color(SOFT));
            }
        }
    } else if let Some(e) = &s.error {
        pill(&mut st, "Failed", RED).on_hover_text(e);
    } else if s.checking && s.latest.is_none() {
        st.add(egui::Spinner::new().size(12.0).color(DIM));
    } else {
        match &s.installed {
            Some(Some(_)) if s.has_update() => {
                pill(&mut st, "Update available", BLUE);
            }
            Some(Some(_)) => {
                pill(&mut st, "Up to date", GREEN);
            }
            _ => {
                st.add(egui::Label::new(RichText::new(def.desc).size(11.5).color(FAINT)).truncate());
            }
        }
    }

    // Action button, top right.
    let brect = Rect::from_min_size(Pos2::new(rect.right() - 82.0, rect.top() + 10.0), Vec2::new(70.0, 26.0));
    let mut b = ui.new_child(egui::UiBuilder::new().max_rect(brect).layout(Layout::right_to_left(Align::Center)));
    let free = s.work.is_none();
    let accent = |t: &str| egui::Button::new(RichText::new(t.to_string()).size(12.5).color(Color32::WHITE)).fill(ACCENT).min_size(Vec2::new(64.0, 24.0));
    match &s.installed {
        Some(Some(_)) if s.has_update() => {
            if b.add_enabled(free, accent("Update")).on_hover_text("Closes the app if it's open, replaces it with the new version and opens it again. Your settings stay.").clicked() {
                portable::install(k, dir.to_path_buf());
            }
        }
        Some(Some(_)) => {
            if b.add_enabled(free, secondary_small("Open")).clicked() {
                portable::launch(dir, k);
            }
        }
        Some(None) => {
            if b.add_enabled(free && s.latest.is_some(), accent("Install")).on_hover_text(format!("Installs into {}", dir.join(def.folder).display())).clicked() {
                portable::install(k, dir.to_path_buf());
            }
        }
        None => {}
    }

    let resp = resp.on_hover_text(format!("{}\ngithub.com/{}\nRight-click for more", def.desc, def.repo));
    resp.context_menu(|ui| {
        let exe = portable::exe_path(dir, k);
        if ui.add_enabled(exe.is_file(), egui::Button::new("Open")).clicked() {
            portable::launch(dir, k);
            ui.close();
        }
        if ui.add_enabled(dir.join(def.folder).is_dir(), egui::Button::new("Open folder")).clicked() {
            open(&dir.join(def.folder));
            ui.close();
        }
        if ui.button("GitHub page").clicked() {
            let _ = Command::new("explorer.exe").arg(format!("https://github.com/{}", def.repo)).spawn();
            ui.close();
        }
        if ui.add_enabled(free && s.installed.as_ref().is_some_and(|i| i.is_some()), egui::Button::new("Reinstall")).clicked() {
            portable::install(k, dir.to_path_buf());
            ui.close();
        }
    });
}

enum CardAct {
    None,
    Info,
    Remove,
}

/// One of your apps: icon, name, versions, status. The round tick selects it,
/// clicking the card opens its details, ✕ (on hover) removes it from the list.
fn my_app_card(ui: &mut egui::Ui, w: f32, i: usize, app: &AppDef, r: &mut Row, idle: bool, open: bool) -> CardAct {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, 78.0), Sense::click());
    let hovered = ui.rect_contains_pointer(rect);
    let (fill, mut stroke) = match (r.selected, hovered) {
        (true, _) => (ACCENT.gamma_multiply(0.10), Stroke::new(1.0, ACCENT.gamma_multiply(0.55))),
        (false, true) => (RAISED, Stroke::new(1.0, Color32::from_rgb(56, 58, 66))),
        _ => (SURFACE, Stroke::new(1.0, BORDER)),
    };
    if open {
        stroke = Stroke::new(1.5, ACCENT_SOFT);
    }
    let p = ui.painter().clone();
    p.rect(rect, CornerRadius::same(10), fill, stroke, StrokeKind::Inside);

    let icon_rect = Rect::from_min_size(rect.min + Vec2::new(12.0, 12.0), Vec2::splat(32.0));
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(icon_rect));
    app_icon(&mut child, &app.name, r.icon.as_ref(), 32.0);

    let tx = icon_rect.right() + 10.0;
    let clip = p.with_clip_rect(Rect::from_min_max(Pos2::new(tx, rect.top()), Pos2::new(rect.right() - 34.0, rect.bottom())));
    clip.text(Pos2::new(tx, rect.top() + 11.0), egui::Align2::LEFT_TOP, &app.name, egui::FontId::proportional(13.5), if open { ACCENT_SOFT } else { TEXT });
    let (vt, vc) = version_line(app, r);
    clip.text(Pos2::new(tx, rect.top() + 30.0), egui::Align2::LEFT_TOP, vt, egui::FontId::proportional(11.5), vc);

    // Status under the text: a pill, or a progress bar while working.
    let srect = Rect::from_min_max(Pos2::new(tx, rect.bottom() - 28.0), Pos2::new(rect.right() - 36.0, rect.bottom() - 8.0));
    let mut st = ui.new_child(egui::UiBuilder::new().max_rect(srect).layout(Layout::left_to_right(Align::Center)));
    st.spacing_mut().item_spacing.x = 6.0;
    status_cell(&mut st, i, app, r);

    let crect = Rect::from_center_size(Pos2::new(rect.right() - 20.0, rect.top() + 21.0), Vec2::splat(18.0));
    let mut c = ui.new_child(egui::UiBuilder::new().max_rect(crect));
    round_check(&mut c, &mut r.selected, idle);

    let mut act = CardAct::None;
    if hovered && idle {
        let xr = Rect::from_center_size(Pos2::new(rect.right() - 20.0, rect.bottom() - 18.0), Vec2::splat(22.0));
        let mut x = ui.new_child(egui::UiBuilder::new().max_rect(xr));
        let b = egui::Button::new(RichText::new("✕").size(11.0).color(DIM)).frame_when_inactive(false);
        if x.add(b).on_hover_text("Remove from your list").clicked() {
            act = CardAct::Remove;
        }
    }
    let resp = resp.on_hover_text(version_tip(app, r)).on_hover_cursor(CursorIcon::PointingHand);
    if resp.clicked() && matches!(act, CardAct::None) {
        act = CardAct::Info;
    }
    act
}

fn check_mark(p: &egui::Painter, c: Pos2, s: f32, color: Color32) {
    let st = Stroke::new(1.8, color);
    p.line_segment([c + Vec2::new(-s, 0.0), c + Vec2::new(-s * 0.3, s * 0.7)], st);
    p.line_segment([c + Vec2::new(-s * 0.3, s * 0.7), c + Vec2::new(s, -s * 0.7)], st);
}

/// Round checkbox: accent-filled with a white tick when on.
fn round_check(ui: &mut egui::Ui, on: &mut bool, enabled: bool) -> egui::Response {
    let (rect, mut resp) = ui.allocate_exact_size(Vec2::splat(18.0), if enabled { Sense::click() } else { Sense::hover() });
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let c = rect.center();
    let p = ui.painter();
    let alpha = if enabled { 1.0 } else { 0.45 };
    if *on {
        p.circle_filled(c, 8.0, ACCENT.gamma_multiply(alpha));
        check_mark(p, c, 3.6, Color32::WHITE.gamma_multiply(alpha));
    } else {
        let col = if resp.hovered() { SOFT } else { Color32::from_rgb(70, 73, 82) };
        p.circle_stroke(c, 7.5, Stroke::new(1.3, col.gamma_multiply(alpha)));
    }
    resp
}

// ---------------------------------------------------------------- widgets

fn level_color(l: Level) -> Color32 {
    match l {
        Level::Head => TEXT,
        Level::Info => SOFT,
        Level::Action => BLUE,
        Level::Ok => GREEN,
        Level::Warn => YELLOW,
        Level::Err => RED,
        Level::Dim => FAINT,
    }
}

fn ghost_small(text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.to_string()).size(12.0).color(DIM)).frame_when_inactive(false)
}

fn secondary(text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.to_string()).color(TEXT)).min_size(Vec2::new(0.0, 30.0))
}

fn secondary_small(text: &str) -> egui::Button<'static> {
    egui::Button::new(RichText::new(text.to_string()).size(12.5).color(TEXT)).min_size(Vec2::new(54.0, 24.0))
}

fn icon_button(ui: &mut egui::Ui, icon: &str, tip: &str) -> egui::Response {
    let b = egui::Button::new(RichText::new(icon.to_string()).size(17.0).color(SOFT)).frame_when_inactive(false).min_size(Vec2::new(36.0, 30.0));
    ui.add(b).on_hover_text(tip)
}

fn faint(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).color(FAINT));
}

/// Small coloured rounded label, painted to fit its text exactly.
fn pill(ui: &mut egui::Ui, text: &str, c: Color32) -> egui::Response {
    let galley = ui.painter().layout_no_wrap(text.to_string(), egui::FontId::proportional(11.5), c);
    let size = galley.size() + Vec2::new(16.0, 5.0);
    let (rect, resp) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(9), c.gamma_multiply(0.15));
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, c);
    resp
}

/// Rounded progress bar that eases to its value. `shimmer` adds a light band
/// sweeping across, for work with no percentage (installers, waiting).
fn anim_bar(ui: &mut egui::Ui, id: Id, frac: f32, color: Color32, size: Vec2, shimmer: bool) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let shown = ui.ctx().animate_value_with_time(id, frac.clamp(0.0, 1.0), 0.35);
    paint_bar(ui.painter(), rect, shown, color, shimmer, ui.ctx().input(|i| i.time));
    if shimmer {
        ui.ctx().request_repaint();
    }
}

fn paint_bar(p: &egui::Painter, rect: Rect, frac: f32, color: Color32, shimmer: bool, time: f64) {
    let r = CornerRadius::same((rect.height() / 2.0).min(127.0) as u8);
    p.rect_filled(rect, r, Color32::from_rgb(38, 40, 47));
    if frac > 0.0 {
        let w = (rect.width() * frac).max(rect.height());
        p.rect_filled(Rect::from_min_size(rect.min, Vec2::new(w, rect.height())), r, color);
    }
    if shimmer {
        let t = ((time % 1.2) / 1.2) as f32;
        let band = rect.width() * 0.35;
        let x = rect.left() - band + t * (rect.width() + band);
        let clip = p.with_clip_rect(rect);
        let band_rect = Rect::from_min_size(Pos2::new(x, rect.top()), Vec2::new(band, rect.height()));
        clip.rect_filled(band_rect, r, Color32::from_white_alpha(38));
    }
}

fn status_cell(ui: &mut egui::Ui, i: usize, app: &AppDef, r: &Row) {
    let id = Id::unique(("bar", i));
    let w = ui.available_width() - 6.0;
    match &r.phase {
        Some(Phase::Queued) => faint(ui, "Waiting"),
        Some(Phase::Checking) => {
            ui.add(egui::Spinner::new().size(12.0).color(DIM));
            faint(ui, "Checking");
        }
        Some(Phase::Downloading) => match r.progress {
            Some(p) => {
                let tip = if r.detail.is_empty() { String::new() } else { format!("{} · {:.1} MB/s", r.detail, r.speed) };
                anim_bar(ui, id, p, BLUE, Vec2::new(w - 40.0, 6.0), false);
                let pct = ui.label(RichText::new(format!("{:.0}%", p * 100.0)).size(11.5).color(SOFT));
                if !tip.is_empty() {
                    pct.on_hover_text(&tip);
                }
            }
            None => {
                // Server sent no file size: show how much has arrived instead.
                let mb = r.detail.split(' ').next().filter(|t| !t.is_empty()).map(|t| format!("{t} MB")).unwrap_or_else(|| "…".into());
                anim_bar(ui, id, 0.0, BLUE, Vec2::new(w - 58.0, 6.0), true);
                ui.label(RichText::new(mb).size(11.5).color(SOFT));
            }
        },
        Some(Phase::Installing) => {
            let p = r.progress.unwrap_or(1.0);
            anim_bar(ui, id, p, GREEN.gamma_multiply(0.8), Vec2::new(w - 64.0, 6.0), true);
            ui.label(RichText::new("Installing").size(11.5).color(GREEN));
        }
        Some(Phase::Copying) => {
            anim_bar(ui, id, r.progress.unwrap_or(0.0), ACCENT, Vec2::new(w - 54.0, 6.0), false);
            ui.label(RichText::new("Copying").size(11.5).color(SOFT));
        }
        Some(Phase::UpToDate) => {
            pill(ui, "Up to date", GREEN);
        }
        Some(Phase::Updated) => {
            pill(ui, "Downloaded", GREEN);
        }
        Some(Phase::Installed) => {
            pill(ui, "Installed", GREEN);
        }
        Some(Phase::Skipped(m)) => {
            pill(ui, "Skipped", DIM).on_hover_text(m);
        }
        Some(Phase::Failed(m)) => {
            pill(ui, "Failed", RED).on_hover_text(format!("{m}\nSee Activity for details"));
        }
        Some(Phase::Idle) | None => match &r.installed {
            None => faint(ui, "·"),
            Some(None) => {
                pill(ui, "Not installed", YELLOW);
            }
            Some(Some(_)) if r.app_outdated() => {
                pill(ui, "Update available", BLUE);
            }
            Some(Some(_)) if r.installer_outdated(app) => {
                pill(ui, "New installer", BLUE).on_hover_text("A newer installer is available to download");
            }
            Some(Some(_)) => {
                pill(ui, "Up to date", GREEN);
            }
        },
    }
}

fn shorten(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max {
        return s.to_string();
    }
    let tail: String = s.chars().skip(n - (max - 1)).collect();
    format!("…{tail}")
}

fn open(p: &Path) {
    let _ = Command::new("explorer.exe").arg(p).spawn();
}

fn setup_style(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\segoeui.ttf") {
        fonts.font_data.insert("segoe".into(), Arc::new(egui::FontData::from_owned(bytes)));
        fonts.families.entry(egui::FontFamily::Proportional).or_default().insert(0, "segoe".into());
    }
    // Segoe UI lacks some symbols (↻ ✎ ↗ ▾ ⌕ ✓): Segoe UI Symbol fills them in.
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\seguisym.ttf") {
        fonts.font_data.insert("symbols".into(), Arc::new(egui::FontData::from_owned(bytes)));
        let fam = fonts.families.entry(egui::FontFamily::Proportional).or_default();
        let at = fam.iter().position(|f| f == "segoe").map_or(0, |p| p + 1);
        fam.insert(at, "symbols".into());
    }
    if let Ok(bytes) = std::fs::read(r"C:\Windows\Fonts\CascadiaMono.ttf").or_else(|_| std::fs::read(r"C:\Windows\Fonts\consola.ttf")) {
        fonts.font_data.insert("mono".into(), Arc::new(egui::FontData::from_owned(bytes)));
        fonts.families.entry(egui::FontFamily::Monospace).or_default().insert(0, "mono".into());
    }
    ctx.set_fonts(fonts);

    ctx.set_theme(egui::Theme::Dark);
    ctx.style_mut_of(egui::Theme::Dark, |s| {
        use egui::{FontFamily, FontId, TextStyle};
        s.text_styles = [
            (TextStyle::Heading, FontId::new(18.0, FontFamily::Proportional)),
            (TextStyle::Body, FontId::new(13.5, FontFamily::Proportional)),
            (TextStyle::Button, FontId::new(13.5, FontFamily::Proportional)),
            (TextStyle::Small, FontId::new(11.5, FontFamily::Proportional)),
            (TextStyle::Monospace, FontId::new(11.5, FontFamily::Monospace)),
        ]
        .into();
        s.spacing.item_spacing = Vec2::new(8.0, 4.0);
        s.spacing.button_padding = Vec2::new(12.0, 4.0);
        s.spacing.interact_size.y = 24.0;
        s.animation_time = 0.12;

        let v = &mut s.visuals;
        v.panel_fill = BG;
        v.window_fill = RAISED;
        v.window_stroke = Stroke::new(1.0, BORDER);
        v.window_corner_radius = CornerRadius::same(10);
        v.window_shadow = egui::Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(110) };
        v.popup_shadow = egui::Shadow::NONE;
        v.extreme_bg_color = Color32::from_rgb(11, 12, 14);
        v.faint_bg_color = SURFACE;
        v.selection.bg_fill = ACCENT.gamma_multiply(0.6);
        v.selection.stroke = Stroke::new(1.0, ACCENT);
        v.hyperlink_color = BLUE;
        v.text_cursor.stroke = Stroke::new(1.5, ACCENT);

        let w = &mut v.widgets;
        w.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
        w.noninteractive.fg_stroke = Stroke::new(1.0, SOFT);
        for (st, bg) in [
            (&mut w.inactive, Color32::from_rgb(32, 33, 38)),
            (&mut w.hovered, Color32::from_rgb(42, 44, 51)),
            (&mut w.active, Color32::from_rgb(50, 52, 60)),
            (&mut w.open, Color32::from_rgb(42, 44, 51)),
        ] {
            st.bg_fill = bg;
            st.weak_bg_fill = bg;
            st.bg_stroke = Stroke::NONE;
            st.corner_radius = CornerRadius::same(7);
            st.expansion = 0.0;
        }
        w.inactive.fg_stroke = Stroke::new(1.0, SOFT);
        w.hovered.fg_stroke = Stroke::new(1.0, TEXT);
        w.active.fg_stroke = Stroke::new(1.0, TEXT);
    });
}

impl eframe::App for VibeApp {
    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        // Started quietly: eframe shows the window after painting the first
        // frame, so hide it on the one after that.
        if self.sized && self.start_hidden && tray::active() {
            self.start_hidden = false;
            tray::hide_main();
        }
        // eframe may restore an old saved window size that no longer fits the
        // screen, so set the fitted size and position on the first frame.
        if !self.sized {
            self.sized = true;
            updater::set_ui(ctx);
            portable::set_ui(ctx);
            if std::env::args().any(|a| a == "--updated") {
                self.push_log(Level::Ok, format!("Personal Installer was updated to version {}.", updater::VERSION));
            }
            // `--update-now`: check and install an app update without clicks.
            updater::check_at_start(std::env::args().any(|a| a == "--update-now"));
            let (size, pos) = crate::fit_to_screen();
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(size.into()));
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(pos.into()));
        }
        // Tray: needs the window handle, so it starts on the first frame.
        if !tray::active() {
            use raw_window_handle::{HasWindowHandle, RawWindowHandle};
            if let Ok(h) = frame.window_handle() {
                if let RawWindowHandle::Win32(w) = h.as_raw() {
                    tray::init(w.hwnd.get(), ctx.clone());
                    if self.start_hidden {
                        ctx.request_repaint();
                    }
                }
            }
        }
        // Closing hides to the tray (unless turned off, or quitting from the tray).
        if ctx.input(|i| i.viewport().close_requested()) && self.tray_mode && tray::active() && !tray::quitting() {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            tray::hide_main();
            if !self.told_tray {
                self.told_tray = true;
                tray::notify("Personal Installer is still running", "It checks for updates in the background. Right-click the tray icon to quit.");
            }
        }
        // Back from the tray: refresh if the last check is old.
        if tray::take_shown() && self.busy.is_none() && self.last_check.is_none_or(|t| t.elapsed().as_secs() > 600) {
            self.start(Job::Refresh(None));
        }
        while let Ok(ev) = self.rx.try_recv() {
            self.handle(ev);
        }
        self.log_update_state();
        // Keep "Last check: N min ago" fresh without busy redraws.
        ctx.request_repaint_after(std::time::Duration::from_secs(30));
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let win = ui.ctx().content_rect();
        let maximized = ui.ctx().input(|i| i.viewport().maximized.unwrap_or(false));

        // A maximized borderless window overhangs the screen on every side:
        // pad it so the title bar, buttons and footer stay fully visible.
        if maximized {
            let pad = crate::maximized_overhang_px() / ui.ctx().pixels_per_point();
            let edge = Frame::new().fill(BG);
            egui::Panel::top("pad_t").exact_size(pad).frame(edge).show(ui, |_| {});
            egui::Panel::bottom("pad_b").exact_size(pad).frame(edge).show(ui, |_| {});
            egui::Panel::left("pad_l").exact_size(pad).frame(edge).show(ui, |_| {});
            egui::Panel::right("pad_r").exact_size(pad).frame(edge).show(ui, |_| {});
        }

        egui::Panel::top("title")
            .exact_size(TITLE_H)
            .frame(Frame::new().fill(BG))
            .show(ui, |ui| self.title_bar(ui));

        // Thin overall progress line under the header.
        egui::Panel::top("overall").exact_size(2.0).frame(Frame::new().fill(BG)).show(ui, |ui| {
            let rect = ui.max_rect();
            if self.busy.is_some() {
                ui.painter().rect_filled(rect, CornerRadius::ZERO, BORDER);
            }
            let frac = match (&self.overall, self.busy) {
                (Some((d, t, _)), Some(_)) if *t > 0 => *d as f32 / *t as f32,
                (_, Some(_)) => 0.02,
                _ => 0.0,
            };
            let shown = ui.ctx().animate_value_with_time(Id::unique("overall_bar"), frac, 0.5);
            if self.busy.is_some() || shown > 0.001 {
                let fill = Rect::from_min_size(rect.min, Vec2::new(rect.width() * shown, rect.height()));
                ui.painter().rect_filled(fill, CornerRadius::ZERO, ACCENT);
                if self.busy.is_some() {
                    paint_bar(ui.painter(), rect, 0.0, Color32::TRANSPARENT, true, ui.ctx().input(|i| i.time));
                    ui.ctx().request_repaint();
                }
            }
        });

        let log_frame = Frame::new().fill(TITLE_BG).inner_margin(Margin { left: 8, right: 10, top: 4, bottom: 4 });
        if self.log_open {
            egui::Panel::bottom("log").resizable(true).default_size(140.0).min_size(70.0).frame(log_frame).show(ui, |ui| self.log_panel(ui));
        } else {
            egui::Panel::bottom("log_min").resizable(false).frame(log_frame).show(ui, |ui| self.log_panel(ui));
        }

        if let Some(i) = self.info.filter(|&i| i < self.apps.len()) {
            egui::Panel::right("info")
                .exact_size(300.0)
                .resizable(false)
                .frame(Frame::new().fill(SURFACE).stroke(Stroke::new(1.0, BORDER)).inner_margin(Margin::symmetric(14, 12)))
                .show(ui, |ui| self.info_panel(ui, i));
        }
        egui::CentralPanel::default()
            .frame(Frame::new().fill(BG).inner_margin(Margin { left: 14, right: 14, top: 8, bottom: 6 }))
            .show(ui, |ui| {
                self.list_header(ui);
                ui.add_space(6.0);
                if self.view == View::Browse {
                    self.browse_page(ui);
                } else if self.view == View::Mic {
                    self.mic_page(ui);
                } else if self.view == View::Portable {
                    self.portable_page(ui);
                } else if self.apps.is_empty() {
                    ui.add_space(60.0);
                    ui.vertical_centered(|ui| {
                        ui.label(RichText::new("Pick the apps you want").size(18.0).color(TEXT));
                        ui.label(RichText::new("Personal Installer keeps them downloaded, installed and up to date.").color(DIM));
                        ui.add_space(10.0);
                        let b = egui::Button::new(RichText::new("Browse apps").color(Color32::WHITE)).fill(ACCENT).min_size(Vec2::new(140.0, 34.0));
                        if ui.add(b).clicked() {
                            self.view = View::Browse;
                        }
                    });
                } else {
                    self.select_row(ui);
                    ui.add_space(6.0);
                    self.app_grid(ui);
                }
            });

        let ctx = ui.ctx().clone();
        self.dialogs(&ctx);

        // A 1px outline replaces the system border (Windows 10 draws none for us).
        if !maximized {
            ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::unique("outline")))
                .rect_stroke(win, CornerRadius::ZERO, Stroke::new(1.0, Color32::from_rgb(52, 54, 62)), StrokeKind::Inside);
        }
        resize_edges(&ctx, win);
    }

    fn save(&mut self, storage: &mut dyn eframe::Storage) {
        eframe::set_value(
            storage,
            "settings",
            &Settings {
                dir: Some(self.dir.to_string_lossy().into_owned()),
                force: self.force,
                log_open: self.log_open,
                tray: self.tray_mode,
                auto_check: self.auto_check,
                auto_update: self.auto_update,
                mic_dir: self.mic_dir.as_ref().map(|d| d.to_string_lossy().into_owned()),
                portable_dir: Some(self.portable_dir.to_string_lossy().into_owned()),
                unticked: self.apps.iter().zip(&self.rows).filter(|(_, r)| !r.selected).map(|(a, _)| a.id.clone()).collect(),
            },
        );
    }

    /// Only our own settings are saved, not egui's window layout.
    fn persist_egui_memory(&self) -> bool {
        false
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        tray::shutdown();
    }
}

fn kv(ui: &mut egui::Ui, k: &str, v: &str, c: Color32) {
    ui.label(RichText::new(k).size(12.0).color(FAINT));
    ui.label(RichText::new(v).size(12.5).color(c));
    ui.end_row();
}

fn section(ui: &mut egui::Ui, title: &str) {
    ui.label(RichText::new(title).size(10.5).color(FAINT));
    ui.add_space(2.0);
}

/// One quiet line under the app name: what you have and what's new.
fn version_line(app: &AppDef, r: &Row) -> (String, Color32) {
    let latest = r.latest.as_deref();
    match &r.installed {
        None => ("Checking…".into(), FAINT),
        Some(None) => (
            match (r.local_ver.as_deref(), latest) {
                (Some(v), _) => format!("Not installed · installer {v} ready"),
                (None, Some(l)) => format!("Not installed · {l} available"),
                _ => "Not installed".into(),
            },
            DIM,
        ),
        Some(Some(v)) if r.app_outdated() => (format!("{v}  →  {}", latest.unwrap_or("?")), BLUE),
        Some(Some(v)) if app.store => (format!("{v} · Microsoft Store"), DIM),
        Some(Some(v)) => (v.clone(), DIM),
    }
}

fn version_tip(app: &AppDef, r: &Row) -> String {
    let show = |v: Option<&str>| v.unwrap_or("—").to_string();
    let installed = match &r.installed {
        Some(Some(v)) => v.clone(),
        Some(None) => "not installed".into(),
        None => "…".into(),
    };
    let folder = if app.store { "Store app".into() } else { show(r.local_ver.as_deref()) };
    format!(
        "Installed: {installed}
In folder: {folder}
Latest: {}

Click for details, release notes and rollback",
        show(r.latest.as_deref())
    )
}

/// (name, what it does, on by default) - mirrors Apply-Mic-Filter.ps1.
const MIC_CHAIN: [(&str, &str, bool); 8] = [
    ("Noise Suppression", "removes background noise (RNNoise)", true),
    ("Expander", "lowers room noise and breaths between words", true),
    ("Noise Gate", "off by default, for noisy rooms", false),
    ("TDR Nova", "dynamic EQ: clean lows, clear voice, soft S sounds", true),
    ("TDR Kotelnikov", "smooth, even loudness", true),
    ("TDR VOS SlickEQ", "warm analog tone", true),
    ("Gain", "+10 dB", true),
    ("Limiter", "never clips (-1 dB ceiling)", true),
];

fn status_chip(ui: &mut egui::Ui, label: &str, ok: Option<bool>) {
    let (fg, bg, mark) = match ok {
        Some(true) => (GREEN, GREEN.gamma_multiply(0.14), "✓"),
        Some(false) => (DIM, RAISED, "–"),
        None => (FAINT, RAISED, "…"),
    };
    let text = format!("{mark}  {label}");
    let galley = ui.painter().layout_no_wrap(text, egui::FontId::proportional(12.0), fg);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(galley.size().x + 18.0, 24.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(12), bg);
    ui.painter().galley(Pos2::new(rect.left() + 9.0, rect.center().y - galley.size().y / 2.0), galley, fg);
}

/// Microphone drawn with shapes on an accent tile.
fn mic_glyph(ui: &mut egui::Ui, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same((size * 0.28) as u8), ACCENT.gamma_multiply(0.22));
    let c = rect.center();
    let s = size / 44.0;
    let body = Rect::from_center_size(c - Vec2::new(0.0, 4.0 * s), Vec2::new(10.0 * s, 17.0 * s));
    p.rect_filled(body, CornerRadius::same((5.0 * s) as u8), ACCENT_SOFT);
    let st = Stroke::new(2.0 * s, ACCENT_SOFT);
    let r = 9.0 * s;
    let cc = c - Vec2::new(0.0, 2.0 * s);
    let pts: Vec<Pos2> = (0..=16).map(|k| {
        let a = std::f32::consts::PI * (k as f32 / 16.0);
        cc + Vec2::new(-r * a.cos(), r * a.sin())
    }).collect();
    p.add(egui::Shape::line(pts, st));
    p.line_segment([cc + Vec2::new(0.0, r), cc + Vec2::new(0.0, r + 5.0 * s)], st);
    p.line_segment([cc + Vec2::new(-5.0 * s, r + 5.0 * s), cc + Vec2::new(5.0 * s, r + 5.0 * s)], st);
}
