mod server;
mod syntax;
mod theme;
mod views;

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, Sense, Stroke};
use server::Live;
use std::{collections::{HashMap, HashSet}, fs, path::{Path, PathBuf}, process::Command, sync::{atomic::Ordering, mpsc, Arc}, thread, time::{Duration, Instant, SystemTime}};
use theme::Mode;

struct Tab { path: PathBuf, text: String, dirty: bool, diff: Option<views::Diff> }

#[derive(Clone, Copy, PartialEq)]
enum View { Files, Git, Settings }

struct App {
    root: PathBuf,
    expanded: HashSet<PathBuf>,
    view: View,
    sidebar: bool,
    panel: bool,
    picker: Option<PathBuf>,
    prompt: Option<(views::Op, PathBuf, String)>,
    top: PathBuf,
    marks: HashMap<PathBuf, char>,
    settings_open: bool,
    tick: Instant,
    tabs: Vec<Tab>,
    active: usize,
    reveal: bool,
    cursor: (usize, usize),
    mode: Mode,
    font: f32,
    hidden: bool,
    stamp: Option<SystemTime>,
    live: Arc<Live>,
    server: Option<(Arc<tiny_http::Server>, u16)>,
    message: String,
    discard: Option<Vec<(String, char)>>,
    zoom: f32,
    log: String,
    status: String,
    repo: bool,
    branch: String,
    changes: Vec<views::Change>,
    job: Option<mpsc::Receiver<(String, bool, bool)>>,
    close_armed: Option<PathBuf>,
    quit_armed: bool,
}

fn config() -> PathBuf { theme::home().join(".config/qedit/settings.json") }

fn name(p: &Path) -> String { p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned()) }

fn ext(p: &Path) -> String { p.extension().map_or(String::new(), |e| e.to_string_lossy().to_lowercase()) }

fn badge(p: &Path) -> (&'static str, Color32) {
    match ext(p).as_str() {
        "py" => ("Py", Color32::from_rgb(77, 150, 210)),
        "html" | "htm" => ("<>", Color32::from_rgb(227, 110, 60)),
        "css" => ("#", Color32::from_rgb(90, 140, 240)),
        "js" | "mjs" | "ts" => ("JS", Color32::from_rgb(210, 180, 40)),
        "json" => ("{}", Color32::from_rgb(200, 170, 70)),
        "md" => ("M↓", Color32::from_rgb(90, 165, 220)),
        _ => ("≡", Color32::GRAY),
    }
}

fn row(ui: &mut egui::Ui, depth: usize, chevron: Option<bool>, path: &Path, label: &str, selected: bool, tint: Option<Color32>) -> egui::Response {
    let (rect, res) = ui.allocate_exact_size(vec2(ui.available_width().max(200.0), 22.0), Sense::click());
    let v = ui.visuals();
    if selected || res.hovered() {
        ui.painter().rect_filled(rect, 4.0, if selected { v.selection.bg_fill } else { v.faint_bg_color });
    }
    let x = rect.left() + 8.0 + depth as f32 * 12.0;
    let y = rect.center().y;
    let (icon, color) = match chevron {
        Some(open) => (if open { "⏷" } else { "⏵" }, v.text_color()),
        None => badge(path),
    };
    ui.painter().text(pos2(x + 7.0, y), Align2::CENTER_CENTER, icon, FontId::monospace(11.0), color);
    ui.painter().text(pos2(x + 20.0, y), Align2::LEFT_CENTER, label, FontId::proportional(13.5), tint.unwrap_or(v.text_color()));
    res
}

fn activity(ui: &mut egui::Ui, view: View, selected: bool, tip: &str) -> bool {
    let (rect, res) = ui.allocate_exact_size(vec2(48.0, 46.0), Sense::click());
    let v = ui.visuals();
    let color = if selected || res.hovered() { v.text_color() } else { v.text_color().gamma_multiply(0.45) };
    let s = Stroke::new(1.6_f32, color);
    let (p, c) = (ui.painter(), rect.center());
    if selected {
        p.rect_filled(Rect::from_min_size(rect.min, vec2(2.0, 46.0)), 0.0, v.selection.stroke.color);
    }
    match view {
        View::Files => {
            p.rect_stroke(Rect::from_center_size(c + vec2(3.0, -3.0), vec2(13.0, 17.0)), 2.0, s);
            p.rect_stroke(Rect::from_center_size(c + vec2(-3.0, 3.0), vec2(13.0, 17.0)), 2.0, s);
        }
        View::Git => {
            let (a, b, d) = (c + vec2(-6.0, -8.0), c + vec2(-6.0, 8.0), c + vec2(7.0, -4.0));
            for q in [a, b, d] { p.circle_stroke(q, 3.0, s); }
            p.line_segment([a + vec2(0.0, 3.0), b - vec2(0.0, 3.0)], s);
            p.line_segment([d + vec2(0.0, 3.0), b + vec2(3.0, -2.0)], s);
        }
        View::Settings => {
            p.circle_stroke(c, 6.5, s);
            p.circle_stroke(c, 2.5, s);
            for i in 0..8 {
                let a = i as f32 * std::f32::consts::FRAC_PI_4;
                let dir = vec2(a.cos(), a.sin());
                p.line_segment([c + dir * 7.0, c + dir * 10.5], Stroke::new(2.5_f32, color));
            }
        }
    }
    res.on_hover_text(tip).clicked()
}

