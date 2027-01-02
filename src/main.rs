mod search;
mod format;
mod preview;
mod server;
mod shapes;
mod settings;
mod syntax;
mod theme;
mod views;
mod git_view;
mod gutter;
mod icons;
mod ui;

use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, Sense};
use egui_material3::{ButtonSize, ColorRole, IconButtonSize, MaterialButton, MaterialIconButton};
use server::Live;
use std::{collections::{HashMap, HashSet}, fs, path::{Path, PathBuf}, process::Command, sync::{atomic::Ordering, mpsc, Arc}, thread, time::{Duration, Instant, SystemTime}};
use theme::Mode;

struct Tab { path: PathBuf, text: String, dirty: bool, diff: Option<views::Diff> }

#[derive(Clone, Copy, PartialEq)]
enum View { Files, Search, Git, Settings }

struct App {
    root: PathBuf,
    recent: Vec<PathBuf>,
    switch_armed: Option<PathBuf>,
    picked: Option<PathBuf>,
    trash_ask: Option<PathBuf>,
    expanded: HashSet<PathBuf>,
    view: View,
    sidebar: bool,
    panel: bool,
    dialog: Option<mpsc::Receiver<Option<PathBuf>>>,
    gutter: gutter::Gutter,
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
    accent: Color32,
    search: search::Search,
    selection: Option<(usize, usize)>,
    formatting: Option<format::Job>,
    previews: HashSet<PathBuf>,
    markdown: egui_commonmark::CommonMarkCache,
    font: f32,
    hidden: bool,
    stamp: Option<SystemTime>,
    live: Arc<Live>,
    server: Option<(Arc<tiny_http::Server>, u16)>,
    message: String,
    discard: Option<Vec<(String, char)>>,
    scm: git_view::Scm,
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

const RECENT: usize = 8;

fn pretty(p: &Path) -> String {
    let parent = p.parent().map_or(String::new(), |d| d.strip_prefix(theme::home()).map_or_else(|_| d.display().to_string(), |r| Path::new("~").join(r).display().to_string()));
    format!("{}  ·  {}", name(p), parent.trim_end_matches('/'))
}

fn badge(p: &Path) -> (&'static str, Color32) {
    match ext(p).as_str() {
        "py" => ("Py", Color32::from_rgb(77, 150, 210)),
        "html" | "htm" => ("<>", Color32::from_rgb(227, 110, 60)),
        "css" => ("#", Color32::from_rgb(90, 140, 240)),
        "js" | "mjs" | "ts" => ("JS", Color32::from_rgb(210, 180, 40)),
        "json" => ("{}", Color32::from_rgb(200, 170, 70)),
        "md" => ("MD", Color32::from_rgb(90, 165, 220)),
        _ => ("≡", Color32::GRAY),
    }
}

fn row(ui: &mut egui::Ui, depth: usize, chevron: Option<bool>, path: &Path, label: &str, selected: bool, tint: Option<Color32>) -> egui::Response {
    let (rect, res) = ui.allocate_exact_size(vec2(ui.available_width().max(200.0), 28.0), Sense::click());
    ui::state(ui, &res, rect, 10, selected);
    if selected {
        let mark = Rect::from_center_size(pos2(rect.left() + 3.0, rect.center().y), vec2(3.0, 14.0));
        ui.painter().rect_filled(mark, 2, ui::color(ui, ColorRole::Primary));
    }
    let v = ui.visuals();
    let x = rect.left() + 8.0 + depth as f32 * 12.0;
    let y = rect.center().y;
    let (icon, color) = match chevron {
        Some(open) => (if open { icons::KEYBOARD_ARROW_DOWN } else { icons::CHEVRON_RIGHT }, v.text_color()),
        None => badge(path),
    };
    ui.painter().text(pos2(x + 7.0, y), Align2::CENTER_CENTER, icon, if chevron.is_some() { icons::font(17.0) } else { FontId::monospace(11.0) }, color);
    ui.painter().text(pos2(x + 20.0, y), Align2::LEFT_CENTER, label, FontId::proportional(13.5), tint.unwrap_or(v.text_color()));
    res
}

fn activity(ui: &mut egui::Ui, view: View, selected: bool, tip: &str) -> bool {
    let icon = match view { View::Files => "folder_copy", View::Search => "search", View::Git => "fork_right", View::Settings => "settings" };
    let button = if selected { MaterialIconButton::filled_tonal(icon) } else { MaterialIconButton::standard(icon) };
    ui.vertical_centered(|ui| ui.add(button.size(IconButtonSize::Small).label(tip)).on_hover_text(tip).clicked()).inner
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
        icons::install(&cc.egui_ctx);
        egui_extras::install_image_loaders(&cc.egui_ctx);
        let accent = saved["accent"].as_str().and_then(|s| Color32::from_hex(s).ok()).unwrap_or(theme::ACCENT);
        theme::apply(&cc.egui_ctx, mode, accent);
        let recent = saved["recent"].as_array().map_or_else(Vec::new, |list| list.iter().filter_map(|v| v.as_str().map(PathBuf::from)).filter(|p| p.is_dir()).take(RECENT).collect());
        let mut app = App {
            recent, switch_armed: None, picked: None, trash_ask: None, root, expanded: HashSet::new(), view: View::Files, sidebar: true, panel: false, dialog: None, gutter: Default::default(), prompt: None, top: PathBuf::new(), marks: HashMap::new(), settings_open: false, tick: Instant::now(),
            tabs: Vec::new(), active: 0, reveal: false, cursor: (1, 1), mode, accent, search: Default::default(), selection: None, formatting: None, previews: HashSet::new(), markdown: Default::default(),
            font: saved["font"].as_f64().unwrap_or(14.0) as f32, hidden: saved["hidden"].as_bool().unwrap_or(true),
            stamp: theme::dux_stamp(), live: Arc::new(Live::default()), server: None,
            message: String::new(), discard: None, scm: Default::default(), zoom: 1.0, log: String::new(), status: String::new(),
            repo: false, branch: String::new(), changes: Vec::new(), job: None, close_armed: None, quit_armed: false,
        };
        app.zoom = saved["zoom"].as_f64().unwrap_or(1.0) as f32;
        cc.egui_ctx.set_zoom_factor(app.zoom);
        if remember || app.recent.is_empty() { app.push_recent(); app.store(); }
        app.refresh();
        if let Some(f) = file { app.open(f); }
        app
    }

