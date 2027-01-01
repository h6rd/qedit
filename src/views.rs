use super::{badge, name, row, theme, App, Tab};
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, RichText, Sense, Stroke};
use std::{collections::HashMap, fs, path::{Path, PathBuf}, process::Command};

pub struct Change { pub rel: String, pub code: char, pub staged: bool }
pub struct Line { left: Option<(usize, String)>, right: Option<(usize, String)>, changed: bool }
pub struct Diff { pub rows: Vec<Line>, pub rel: String, pub code: char, pub staged: bool }

#[derive(Clone, Copy)]
pub enum Op { File, Folder, Rename, Tag }

pub fn tint(code: char) -> Color32 {
    match code {
        'U' | 'A' => Color32::from_rgb(90, 175, 110),
        'D' | '!' => Color32::from_rgb(220, 90, 90),
        _ => Color32::from_rgb(200, 160, 70),
    }
}

fn parse_status(raw: &str) -> Vec<Change> {
    let mut out = Vec::new();
    let mut parts = raw.split('\0');
    while let Some(entry) = parts.next() {
        let (Some(xy), Some(rel)) = (entry.get(..2), entry.get(3..)) else { continue };
        let mut c = xy.chars();
        let (x, y) = (c.next().unwrap_or(' '), c.next().unwrap_or(' '));
        if x == 'R' || x == 'C' { parts.next(); }
        let mut push = |code, staged| out.push(Change { rel: rel.into(), code, staged });
        if x == '?' { push('U', false); continue; }
        if x == 'U' || y == 'U' || xy == "AA" || xy == "DD" { push('!', false); continue; }
        if x != ' ' { push(x, true); }
        if y != ' ' { push(y, false); }
    }
    out
}

fn parse_diff(raw: &str) -> Vec<Line> {
    fn flush(rows: &mut Vec<Line>, a: &mut Vec<(usize, String)>, b: &mut Vec<(usize, String)>) {
        let n = a.len().max(b.len());
        let (mut a, mut b) = (a.drain(..), b.drain(..));
        for _ in 0..n { rows.push(Line { left: a.next(), right: b.next(), changed: true }); }
    }
    let (mut rows, mut a, mut b) = (Vec::new(), Vec::new(), Vec::new());
    let (mut l, mut r, mut body) = (0, 0, false);
    for line in raw.lines() {
        if line.starts_with("@@") {
            let mut nums = line.split(' ').skip(1).take(2).map(|s| s[1..].split(',').next().and_then(|n| n.parse::<usize>().ok()).unwrap_or(1));
            l = nums.next().unwrap_or(1);
            r = nums.next().unwrap_or(1);
            body = true;
        } else if line.starts_with("diff ") {
            body = false;
        } else if body {
            let text = line.get(1..).unwrap_or("").replace('\t', "    ");
            match line.chars().next() {
                Some('-') => { a.push((l, text)); l += 1; }
                Some('+') => { b.push((r, text)); r += 1; }
                Some('\\') => {}
                _ => {
                    flush(&mut rows, &mut a, &mut b);
                    rows.push(Line { left: Some((l, text.clone())), right: Some((r, text)), changed: false });
                    l += 1;
                    r += 1;
                }
            }
        }
    }
    flush(&mut rows, &mut a, &mut b);
    rows
}

pub fn show_diff(ui: &mut egui::Ui, d: &Diff, kind: &str, dark: bool, size: f32) {
    ui.weak(format!("{}  ·  {}", d.rel, if d.staged { "HEAD ↔ Staged" } else { "Index ↔ Working Tree" }));
    if d.rows.is_empty() { ui.label("No text differences"); return; }
    let color = ui.visuals().text_color();
    ui.spacing_mut().item_spacing.y = 0.0;
    egui::ScrollArea::vertical().auto_shrink(false).show_rows(ui, size + 6.0, d.rows.len(), |ui, range| {
        for row in &d.rows[range] {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), size + 6.0), Sense::hover());
            let half = rect.width() / 2.0;
            for (i, side, hue) in [(0.0, &row.left, 'D'), (1.0, &row.right, 'A')] {
                let cell = Rect::from_min_size(rect.min + vec2(i * half, 0.0), vec2(half - 2.0, rect.height()));
                let p = ui.painter().with_clip_rect(cell.intersect(ui.clip_rect()));
                if row.changed {
                    p.rect_filled(cell, 0.0, if side.is_some() { tint(hue).gamma_multiply(0.22) } else { ui.visuals().faint_bg_color.gamma_multiply(0.5) });
                }
                let Some((n, text)) = side else { continue };
                p.text(pos2(cell.left() + 42.0, cell.center().y), Align2::RIGHT_CENTER, n, FontId::monospace(size - 2.0), color.gamma_multiply(0.45));
                let galley = ui.fonts(|f| f.layout_job(super::syntax::highlight(text, kind, dark, color, size)));
                p.galley(pos2(cell.left() + 52.0, cell.top() + 3.0), galley, color);
            }
        }
    });
}