impl App {
    fn new(cc: &eframe::CreationContext) -> Self {
        let arg = std::env::args().nth(1).map(PathBuf::from);
        let file = arg.clone().filter(|a| a.is_file());
        let saved: serde_json::Value = fs::read_to_string(config()).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        let last = saved["folder"].as_str().map(PathBuf::from).filter(|p| p.is_dir());
        let remember = arg.as_ref().is_some_and(|a| a.is_dir());
        let dir = match arg {
            Some(a) if a.is_dir() => a,
            Some(a) => a.parent().filter(|p| !p.as_os_str().is_empty()).map_or_else(|| ".".into(), Path::to_path_buf),
            None => last.unwrap_or_else(theme::home),
        };
        let root = dir.canonicalize().unwrap_or_else(|_| theme::home());
        let mode = theme::MODES.iter().find(|m| saved["theme"] == m.1).map_or(Mode::Dark, |m| m.0);
        theme::apply(&cc.egui_ctx, mode);
        let mut app = App {
            root, expanded: HashSet::new(), view: View::Files, sidebar: true, panel: false, picker: None, prompt: None, top: PathBuf::new(), marks: HashMap::new(), settings_open: false, tick: Instant::now(),
            tabs: Vec::new(), active: 0, reveal: false, cursor: (1, 1), mode,
            font: saved["font"].as_f64().unwrap_or(14.0) as f32, hidden: saved["hidden"].as_bool().unwrap_or(true),
            stamp: theme::dux_stamp(), live: Arc::new(Live::default()), server: None,
            message: String::new(), discard: None, zoom: 1.0, log: String::new(), status: String::new(),
            repo: false, branch: String::new(), changes: Vec::new(), job: None, close_armed: None, quit_armed: false,
        };
        app.zoom = saved["zoom"].as_f64().unwrap_or(1.0) as f32;
        cc.egui_ctx.set_zoom_factor(app.zoom);
        if remember { app.store(); }
        app.refresh();
        if let Some(f) = file { app.open(f); }
        app
    }

    fn store(&self) {
        let label = theme::MODES.iter().find(|m| m.0 == self.mode).map_or("Dark", |m| m.1);
        let json = serde_json::json!({ "theme": label, "font": self.font, "hidden": self.hidden, "folder": self.root, "zoom": self.zoom });
        if let Some(dir) = config().parent() {
            let _ = fs::create_dir_all(dir).and_then(|_| fs::write(config(), json.to_string()));
        }
    }

    fn query(&self, args: &[&str]) -> Option<String> {
        let o = Command::new("git").args(args).current_dir(&self.root).output().ok()?;
        o.status.success().then(|| String::from_utf8_lossy(&o.stdout).into_owned())
    }

    fn bump(&self) { self.live.version.fetch_add(1, Ordering::Relaxed); }

    fn open(&mut self, path: PathBuf) {
        let path = path.canonicalize().unwrap_or(path);
        self.reveal = true;
        if let Some(i) = self.tabs.iter().position(|t| t.path == path && t.diff.is_none()) { self.active = i; return; }
        match fs::read_to_string(&path) {
            Ok(text) => { self.tabs.push(Tab { path, text, dirty: false, diff: None }); self.active = self.tabs.len() - 1; self.status.clear(); }
            Err(_) => self.status = format!("Cannot open {}: binary or unreadable", name(&path)),
        }
    }

    fn save(&mut self) {
        let Some(t) = self.tabs.get_mut(self.active) else { return };
        if t.diff.is_some() { return; }
        match fs::write(&t.path, &t.text) {
            Ok(()) => { t.dirty = false; self.status = format!("Saved {}", name(&t.path)); }
            Err(e) => self.status = format!("Save failed: {e}"),
        }
        self.bump();
        self.refresh();
    }