    fn store(&self) {
        let label = theme::MODES.iter().find(|m| m.0 == self.mode).map_or("Dark", |m| m.1);
        let json = serde_json::json!({ "theme": label, "font": self.font, "hidden": self.hidden, "folder": self.root, "recent": self.recent, "zoom": self.zoom, "accent": format!("#{:02x}{:02x}{:02x}", self.accent.r(), self.accent.g(), self.accent.b()) });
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
            Ok(()) => { t.dirty = false; self.status = format!("Saved {}", name(&t.path)); self.search.revision += 1; }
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

    fn push_recent(&mut self) {
        let root = self.root.clone();
        self.recent.retain(|p| *p != root);
        self.recent.insert(0, root);
        self.recent.truncate(RECENT);
    }

    fn set_root(&mut self, p: PathBuf) {
        let p = p.canonicalize().unwrap_or(p);
        if p == self.root { self.view = View::Files; return; }
        if self.tabs.iter().any(|t| t.dirty) && self.switch_armed.as_ref() != Some(&p) {
            self.status = "Unsaved changes. Open the project again to discard them".into();
            self.switch_armed = Some(p);
            return;
        }
        self.stop_server();
        self.search.release();
        self.search = Default::default();
        self.gutter = Default::default();
        self.scm = Default::default();
        self.tabs.clear();
        self.active = 0;
        self.selection = None;
        self.previews.clear();
        self.formatting = None;
        self.job = None;
        self.prompt = None;
        self.discard = None;
        self.close_armed = None;
        self.switch_armed = None;
        self.picked = None;
        self.trash_ask = None;
        self.quit_armed = false;
        self.cursor = (1, 1);
        self.message.clear();
        self.log.clear();
        self.status.clear();
        self.root = p;
        self.push_recent();
        self.store();
        self.expanded.clear();
        self.view = View::Files;
        self.settings_open = false;
        self.refresh();
    }

    fn recent_pick(&mut self, ctx: &egui::Context, res: &egui::Response) {
        let list: Vec<PathBuf> = self.recent.iter().filter(|p| **p != self.root && p.is_dir()).cloned().collect();
        let labels: Vec<String> = list.iter().map(|p| pretty(p)).collect();
        let mut items = vec![("Open Folder…", true)];
        items.extend(labels.iter().map(|l| (l.as_str(), true)));
        match ui::dropdown(ctx, res, &items) {
            Some(0) => self.pick(ctx, true),
            Some(i) => self.set_root(list[i - 1].clone()),
            None => {}
        }
    }

    fn go_live(&mut self) {
        if self.server.is_none() { self.server = server::start(self.root.clone(), self.live.clone()); }
        if let Ok(mut b) = self.live.buffers.lock() {
            for t in self.tabs.iter().filter(|t| t.dirty) { b.insert(t.path.clone(), t.text.clone()); }
        }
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
        if let Ok(mut b) = self.live.buffers.lock() { *b = HashMap::new(); }
    }

    fn pick(&mut self, ctx: &egui::Context, folder: bool) {
        if self.dialog.is_some() { return; }
        let (tx, rx) = mpsc::channel();
        let (root, ctx) = (self.root.clone(), ctx.clone());
        self.dialog = Some(rx);
        thread::spawn(move || {
            let dialog = rfd::FileDialog::new().set_directory(root);
            let _ = tx.send(if folder { dialog.pick_folder() } else { dialog.pick_file() });
            ctx.request_repaint();
        });
    }

    fn tab_bar(&mut self, ui: &mut egui::Ui) {
        let (mut select, mut closing, mut action) = (None, None, None);
        egui::ScrollArea::horizontal().id_salt("tabs").scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                for (i, t) in self.tabs.iter().enumerate() {
                    let v = ui.visuals().clone();
                    let label = if t.diff.is_some() { format!("{} (diff)", name(&t.path)) } else { name(&t.path) };
                    let galley = ui.painter().layout_no_wrap(label, FontId::proportional(13.5), v.text_color());
                    let (rect, res) = ui.allocate_exact_size(vec2(galley.size().x + 62.0, 34.0), Sense::click());
                    let on = i == self.active;
                    ui::state(ui, &res, rect, 12, on);
                    let (icon, color) = badge(&t.path);
                    ui.painter().text(pos2(rect.left() + 16.0, rect.center().y), Align2::CENTER_CENTER, icon, FontId::monospace(11.0), color);
                    ui.painter().galley(pos2(rect.left() + 30.0, rect.center().y - galley.size().y / 2.0), galley, v.text_color());
                    let cross = Rect::from_center_size(pos2(rect.right() - 16.0, rect.center().y), vec2(20.0, 20.0));
                    let over = res.hovered() && ui.rect_contains_pointer(cross);
                    if over { ui.painter().rect_filled(cross, 10, v.text_color().gamma_multiply(0.14)); }
                    if t.dirty && !over { ui.painter().circle_filled(cross.center(), 4.0, v.selection.stroke.color); }
                    else if on || res.hovered() { ui.painter().text(cross.center(), Align2::CENTER_CENTER, icons::CLOSE, icons::font(15.0), v.text_color()); }
                    let hit = res.clicked() && res.interact_pointer_pos().is_some_and(|p| cross.expand(3.0).contains(p));
                    if hit || res.middle_clicked() { closing = Some(i); } else if res.clicked() { select = Some(i); }
                    if on && self.reveal { res.scroll_to_me(None); }
                    const ITEMS: [&str; 6] = ["Close", "Close Others", "Close to the Right", "Close All", "Copy Path", "Reveal in Explorer"];
                    if let Some(k) = ui::context(&res, &ITEMS.map(|item| (item, true))) { action = Some((ITEMS[k], i)); }
                }
            });
        });
        self.reveal = false;
        if let Some(i) = select { self.active = i; }
        if let Some(i) = closing { self.close(i); }
        if let Some((item, i)) = action { self.tab_action(ui, item, i); }
    }

    fn tab_action(&mut self, ui: &egui::Ui, item: &str, i: usize) {
        let Some(path) = self.tabs.get(i).map(|t| t.path.clone()) else { return };
        match item {
            "Close" => self.close(i),
            "Copy Path" => ui.ctx().copy_text(path.display().to_string()),
            "Reveal in Explorer" => {
                for dir in path.ancestors().skip(1).take_while(|d| *d != self.root) { self.expanded.insert(dir.to_path_buf()); }
                self.view = View::Files;
                self.sidebar = true;
                self.active = i;
            }
            _ => {
                let current = self.tabs.get(self.active).map(|t| (t.path.clone(), t.diff.is_some()));
                let mut n = 0;
                self.tabs.retain(|t| {
                    let keep = t.dirty || (item == "Close Others" && n == i) || (item == "Close to the Right" && n <= i);
                    n += 1;
                    keep
                });
                self.active = current.and_then(|c| self.tabs.iter().position(|t| t.path == c.0 && t.diff.is_some() == c.1))
                    .unwrap_or(self.tabs.len().saturating_sub(1));
                self.tabs.shrink_to_fit();
                if let Ok(mut b) = self.live.buffers.lock() { b.retain(|p, _| self.tabs.iter().any(|t| t.path == *p)); }
                if self.tabs.iter().any(|t| t.dirty) { self.status = "Unsaved tabs were kept open".into(); }
                self.bump();
            }
        }
    }

    fn editor(&mut self, ui: &mut egui::Ui) {
        if self.previewing() {
            egui::Frame::NONE.inner_margin(egui::Margin::same(12)).show(ui, |ui| self.show_preview(ui));
            return;
        }
        self.find_widget(ui);
        self.update_gutter();
        let target = self.reveal_target(ui.ctx());
        let marks = &self.gutter.marks;
        let (dark, color, size) = (self.mode.dark(), ui.visuals().text_color(), self.font);
        if self.tabs.get(self.active).is_none() {
            let list: Vec<PathBuf> = self.recent.iter().filter(|p| **p != self.root && p.is_dir()).take(5).cloned().collect();
            let mut open = None;
            ui.vertical_centered(|ui| {
                ui.add_space((ui.available_height() / 2.0 - 260.0).max(16.0));
                ui.add(egui::Image::new(egui::include_image!("../assets/qedit.svg")).fit_to_exact_size(vec2(160.0, 160.0)));
                ui.add_space(20.0);
                ui.weak("Ctrl+O  Open Folder\nCtrl+S  Save\nCtrl+F  Find\nCtrl+H  Replace\nCtrl+Shift+F  Search in Files\nShift+Alt+F  Format\nCtrl+B  Sidebar\nCtrl+J  Output");
                if !list.is_empty() {
                    ui.add_space(20.0);
                    ui.strong("Recent projects");
                    for path in &list {
                        if ui.add(MaterialButton::text(pretty(path)).size(ButtonSize::ExtraSmall).leading_icon("folder_open")).clicked() { open = Some(path.clone()); }
                    }
                }
            });
            if let Some(path) = open { self.set_root(path); }
            return;
        }
        let Some(t) = self.tabs.get_mut(self.active) else { return };
        let kind = ext(&t.path);
        if let Some(d) = &t.diff { views::show_diff(ui, d, &kind, dark, size); return; }
        let cursor = &mut self.cursor;
        let mut changed = false;
        let mut format = None;
        let selection = &mut self.selection;
        let formattable = format::supported(&kind);
        let bars = ui.available_rect_before_wrap().shrink2(vec2(18.0, 3.0));
        let area = egui::ScrollArea::both().id_salt(&t.path).scroll_bar_rect(bars).auto_shrink(false).show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.add_space(6.0);
                let numbers: Vec<String> = (1..=t.text.split('\n').count()).map(|n| format!("{n:>5}")).collect();
                ui.vertical(|ui| {
                    ui.add_space(2.0);
                    ui.add(egui::Label::new(egui::RichText::new(numbers.join("\n")).font(FontId::monospace(size)).weak()).extend());
                });
                ui.add_space(8.0);
                let mut layouter = |ui: &egui::Ui, s: &dyn egui::TextBuffer, _: f32| {
                    let job = syntax::highlight(s.as_str(), &kind, dark, color, size);
                    ui.fonts_mut(|f| f.layout_job(job))
                };
                let secondary = ui.input(|i| i.pointer.secondary_down() || i.pointer.secondary_released() || i.pointer.button_pressed(egui::PointerButton::Secondary));
                let mut out = egui::TextEdit::multiline(&mut t.text).id(search::Search::id(&t.path)).code_editor().frame(egui::Frame::NONE)
                    .desired_width(f32::INFINITY).desired_rows(40).layouter(&mut layouter).show(ui);
                changed = out.response.changed();
                if !secondary || changed {
                    *selection = out.state.cursor.char_range()
                        .map(|r| (r.primary.index.0.min(r.secondary.index.0), r.primary.index.0.max(r.secondary.index.0)))
                        .filter(|(a, b)| a != b);
                } else if let Some((a, b)) = *selection {
                    out.state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::new(a), egui::text::CCursor::new(b))));
                    out.state.clone().store(ui.ctx(), out.response.id);
                    ui.ctx().request_repaint();
                }
                let items = [("Format Selection", formattable && selection.is_some()), ("Format File  (Shift+Alt+F)", formattable)];
                if let Some(k) = ui::context(&out.response.response, &items) { format = Some(k == 0); }
                gutter::side(ui.painter(), out.galley_pos, &out.galley, marks);
                if out.response.dragged() {
                    if let Some(p) = ui.input(|i| i.pointer.latest_pos()) {
                        let view = ui.clip_rect();
                        let push = |at: f32, low: f32, high: f32| (low + 32.0 - at).clamp(0.0, 48.0) - (at - high + 32.0).clamp(0.0, 48.0);
                        let delta = vec2(push(p.x, view.left(), view.right()), push(p.y, view.top(), view.bottom()));
                        if delta != egui::Vec2::ZERO {
                            ui.scroll_with_delta_animation(delta * 0.5, egui::style::ScrollAnimation::none());
                            ui.ctx().request_repaint();
                        }
                    }
                }
                let leftward = ui.input(|i| i.key_pressed(egui::Key::Home) || i.key_pressed(egui::Key::ArrowLeft));
                if leftward && out.response.has_focus() {
                    if let Some(r) = out.cursor_range {
                        let index = r.primary.index.0;
                        if index == 0 || t.text.chars().nth(index - 1) == Some('\n') {
                            ui.scroll_with_delta_animation(vec2(1.0e7, 0.0), egui::style::ScrollAnimation::none());
                        }
                    }
                }
                self.search.paint(ui, &out.galley, out.galley_pos, &t.text, target);
                if let Some(r) = out.cursor_range {
                    let (mut line, mut col) = (1, 1);
                    for c in t.text.chars().take(r.primary.index.0) {
                        if c == '\n' { line += 1; col = 1; } else { col += 1; }
                    }
                    *cursor = (line, col);
                }
            });
        });
        gutter::overview(ui, area.inner_rect, marks, t.text.split('\n').count());
        if changed { ui.ctx().request_repaint(); }
        if changed { t.dirty = true; self.quit_armed = false; self.close_armed = None; }
        let stale = self.server.is_some() && self.live.buffers.lock().map_or(false, |mut b| {
            if b.get(&t.path) == Some(&t.text) { false } else { b.insert(t.path.clone(), t.text.clone()); true }
        });
        if stale { self.bump(); }
        if let Some(only) = format { self.start_format(ui.ctx(), only); }
    }

    fn status_bar(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            if self.repo && ui::chip(ui, &format!("{} {}  {}±  {}{} {}{}", icons::CALL_SPLIT, self.branch, self.changes.len(), icons::ARROW_DOWNWARD, self.scm.behind, icons::ARROW_UPWARD, self.scm.ahead), false).clicked() { self.view = View::Git; self.sidebar = true; self.settings_open = false; }
            if ui::chip(ui, "Output", self.panel).clicked() { self.panel = !self.panel; }
            ui.weak(egui::RichText::new(&self.status).size(12.5));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let kind = self.tabs.get(self.active).map(|t| ext(&t.path));
                if let Some((_, port)) = &self.server {
                    if ui::chip(ui, &format!("{} Stop :{port}", icons::STOP), true).clicked() { self.stop_server(); }
                } else if matches!(kind.as_deref(), Some("html" | "htm")) && ui::chip(ui, &format!("{} Go Live", icons::PLAY_ARROW), false).clicked() {
                    self.go_live();
                }
                if kind.as_deref() == Some("md") {
                    let previewing = self.previewing();
                    if ui::chip(ui, if previewing { "Source" } else { "Preview" }, true).clicked() { self.toggle_preview(); }
                }
                if let Some(k) = kind {
                    ui.weak(egui::RichText::new(k.to_uppercase()).size(12.5));
                    ui.weak(egui::RichText::new(format!("Ln {}, Col {}", self.cursor.0, self.cursor.1)).size(12.5));
                }
            });
        });
    }
}

