use super::{icons, badge, name, row, ui, App, Tab};
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, Sense};
use egui_material3::{MaterialButton, MaterialDialog};
use std::{cell::Cell, collections::HashMap, fs, path::{Path, PathBuf}, process::Command};

pub struct Change { pub rel: String, pub code: char, pub staged: bool }
pub struct Line { left: Option<(usize, String)>, right: Option<(usize, String)>, changed: bool }
pub struct Diff { pub rows: Vec<Line>, pub rel: String, pub code: char, pub staged: bool, pub rev: String }

#[derive(Clone, Copy)]
pub enum Op { File, Folder, Rename, Tag, Branch }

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

pub(super) fn parse_diff(raw: &str) -> Vec<Line> {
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
    ui.add_space(8.0);
    ui.horizontal(|ui| {
        ui.add_space(14.0);
        ui.weak(format!("{}  ·  {}", d.rel, if !d.rev.is_empty() { d.rev.as_str() } else if d.staged { "HEAD › Staged" } else { "Index › Working Tree" }));
    });
    ui.add_space(4.0);
    if d.rows.is_empty() { ui.vertical_centered(|ui| ui.label("No text differences")); return; }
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
                let galley = ui.fonts_mut(|f| f.layout_job(super::syntax::highlight(text, kind, dark, color, size)));
                p.galley(pos2(cell.left() + 52.0, cell.top() + 3.0), galley, color);
            }
        }
    });
}

fn menu_items(root: bool) -> &'static [&'static str] {
    if root { &["New File", "New Folder", "Open File", "Open Folder", "Copy Path"] } else { &["New File", "New Folder", "Rename", "Copy Path", "Move to Trash"] }
}