fn menu(ui: &mut egui::Ui, path: &Path, root: bool, act: &mut Option<(&'static str, PathBuf)>) {
    ui.set_min_width(180.0);
    let items: &[&str] = if root { &["New File", "New Folder", "Open Folder", "Copy Path"] } else { &["New File", "New Folder", "Rename", "Copy Path", "Move to Trash"] };
    for item in items.iter().copied() {
        if ui.add(egui::Button::new(item).frame(false)).clicked() {
            *act = Some((item, path.to_path_buf()));
            ui.close_menu();
        }
    }
}

impl App {
    pub(super) fn refresh(&mut self) {
        let top = self.query(&["rev-parse", "--show-toplevel"]);
        self.repo = top.is_some();
        self.top = top.map_or_else(|| self.root.clone(), |s| PathBuf::from(s.trim_end()));
        self.changes = parse_status(&self.query(&["status", "--porcelain", "-z", "-uall"]).unwrap_or_default());
        self.branch = self.query(&["branch", "--show-current"]).unwrap_or_default().trim().into();
        let mut marks = HashMap::new();
        for c in &self.changes {
            let path = self.top.join(&c.rel);
            for dir in path.ancestors().skip(1).take_while(|d| *d != self.top) { marks.entry(dir.to_path_buf()).or_insert('•'); }
            marks.insert(path, c.code);
        }
        self.marks = marks;
    }

    fn build_diff(&self, rel: String, code: char, staged: bool) -> Diff {
        let rows = if code == 'U' {
            fs::read_to_string(self.top.join(&rel)).unwrap_or_default().lines().enumerate()
                .map(|(i, s)| Line { left: None, right: Some((i + 1, s.replace('\t', "    "))), changed: true }).collect()
        } else {
            let spec = format!(":(top){rel}");
            let mut args = vec!["diff", "--no-color", "--no-ext-diff", "-U1000000"];
            if staged { args.push("--cached"); }
            args.extend(["--", &spec]);
            parse_diff(&self.query(&args).unwrap_or_default())
        };
        Diff { rows, rel, code, staged }
    }

    pub(super) fn reload_diffs(&mut self) {
        for i in 0..self.tabs.len() {
            let Some((rel, code, staged)) = self.tabs[i].diff.as_ref().map(|d| (d.rel.clone(), d.code, d.staged)) else { continue };
            self.tabs[i].diff = Some(self.build_diff(rel, code, staged));
        }
    }

    fn open_diff(&mut self, rel: String, code: char, staged: bool) {
        let path = self.top.join(&rel);
        let diff = self.build_diff(rel, code, staged);
        match self.tabs.iter().position(|t| t.path == path && t.diff.as_ref().is_some_and(|d| d.staged == staged)) {
            Some(i) => { self.tabs[i].diff = Some(diff); self.active = i; }
            None => { self.tabs.push(Tab { path, text: String::new(), dirty: false, diff: Some(diff) }); self.active = self.tabs.len() - 1; }
        }
        self.reveal = true;
        self.settings_open = false;
    }

    fn tree(&mut self, ui: &mut egui::Ui, dir: &Path, depth: usize, clicked: &mut Option<PathBuf>, act: &mut Option<(&'static str, PathBuf)>) {
        let Ok(read) = fs::read_dir(dir) else { return };
        let mut items: Vec<(bool, String, PathBuf)> = read.flatten()
            .map(|e| (!e.path().is_dir(), e.file_name().to_string_lossy().into_owned(), e.path()))
            .filter(|x| x.1 != ".git" && (self.hidden || !x.1.starts_with('.')))
            .collect();
        items.sort_by_key(|x| (x.0, x.1.to_lowercase()));
        for (is_file, label, path) in items {
            let open = self.expanded.contains(&path);
            let selected = self.tabs.get(self.active).is_some_and(|t| t.path == path);
            let mark = self.marks.get(&path).copied();
            let res = row(ui, depth, (!is_file).then_some(open), &path, &label, selected, mark.map(tint));
            let end = pos2(res.rect.left() + ui.clip_rect().width().min(res.rect.width()) - 12.0, res.rect.center().y);
            if self.tabs.iter().any(|t| t.dirty && t.path == path) {
                ui.painter().circle_filled(end - vec2(18.0, 0.0), 4.0, ui.visuals().text_color());
            }
            if let Some(c) = mark { ui.painter().text(end, Align2::CENTER_CENTER, c, FontId::proportional(13.0), tint(c)); }
            if res.clicked() {
                if is_file { *clicked = Some(path.clone()); }
                else if !self.expanded.remove(&path) { self.expanded.insert(path.clone()); }
            }
            res.context_menu(|ui| menu(ui, &path, false, act));
            if !is_file && open { self.tree(ui, &path, depth + 1, clicked, act); }
        }
    }

    pub(super) fn explorer(&mut self, ui: &mut egui::Ui) {
        let root = self.root.clone();
        let (mut clicked, mut act) = (None, None);
        ui.horizontal(|ui| {
            ui.strong(name(&root).to_uppercase());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.menu_button("…", |ui| menu(ui, &root, true, &mut act));
            });
        });
        egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            self.tree(ui, &root, 0, &mut clicked, &mut act);
            let rest = ui.allocate_response(ui.available_size().max(vec2(100.0, 80.0)), Sense::click());
            rest.context_menu(|ui| menu(ui, &root, true, &mut act));
        });
        if let Some(p) = clicked { self.settings_open = false; self.open(p); }
        let Some((what, path)) = act else { return };
        let dir = if path.is_dir() { path.clone() } else { path.parent().unwrap_or(&root).to_path_buf() };
        match what {
            "New File" => self.prompt = Some((Op::File, dir, String::new())),
            "New Folder" => self.prompt = Some((Op::Folder, dir, String::new())),
            "Rename" => self.prompt = Some((Op::Rename, path.clone(), name(&path))),
            "Open Folder" => self.picker = Some(root),
            "Copy Path" => ui.output_mut(|o| o.copied_text = path.display().to_string()),
            _ => match Command::new("gio").arg("trash").arg(&path).status() {
                Ok(s) if s.success() => {
                    self.tabs.retain(|t| t.dirty || !t.path.starts_with(&path));
                    self.active = self.active.min(self.tabs.len().saturating_sub(1));
                    if let Ok(mut b) = self.live.buffers.lock() { b.retain(|p, _| !p.starts_with(&path)); }
                    self.bump();
                    self.refresh();
                }
                _ => self.status = "Move to Trash failed (gio)".into(),
            },
        }
    }

    pub(super) fn prompt_window(&mut self, ctx: &egui::Context) {
        let Some((op, base, mut text)) = self.prompt.take() else { return };
        let title = match op { Op::File => "New File", Op::Folder => "New Folder", Op::Rename => "Rename", Op::Tag => "Create Tag" };
        let (mut done, mut cancel) = (false, false);
        egui::Window::new(title).collapsible(false).resizable(false).anchor(Align2::CENTER_TOP, vec2(0.0, 80.0)).show(ctx, |ui| {
            let f = ui.add(egui::TextEdit::singleline(&mut text).desired_width(340.0).hint_text("Enter to confirm, Esc to cancel"));
            if f.lost_focus() {
                if ui.input(|i| i.key_pressed(egui::Key::Enter)) { done = true; } else { cancel = true; }
            } else {
                f.request_focus();
            }
        });
        if cancel { return; }
        if !done { self.prompt = Some((op, base, text)); return; }
        let text = text.trim();
        if text.is_empty() { return; }
        let result = match op {
            Op::Tag => { self.git(ctx, vec![["tag", "-a", text, "-m", text].map(String::from).to_vec()]); Ok(()) }
            Op::Folder => fs::create_dir_all(base.join(text)),
            Op::File => {
                let path = base.join(text);
                path.parent().map_or(Ok(()), fs::create_dir_all)
                    .and_then(|_| fs::OpenOptions::new().write(true).create_new(true).open(&path))
                    .map(|_| self.open(path))
            }
            Op::Rename => {
                let to = base.with_file_name(text);
                if text.contains('/') || to.exists() { Err(std::io::Error::other("name is taken or invalid")) } else {
                    fs::rename(&base, &to).map(|_| {
                        for t in self.tabs.iter_mut() {
                            if let Ok(rest) = t.path.strip_prefix(&base) {
                                t.path = if rest.as_os_str().is_empty() { to.clone() } else { to.join(rest) };
                            }
                        }
                        if let Ok(mut b) = self.live.buffers.lock() { b.retain(|p, _| !p.starts_with(&base)); }
                        self.bump();
                    })
                }
            }
        };
        if let Err(e) = result { self.status = format!("{title} failed: {e}"); }
        self.refresh();
    }

    pub(super) fn source_control(&mut self, ui: &mut egui::Ui) {
        let cmd = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let mut steps: Vec<Vec<String>> = Vec::new();
        let (mut diff, mut ask) = (None, None);
        let busy = self.job.is_some();
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if busy { ui.spinner(); } else {
                    ui.menu_button("…", |ui| {
                        ui.set_min_width(160.0);
                        if ui.button("Create Tag").clicked() { self.prompt = Some((Op::Tag, self.root.clone(), String::new())); ui.close_menu(); }
                        if ui.button("Show Log").clicked() { steps.push(cmd(&["log", "--oneline", "--decorate", "-50"])); ui.close_menu(); }
                    });
                    if ui.button("⟳").on_hover_text("Refresh").clicked() { self.refresh(); }
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(RichText::new("SOURCE CONTROL").strong()).truncate());
                });
            });
        });
        if !self.repo {
            if ui.button("Initialize Repository").clicked() { self.git(ui.ctx(), vec![cmd(&["init"])]); }
            return;
        }
        let staged = self.changes.iter().filter(|c| c.staged).count();
        let unsaved = self.tabs.iter().any(|t| t.dirty);
        ui.add(egui::TextEdit::multiline(&mut self.message).hint_text(format!("Message (commit on {})", self.branch)).desired_rows(2).desired_width(f32::INFINITY).margin(vec2(8.0, 6.0)));
        let msg = self.message.trim().to_string();
        let label = RichText::new(if staged > 0 { "✔ Commit Staged" } else { "✔ Commit All" }).color(ui.visuals().panel_fill).strong();
        let button = egui::Button::new(label).fill(ui.visuals().selection.stroke.color).min_size(vec2(ui.available_width(), 30.0));
        if ui.add_enabled(!busy && !unsaved && !msg.is_empty() && !self.changes.is_empty(), button).clicked() {
            if staged == 0 { steps.push(cmd(&["add", "-A"])); }
            steps.push(cmd(&["commit", "-m", &msg]));
        }
        ui.add_enabled_ui(!busy, |ui| {
            ui.columns(2, |col| {
                let size = vec2(col[0].available_width(), 28.0);
                if col[0].add(egui::Button::new("⬇ Pull").min_size(size)).clicked() { steps.push(cmd(&["pull", "--ff-only"])); }
                if col[1].add(egui::Button::new("⬆ Push").min_size(size)).clicked() { steps.push(cmd(&["push", "-u", "origin", "HEAD", "--follow-tags"])); }
            });
        });
        if unsaved { ui.weak("Save your files before committing"); }
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for (title, side) in [("STAGED CHANGES", true), ("CHANGES", false)] {
                let list: Vec<&Change> = self.changes.iter().filter(|c| c.staged == side).collect();
                if list.is_empty() { continue; }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.strong(format!("{title}  {}", list.len()));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !side && ui.add_enabled(!busy, egui::Button::new("⟲")).on_hover_text("Discard All Changes").clicked() {
                            ask = Some(list.iter().filter(|c| c.code != '!').map(|c| (c.rel.clone(), c.code)).collect::<Vec<_>>());
                        }
                    });
                });
                for c in list {
                    let (rect, res) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
                    let v = ui.visuals().clone();
                    let hover = res.hovered();
                    if hover { ui.painter().rect_filled(rect, 6.0, v.faint_bg_color); }
                    let path = Path::new(&c.rel);
                    let (icon, color) = badge(path);
                    let y = rect.center().y;
                    let reserve = if hover { 74.0 } else { 22.0 };
                    let p = ui.painter().with_clip_rect(Rect::from_min_max(rect.min, rect.max - vec2(reserve, 0.0)).intersect(ui.clip_rect()));
                    p.text(pos2(rect.left() + 12.0, y), Align2::CENTER_CENTER, icon, FontId::monospace(11.0), color);
                    let end = p.text(pos2(rect.left() + 24.0, y), Align2::LEFT_CENTER, name(path), FontId::proportional(13.5), v.text_color());
                    let parent = path.parent().map_or(String::new(), |d| d.display().to_string());
                    p.text(pos2(end.right() + 6.0, y), Align2::LEFT_CENTER, parent, FontId::proportional(11.5), v.text_color().gamma_multiply(0.5));
                    ui.painter().text(pos2(rect.right() - 10.0, y), Align2::CENTER_CENTER, c.code, FontId::proportional(13.0), tint(c.code));
                    let plus = Rect::from_center_size(pos2(rect.right() - 34.0, y), vec2(22.0, 22.0));
                    let undo = Rect::from_center_size(pos2(rect.right() - 60.0, y), vec2(22.0, 22.0));
                    let can_undo = !side && c.code != '!';
                    let mut tip = None;
                    if hover {
                        for (area, glyph, text, shown) in [(plus, if side { "−" } else { "+" }, if side { "Unstage" } else { "Stage" }, true), (undo, "⟲", "Discard Changes", can_undo)] {
                            if !shown { continue; }
                            if ui.rect_contains_pointer(area) {
                                ui.painter().rect_filled(area, 5.0, v.selection.bg_fill);
                                tip = Some(text);
                            }
                            ui.painter().text(area.center(), Align2::CENTER_CENTER, glyph, FontId::proportional(15.0), v.text_color());
                        }
                    }
                    let at = res.interact_pointer_pos();
                    let clicked = res.clicked();
                    if let Some(text) = tip { res.on_hover_text_at_pointer(text); }
                    if !clicked { continue; }
                    let spec = format!(":(top){}", c.rel);
                    if at.is_some_and(|p| plus.contains(p)) {
                        if !busy { steps.push(if side { cmd(&["reset", "-q", "--", &spec]) } else { cmd(&["add", "-A", "--", &spec]) }); }
                    } else if can_undo && at.is_some_and(|p| undo.contains(p)) {
                        if !busy { ask = Some(vec![(c.rel.clone(), c.code)]); }
                    } else {
                        diff = Some((c.rel.clone(), c.code, c.staged));
                    }
                }
            }
        });
        if ask.is_some() { self.discard = ask; }
        if let Some((rel, code, side)) = diff { self.open_diff(rel, code, side); }
        if !steps.is_empty() { self.git(ui.ctx(), steps); }
    }

    pub(super) fn discard_window(&mut self, ctx: &egui::Context) {
        let Some(list) = self.discard.take() else { return };
        if list.is_empty() { return; }
        let (mut yes, mut no) = (false, ctx.input(|i| i.key_pressed(egui::Key::Escape)));
        egui::Window::new("Discard Changes").collapsible(false).resizable(false).anchor(Align2::CENTER_TOP, vec2(0.0, 80.0)).show(ctx, |ui| {
            ui.set_width(380.0);
            if list.len() == 1 { ui.label(&list[0].0); } else { ui.label(format!("{} files", list.len())); }
            ui.label("Edits to tracked files are lost for good. New files go to Trash.");
            ui.horizontal(|ui| {
                if ui.button("Discard").clicked() { yes = true; }
                if ui.button("Cancel").clicked() { no = true; }
            });
        });
        if no { return; }
        if !yes { self.discard = Some(list); return; }
        let mut restore: Vec<String> = ["restore", "--worktree", "--"].map(String::from).to_vec();
        for (rel, code) in &list {
            let path = self.top.join(rel);
            if *code == 'U' {
                if !Command::new("gio").arg("trash").arg(&path).status().is_ok_and(|s| s.success()) {
                    self.status = format!("Move to Trash failed: {rel}");
                    continue;
                }
            } else {
                restore.push(format!(":(top){rel}"));
            }
            self.tabs.retain(|t| t.path != path || (t.diff.is_none() && *code != 'U'));
            for t in self.tabs.iter_mut().filter(|t| t.path == path) { t.dirty = false; }
            if let Ok(mut b) = self.live.buffers.lock() { b.remove(&path); }
        }
        self.active = self.active.min(self.tabs.len().saturating_sub(1));
        self.bump();
        if restore.len() > 3 { self.git(ctx, vec![restore]); } else { self.refresh(); }
    }

    pub(super) fn settings_page(&mut self, ui: &mut egui::Ui) {
        let before = (self.mode, self.font, self.hidden);
        ui.add_space(24.0);
        ui.heading("Settings");
        ui.add_space(16.0);
        ui.strong("Color theme");
        ui.horizontal_wrapped(|ui| {
            for (mode, label) in theme::MODES {
                let p = theme::palette(mode).0;
                let (rect, res) = ui.allocate_exact_size(vec2(160.0, 112.0), Sense::click());
                let painter = ui.painter();
                painter.rect_filled(rect, 10.0, p.base);
                painter.rect_filled(Rect::from_min_max(rect.min + vec2(40.0, 10.0), rect.max - vec2(8.0, 34.0)), 6.0, p.card);
                for (i, (w, c)) in [(70.0, p.accent), (90.0, p.text), (54.0, p.text)].into_iter().enumerate() {
                    painter.rect_filled(Rect::from_min_size(rect.min + vec2(50.0, 22.0 + i as f32 * 14.0), vec2(w, 5.0)), 2.0, c);
                }
                painter.rect_filled(Rect::from_min_size(rect.min + vec2(9.0, 16.0), vec2(22.0, 8.0)), 4.0, p.select);
                painter.text(pos2(rect.center().x, rect.bottom() - 14.0), Align2::CENTER_CENTER, label, FontId::proportional(13.0), p.text);
                let ring = if self.mode == mode { Stroke::new(2.0_f32, ui.visuals().selection.stroke.color) } else { ui.visuals().widgets.noninteractive.bg_stroke };
                ui.painter().rect_stroke(rect, 10.0, ring);
                if res.clicked() { self.mode = mode; }
            }
        });
        ui.add_space(20.0);
        ui.strong("Editor");
        ui.horizontal(|ui| {
            ui.label("Font size");
            if ui.button("−").clicked() { self.font = (self.font - 1.0).max(10.0); }
            ui.monospace(format!("{:.0}", self.font));
            if ui.button("+").clicked() { self.font = (self.font + 1.0).min(24.0); }
        });
        ui.horizontal(|ui| {
            let (rect, res) = ui.allocate_exact_size(vec2(38.0, 22.0), Sense::click());
            if res.clicked() { self.hidden = !self.hidden; }
            let v = ui.visuals();
            ui.painter().rect_filled(rect, 11.0, if self.hidden { v.selection.stroke.color } else { v.faint_bg_color });
            let x = if self.hidden { rect.right() - 11.0 } else { rect.left() + 11.0 };
            ui.painter().circle_filled(pos2(x, rect.center().y), 8.0, if self.hidden { v.panel_fill } else { v.text_color() });
            ui.label("Show hidden files");
        });
        if before.0 != self.mode {
            if !theme::apply(ui.ctx(), self.mode) { self.status = "Dux Shell colors not found".into(); }
            self.stamp = theme::dux_stamp();
        }
        if before != (self.mode, self.font, self.hidden) { self.store(); }
    }
}