impl eframe::App for App {
    fn ui(&mut self, root: &mut egui::Ui, _: &mut eframe::Frame) {
        let context = root.ctx().clone();
        let ctx = &context;
        if self.view != View::Search { self.search.release(); }
        if let Some(result) = self.dialog.as_ref().and_then(|r| r.try_recv().ok()) {
            self.dialog = None;
            match result {
                Some(p) if p.is_dir() => self.set_root(p),
                Some(p) => { self.settings_open = false; self.open(p); }
                None => {}
            }
        }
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
            theme::apply(ctx, self.mode, self.accent);
        }
        ctx.request_repaint_after(Duration::from_secs(1));
        if ctx.input(|i| i.viewport().close_requested()) && !self.quit_armed && self.tabs.iter().any(|t| t.dirty) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.status = "Unsaved changes. Close the window again to discard".into();
            self.quit_armed = true;
        }
        let key = |k| ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, k));
        let shifted = |k| ctx.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND | egui::Modifiers::SHIFT, k));
        if ctx.input(|i| i.modifiers.shift) {
            if shifted(egui::Key::F) || shifted(egui::Key::H) { self.open_search(); }
        }
        if key(egui::Key::F) { self.open_find(ctx, false); }
        if key(egui::Key::H) { self.open_find(ctx, true); }
        if self.search.open && !self.settings_open && self.prompt.is_none() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) { self.close_find(ctx); }
        self.finish_format();
        if !self.settings_open && !self.previewing() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::ALT | egui::Modifiers::SHIFT, egui::Key::F)) { self.start_format(ctx, false); }
        if key(egui::Key::S) { self.save(); }
        let browsing = self.sidebar && !self.settings_open && matches!(self.view, View::Files) && self.prompt.is_none() && self.trash_ask.is_none() && ctx.memory(|m| m.focused().is_none());
        if browsing && self.picked.is_some() && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Delete)) { self.trash_ask = self.picked.clone(); }
        if key(egui::Key::O) { self.pick(ctx, true); }
        if key(egui::Key::B) { self.sidebar = !self.sidebar; }
        if key(egui::Key::J) { self.panel = !self.panel; }

        let style = ctx.global_style();
        let v = &style.visuals;
        let side = egui::Frame::new().fill(v.panel_fill);
        let (base, card) = (v.panel_fill, v.extreme_bg_color);

        root.painter().rect_filled(root.max_rect(), 0, base);
        egui::Panel::bottom("status").exact_size(30.0).show_separator_line(false).frame(side.inner_margin(egui::Margin::symmetric(12, 2))).show(root, |ui| self.status_bar(ui));
        egui::Panel::left("activity").exact_size(56.0).resizable(false).show_separator_line(false).frame(side).show(root, |ui| {
            ui.spacing_mut().item_spacing.y = 4.0;
            ui.add_space(8.0);
            for (view, tip) in [(View::Files, "Files"), (View::Search, "Search"), (View::Git, "Git"), (View::Settings, "Settings")] {
                let on = if view == View::Settings { self.settings_open } else { !self.settings_open && self.sidebar && self.view == view };
                if activity(ui, view, on, tip) {
                    if view == View::Settings { self.settings_open = !self.settings_open; }
                    else {
                        self.sidebar = !on;
                        self.view = view;
                        self.settings_open = false;
                        self.search.global_focus = view == View::Search;
                    }
                }
            }
        });
        if self.sidebar && !self.settings_open {
            egui::Panel::left("side").default_size(270.0).size_range(200.0..=500.0).show_separator_line(false).frame(side.inner_margin(egui::Margin::same(8))).show(root, |ui| {
                match self.view {
                    View::Git => self.source_control(ui),
                    View::Search => self.search_panel(ui),
                    _ => self.explorer(ui),
                }
            });
        }
        if self.panel {
            let outer = side.inner_margin(egui::Margin { left: 0, right: 8, top: 0, bottom: 2 });
            egui::Panel::bottom("output").resizable(true).default_size(180.0).show_separator_line(false).frame(outer).show(root, |ui| {
                egui::Frame::new().fill(card).corner_radius(20).inner_margin(egui::Margin::same(14)).show(ui, |ui| {
                    ui.strong("OUTPUT");
                    egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| { ui.monospace(&self.log); });
                });
            });
        }
        let margin = egui::Margin { left: 0, right: 8, top: 8, bottom: 4 };
        egui::CentralPanel::default().frame(egui::Frame::new().fill(base).inner_margin(margin)).show(root, |ui| {
            let area = ui.available_rect_before_wrap();
            ui.painter().rect_filled(area, 20, card);
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(area).layout(egui::Layout::top_down(egui::Align::Min)));
            inner.set_clip_rect(area.intersect(ui.clip_rect()));
            let ui_painter = ui.painter().clone();
            let ui = &mut inner;
            if self.settings_open {
                egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| self.settings_page(ui));
            } else {
                if !self.tabs.is_empty() {
                    egui::Frame::NONE.inner_margin(egui::Margin { left: 8, right: 8, top: 8, bottom: 0 }).show(ui, |ui| self.tab_bar(ui));
                }
                self.editor(ui);
            }
            ui::round_corners(&ui_painter, area, 20.0, base);
        });
        self.prompt_window(ctx);
        self.discard_window(ctx);
        self.trash_window(ctx);
    }
}

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_app_id("qedit").with_inner_size([1200.0, 780.0]),
        ..Default::default()
    };
    eframe::run_native("QEdit", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}