    fn close(&mut self, i: usize) {
        let path = self.tabs[i].path.clone();
        if self.tabs[i].dirty && self.close_armed.as_ref() != Some(&path) {
            self.status = "Unsaved changes. Close again to discard".into();
            self.close_armed = Some(path);
            return;
        }
        self.tabs.remove(i);
        if let Ok(mut b) = self.live.buffers.lock() { b.remove(&path); }
        if i < self.active { self.active -= 1; }
        self.active = self.active.min(self.tabs.len().saturating_sub(1));
        self.bump();
    }

    fn git(&mut self, ctx: &egui::Context, steps: Vec<Vec<String>>) {
        let (tx, rx) = mpsc::channel();
        let (root, ctx) = (self.root.clone(), ctx.clone());
        self.job = Some(rx);
        thread::spawn(move || {
            let (mut out, mut ok) = (String::new(), true);
            let committed = steps.iter().any(|a| a[0] == "commit");
            let show = steps.iter().any(|a| a[0] == "log");
            for args in steps {
                out += &format!("$ git {}\n", args.join(" "));
                match Command::new("git").args(&args).current_dir(&root).env("GIT_TERMINAL_PROMPT", "0").output() {
                    Ok(o) => {
                        out += &String::from_utf8_lossy(&o.stdout);
                        out += &String::from_utf8_lossy(&o.stderr);
                        if !o.status.success() { ok = false; break; }
                    }
                    Err(e) => { out += &e.to_string(); ok = false; break; }
                }
            }
            let _ = tx.send((out, ok && committed, show || !ok));
            ctx.request_repaint();
        });
    }

    fn set_root(&mut self, p: PathBuf) {
        self.stop_server();
        self.root = p;
        self.store();
        self.expanded.clear();
        self.view = View::Files;
        self.refresh();
    }

    fn go_live(&mut self) {
        if self.server.is_none() { self.server = server::start(self.root.clone(), self.live.clone()); }
        let Some((_, port)) = &self.server else { self.status = "Server failed to start".into(); return };
        let page = self.tabs.get(self.active)
            .and_then(|t| t.path.strip_prefix(&self.root).ok())
            .map_or(String::new(), |p| p.to_string_lossy().replace('%', "%25").replace(' ', "%20").replace('#', "%23").replace('?', "%3F"));
        let url = format!("http://127.0.0.1:{port}/{page}");
        match Command::new("xdg-open").arg(&url).spawn() {
            Ok(mut child) => { self.status = url; thread::spawn(move || child.wait()); }
            Err(e) => self.status = format!("Open {url} manually ({e})"),
        }
    }

    fn stop_server(&mut self) {
        if let Some((s, _)) = self.server.take() { s.unblock(); }
    }