fn menu(res: &egui::Response, path: &Path, root: bool, act: &mut Option<(&'static str, PathBuf)>) {
    let items = menu_items(root);
    let list: Vec<(&str, bool)> = items.iter().map(|item| (*item, true)).collect();
    if let Some(i) = ui::context(res, &list) { *act = Some((items[i], path.to_path_buf())); }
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
        self.gutter.epoch += 1;
        self.load_scm();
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
        Diff { rows, rel, code, staged, rev: String::new() }
    }

    pub(super) fn reload_diffs(&mut self) {
        for i in 0..self.tabs.len() {
            let Some((rel, code, staged)) = self.tabs[i].diff.as_ref().filter(|d| d.rev.is_empty()).map(|d| (d.rel.clone(), d.code, d.staged)) else { continue };
            self.tabs[i].diff = Some(self.build_diff(rel, code, staged));
        }
    }

    fn open_diff(&mut self, rel: String, code: char, staged: bool) {
        let path = self.top.join(&rel);
        let diff = self.build_diff(rel, code, staged);
        match self.tabs.iter().position(|t| t.path == path && t.diff.as_ref().is_some_and(|d| d.rev.is_empty() && d.staged == staged)) {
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
            let selected = match &self.picked {
                Some(picked) => *picked == path,
                None => self.tabs.get(self.active).is_some_and(|t| t.path == path),
            };
            let mark = self.marks.get(&path).copied();
            let res = row(ui, depth, (!is_file).then_some(open), &path, &label, selected, mark.map(tint));
            let end = pos2(res.rect.left() + ui.clip_rect().width().min(res.rect.width()) - 12.0, res.rect.center().y);
            if self.tabs.iter().any(|t| t.dirty && t.path == path) {
                ui.painter().circle_filled(end - vec2(18.0, 0.0), 4.0, ui.visuals().text_color());
            }
            if let Some(c) = mark { ui.painter().text(end, Align2::CENTER_CENTER, c, FontId::proportional(13.0), tint(c)); }
            if res.clicked() || res.secondary_clicked() { self.picked = Some(path.clone()); }
            if res.clicked() {
                if is_file { *clicked = Some(path.clone()); }
                else if !self.expanded.remove(&path) { self.expanded.insert(path.clone()); }
            }
            menu(&res, &path, false, act);
            if !is_file && open { self.tree(ui, &path, depth + 1, clicked, act); }
        }
    }

    pub(super) fn explorer(&mut self, ui: &mut egui::Ui) {
        let root = self.root.clone();
        let (mut clicked, mut act) = (None, None);
        let outside = ui.input(|i| i.pointer.any_pressed()) && !ui.rect_contains_pointer(ui.max_rect());
        if outside && self.trash_ask.is_none() { self.picked = None; }
        ui.horizontal(|ui| {
            let title = format!("{}  {}", name(&root).to_uppercase(), icons::KEYBOARD_ARROW_DOWN);
            let project = ui::chip(ui, &title, false).on_hover_text("Recent projects");
            self.recent_pick(ui.ctx(), &project);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let more = ui::icon(ui, icons::MORE_HORIZ, "");
                let items = menu_items(true);
                let list: Vec<(&str, bool)> = items.iter().map(|item| (*item, true)).collect();
                if let Some(i) = ui::dropdown(ui.ctx(), &more, &list) { act = Some((items[i], root.clone())); }
            });
        });
        if self.root != root { return; }
        egui::ScrollArea::both().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            self.tree(ui, &root, 0, &mut clicked, &mut act);
            let rest = ui.allocate_response(ui.available_size().max(vec2(100.0, 80.0)), Sense::click());
            menu(&rest, &root, true, &mut act);
        });
        if let Some(p) = clicked { self.settings_open = false; self.open(p); }
        let Some((what, path)) = act else { return };
        let dir = if path.is_dir() { path.clone() } else { path.parent().unwrap_or(&root).to_path_buf() };
        match what {
            "New File" => self.prompt = Some((Op::File, dir, String::new())),
            "New Folder" => self.prompt = Some((Op::Folder, dir, String::new())),
            "Rename" => self.prompt = Some((Op::Rename, path.clone(), name(&path))),
            "Open Folder" => self.pick(ui.ctx(), true),
            "Open File" => self.pick(ui.ctx(), false),
            "Copy Path" => ui.ctx().copy_text(path.display().to_string()),
            _ => self.trash(&path),
        }
    }

    fn trash(&mut self, path: &Path) {
        match Command::new("gio").arg("trash").arg(path).status() {
            Ok(s) if s.success() => {
                self.picked = None;
                self.tabs.retain(|t| t.dirty || !t.path.starts_with(path));
                self.active = self.active.min(self.tabs.len().saturating_sub(1));
                if let Ok(mut b) = self.live.buffers.lock() { b.retain(|p, _| !p.starts_with(path)); }
                self.bump();
                self.refresh();
            }
            _ => self.status = "Move to Trash failed (gio)".into(),
        }
    }

    pub(super) fn trash_window(&mut self, ctx: &egui::Context) {
        let Some(path) = self.trash_ask.take() else { return };
        let (yes, no) = (Cell::new(false), Cell::new(false));
        let mut open = true;
        let label = name(&path);
        MaterialDialog::new(egui::Id::unique("trash"), "Move to Trash", &mut open)
            .min_width(400.0)
            .max_width(400.0)
            .content(|ui, _| {
                ui.label(&label);
                if path.is_dir() { ui.label("The folder and everything inside it goes to Trash."); }
            })
            .text_action("Cancel", || no.set(true))
            .filled_action("Delete", || yes.set(true))
            .show(ctx);
        if ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter)) { yes.set(true); }
        if yes.get() { self.trash(&path); } else if !no.get() && open { self.trash_ask = Some(path); }
    }

    pub(super) fn prompt_window(&mut self, ctx: &egui::Context) {
        let Some((op, base, mut text)) = self.prompt.take() else { return };
        let title = match op { Op::File => "New File", Op::Folder => "New Folder", Op::Rename => "Rename", Op::Tag => "Create Tag", Op::Branch => "New Branch" };
        let (done, cancel) = (Cell::new(false), Cell::new(false));
        let mut open = true;
        MaterialDialog::new(egui::Id::unique("prompt"), title, &mut open)
            .min_width(400.0)
            .max_width(400.0)
            .content(|ui, _| {
                let f = ui.add(egui::TextEdit::singleline(&mut text).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(12, 8)).hint_text("Name"));
                if f.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) { done.set(true); } else if !f.has_focus() && ui.memory(|m| m.focused().is_none()) { f.request_focus(); }
            })
            .text_action("Cancel", || cancel.set(true))
            .filled_action("OK", || done.set(true))
            .show(ctx);
        if cancel.get() || (!open && !done.get()) { return; }
        if !done.get() { self.prompt = Some((op, base, text)); return; }
        let text = text.trim();
        if text.is_empty() { return; }
        let result = match op {
            Op::Tag => { self.git(ctx, vec![["tag", "-a", text, "-m", text].map(String::from).to_vec()]); Ok(()) }
            Op::Branch => { self.git(ctx, vec![super::git_view::cmd(&["switch", "-c", text])]); Ok(()) }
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
        use super::git_view::cmd;
        let mut steps: Vec<Vec<String>> = Vec::new();
        let (mut diff, mut ask) = (None, None);
        let busy = self.job.is_some();
        if !self.repo {
            if ui.add(MaterialButton::filled("Initialize Repository")).clicked() { self.git(ui.ctx(), vec![cmd(&["init"])]); }
            return;
        }
        self.history(ui, &mut steps);
        self.scm_top(ui, &mut steps);
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            for (title, side) in [("STAGED CHANGES", true), ("CHANGES", false)] {
                let list: Vec<&Change> = self.changes.iter().filter(|c| c.staged == side).collect();
                if list.is_empty() { continue; }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.strong(format!("{title}  {}", list.len()));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if !side && ui.add_enabled_ui(!busy, |ui| ui::icon(ui, icons::UNDO, "Discard All Changes")).inner.clicked() {
                            ask = Some(list.iter().filter(|c| c.code != '!').map(|c| (c.rel.clone(), c.code)).collect::<Vec<_>>());
                        }
                    });
                });
                for c in list {
                    let (rect, res) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
                    let v = ui.visuals().clone();
                    let hover = res.hovered();
                    ui::state(ui, &res, rect, 10, false);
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
                        for (area, glyph, text, shown) in [(plus, if side { icons::REMOVE } else { icons::ADD }, if side { "Unstage" } else { "Stage" }, true), (undo, icons::UNDO, "Discard Changes", can_undo)] {
                            if !shown { continue; }
                            if ui.rect_contains_pointer(area) {
                                ui.painter().rect_filled(area, 5.0, v.selection.bg_fill);
                                tip = Some(text);
                            }
                            ui.painter().text(area.center(), Align2::CENTER_CENTER, glyph, icons::font(17.0), v.text_color());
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
        let (yes, no) = (Cell::new(false), Cell::new(false));
        let mut open = true;
        MaterialDialog::new(egui::Id::unique("discard"), "Discard Changes", &mut open)
            .min_width(400.0)
            .max_width(400.0)
            .content(|ui, _| {
                if list.len() == 1 { ui.label(&list[0].0); } else { ui.label(format!("{} files", list.len())); }
                ui.label("Edits to tracked files are lost for good. New files go to Trash.");
            })
            .text_action("Cancel", || no.set(true))
            .filled_action("Discard", || yes.set(true))
            .show(ctx);
        let (yes, no) = (yes.get(), no.get() || (!open && !yes.get()));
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
}