    fn folder_picker(&mut self, ctx: &egui::Context) {
        let Some(mut dir) = self.picker.take() else { return };
        let (mut shown, mut chosen) = (true, false);
        egui::Window::new("Open Folder").open(&mut shown).collapsible(false).resizable(false).anchor(Align2::CENTER_TOP, vec2(0.0, 60.0)).show(ctx, |ui| {
            ui.set_width(460.0);
            ui.monospace(dir.display().to_string());
            if ui.button("Open this folder").clicked() { chosen = true; }
            ui.separator();
            egui::ScrollArea::vertical().max_height(360.0).auto_shrink(false).show(ui, |ui| {
                let mut subs: Vec<PathBuf> = fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path())
                    .filter(|p| p.is_dir() && (self.hidden || !name(p).starts_with('.'))).collect();
                subs.sort();
                if row(ui, 0, Some(false), &dir, "..", false, None).clicked() { dir.pop(); }
                for p in subs {
                    if row(ui, 0, Some(false), &p, &name(&p), false, None).clicked() { dir = p; }
                }
            });
        });
        if chosen { self.set_root(dir); } else if shown { self.picker = Some(dir); }
    }

    fn tab_bar(&mut self, ui: &mut egui::Ui) {
        let (mut select, mut closing) = (None, None);
        egui::ScrollArea::horizontal().id_salt("tabs").scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                for (i, t) in self.tabs.iter().enumerate() {
                    let v = ui.visuals().clone();
                    let label = if t.diff.is_some() { format!("{} (diff)", name(&t.path)) } else { name(&t.path) };
                    let galley = ui.painter().layout_no_wrap(label, FontId::proportional(13.5), v.text_color());
                    let (rect, res) = ui.allocate_exact_size(vec2(galley.size().x + 62.0, 35.0), Sense::click());
                    let on = i == self.active;
                    ui.painter().rect_filled(rect, 0.0, if on { v.faint_bg_color } else { v.extreme_bg_color });
                    if on { ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(rect.width(), 1.5)), 0.0, v.selection.stroke.color); }
                    let (icon, color) = badge(&t.path);
                    ui.painter().text(pos2(rect.left() + 16.0, rect.center().y), Align2::CENTER_CENTER, icon, FontId::monospace(11.0), color);
                    ui.painter().galley(pos2(rect.left() + 30.0, rect.center().y - galley.size().y / 2.0), galley, v.text_color());
                    let cross = Rect::from_center_size(pos2(rect.right() - 15.0, rect.center().y), vec2(20.0, 20.0));
                    let over = res.hovered() && ui.rect_contains_pointer(cross);
                    if over { ui.painter().rect_filled(cross, 4.0, v.selection.bg_fill); }
                    if t.dirty && !over { ui.painter().circle_filled(cross.center(), 4.5, v.text_color()); }
                    else { ui.painter().text(cross.center(), Align2::CENTER_CENTER, "×", FontId::proportional(15.0), v.text_color()); }
                    let hit = res.clicked() && res.interact_pointer_pos().is_some_and(|p| cross.expand(3.0).contains(p));
                    if hit || res.middle_clicked() { closing = Some(i); } else if res.clicked() { select = Some(i); }
                    if on && self.reveal { res.scroll_to_me(None); }
                }
            });
        });
        self.reveal = false;
        if let Some(i) = select { self.active = i; }
        if let Some(i) = closing { self.close(i); }
    }

    fn editor(&mut self, ui: &mut egui::Ui) {
        let (dark, color, size) = (self.mode.dark(), ui.visuals().text_color(), self.font);
        let Some(t) = self.tabs.get_mut(self.active) else {
            ui.centered_and_justified(|ui| { ui.weak("QEdit\n\nCtrl+O  Open Folder\nCtrl+S  Save\nCtrl+B  Sidebar\nCtrl+J  Output"); });
            return;
        };
        let kind = ext(&t.path);
        if let Some(d) = &t.diff { views::show_diff(ui, d, &kind, dark, size); return; }
        let cursor = &mut self.cursor;
        let mut changed = false;
        egui::ScrollArea::both().id_salt(&t.path).auto_shrink(false).show(ui, |ui| {
            ui.horizontal_top(|ui| {
                let numbers: Vec<String> = (1..=t.text.split('\n').count()).map(|n| format!("{n:>5}")).collect();
                ui.vertical(|ui| {
                    ui.add_space(2.0);
                    ui.add(egui::Label::new(egui::RichText::new(numbers.join("\n")).font(FontId::monospace(size)).weak()).extend());
                });
                ui.add_space(8.0);
                let mut layouter = |ui: &egui::Ui, s: &str, _: f32| {
                    let job = syntax::highlight(s, &kind, dark, color, size);
                    ui.fonts(|f| f.layout_job(job))
                };
                let out = egui::TextEdit::multiline(&mut t.text).code_editor().frame(false)
                    .desired_width(f32::INFINITY).desired_rows(40).layouter(&mut layouter).show(ui);
                changed = out.response.changed();
                if let Some(r) = out.cursor_range { *cursor = (r.primary.pcursor.paragraph + 1, r.primary.pcursor.offset + 1); }
            });
        });
        if changed { t.dirty = true; self.quit_armed = false; self.close_armed = None; }
        let stale = self.live.buffers.lock().map_or(false, |mut b| {
            if b.get(&t.path) == Some(&t.text) { false } else { b.insert(t.path.clone(), t.text.clone()); true }
        });
        if stale { self.bump(); }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_centered(|ui| {
            if self.repo && ui.button(format!("Branch: {}  {}±", self.branch, self.changes.len())).clicked() { self.view = View::Git; self.sidebar = true; self.settings_open = false; }
            if ui.selectable_label(self.panel, "Output").clicked() { self.panel = !self.panel; }
            ui.weak(&self.status);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let kind = self.tabs.get(self.active).map(|t| ext(&t.path));
                if let Some((_, port)) = &self.server {
                    if ui.button(format!("⏹ Port {port}")).clicked() { self.stop_server(); }
                }
                if matches!(kind.as_deref(), Some("html" | "htm")) && ui.button("▶ Go Live").clicked() { self.go_live(); }
                if let Some(k) = kind {
                    ui.weak(k.to_uppercase());
                    ui.weak(format!("Ln {}, Col {}", self.cursor.0, self.cursor.1));
                }
            });
        });
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        if let Some((out, committed, show)) = self.job.as_ref().and_then(|r| r.try_recv().ok()) {
            self.log = out;
            if committed { self.message.clear(); }
            if show { self.panel = true; }
            self.job = None;
            for t in self.tabs.iter_mut().filter(|t| !t.dirty && t.diff.is_none()) {
                if let Ok(s) = fs::read_to_string(&t.path) { t.text = s; }
                if let Ok(mut b) = self.live.buffers.lock() { b.remove(&t.path); }
            }
            self.bump();
            self.refresh();
            self.reload_diffs();
        }
        if self.job.is_none() && self.tick.elapsed() > Duration::from_secs(3) {
            self.tick = Instant::now();
            self.refresh();
        }
        if (ctx.zoom_factor() - self.zoom).abs() > 0.001 {
            self.zoom = ctx.zoom_factor();
            self.store();
        }
        if self.mode.dux() && theme::dux_stamp() != self.stamp {
            self.stamp = theme::dux_stamp();
            theme::apply(ctx, self.mode);
        }
        ctx.request_repaint_after(Duration::from_secs(1));
        if ctx.input(|i| i.viewport().close_requested()) && !self.quit_armed && self.tabs.iter().any(|t| t.dirty) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.status = "Unsaved changes. Close the window again to discard".into();
            self.quit_armed = true;
        }
        let key = |k| ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, k));
        if key(egui::Key::S) { self.save(); }
        if key(egui::Key::O) { self.picker = Some(self.root.clone()); }
        if key(egui::Key::B) { self.sidebar = !self.sidebar; }
        if key(egui::Key::J) { self.panel = !self.panel; }

        let style = ctx.style();
        let v = &style.visuals;
        let side = egui::Frame::none().fill(v.panel_fill);
        let main = egui::Frame::none().fill(v.extreme_bg_color);

        egui::TopBottomPanel::bottom("status").exact_height(26.0).frame(side.inner_margin(egui::Margin::symmetric(8.0, 1.0))).show(ctx, |ui| self.status_bar(ui));
        egui::SidePanel::left("activity").exact_width(48.0).resizable(false).frame(side).show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (view, tip) in [(View::Files, "Explorer"), (View::Git, "Source Control"), (View::Settings, "Settings")] {
                let on = if view == View::Settings { self.settings_open } else { !self.settings_open && self.sidebar && self.view == view };
                if activity(ui, view, on, tip) {
                    if view == View::Settings { self.settings_open = !self.settings_open; }
                    else {
                        self.sidebar = !on;
                        self.view = view;
                        self.settings_open = false;
                    }
                }
            }
        });
        if self.sidebar && !self.settings_open {
            egui::SidePanel::left("side").default_width(270.0).width_range(200.0..=500.0).show_separator_line(false).frame(side.inner_margin(egui::Margin::same(8.0))).show(ctx, |ui| {
                if self.view == View::Git { self.source_control(ui) } else { self.explorer(ui) }
            });
        }
        if self.panel {
            egui::TopBottomPanel::bottom("output").resizable(true).default_height(180.0).frame(main.inner_margin(egui::Margin::same(8.0))).show(ctx, |ui| {
                ui.strong("OUTPUT");
                egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| { ui.monospace(&self.log); });
            });
        }
        let (base, card) = (v.panel_fill, v.extreme_bg_color);
        egui::CentralPanel::default().frame(egui::Frame::none().fill(base).inner_margin(egui::Margin { left: 0.0, right: 6.0, top: 6.0, bottom: 0.0 })).show(ctx, |ui| {
            egui::Frame::none().fill(card).rounding(12.0).inner_margin(egui::Margin::same(6.0)).show(ui, |ui| {
                ui.set_min_size(ui.available_size());
                if self.settings_open {
                    egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.settings_page(ui));
                } else {
                    if !self.tabs.is_empty() { self.tab_bar(ui); ui.separator(); }
                    self.editor(ui);
                }
            });
        });
        self.prompt_window(ctx);
        self.discard_window(ctx);
        self.folder_picker(ctx);
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_app_id("qedit").with_inner_size([1200.0, 780.0]),
        ..Default::default()
    };
    eframe::run_native("QEdit", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}
