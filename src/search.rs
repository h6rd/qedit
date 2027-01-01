use super::{badge, icons, name, ui, App, Tab, View};
use egui_material3::{ButtonSize, MaterialButton};
use eframe::egui::{self, pos2, text::{CCursor, CCursorRange, LayoutJob}, vec2, Align2, FontId, Rect, Sense, Stroke, StrokeKind, TextFormat};
use regex::{Regex, RegexBuilder};
use std::{collections::{HashMap, HashSet}, fs, io::Read, path::{Path, PathBuf}, sync::{atomic::{AtomicU64, Ordering}, mpsc, Arc}, thread, time::{Duration, Instant}};

const LIMIT: usize = 2000;
const FILES: usize = 20_000;
const DELAY: Duration = Duration::from_millis(300);

#[derive(Default, Clone, PartialEq)]
pub struct Query {
    text: String,
    case: bool,
    word: bool,
    regex: bool,
}

impl Query {
    fn build(&self) -> Option<Result<Regex, String>> {
        if self.text.is_empty() { return None; }
        let mut pattern = if self.regex { self.text.clone() } else { regex::escape(&self.text) };
        if self.word { pattern = format!(r"\b{{start-half}}(?:{pattern})\b{{end-half}}"); }
        Some(RegexBuilder::new(&pattern).case_insensitive(!self.case).multi_line(true).build().map_err(|_| "Invalid regex".to_string()))
    }

    fn toggles(&mut self, panel: &mut egui::Ui) {
        for (on, label, tip) in [(&mut self.case, "Aa", "Match Case"), (&mut self.word, "ab", "Match Whole Word"), (&mut self.regex, ".*", "Use Regular Expression")] {
            if ui::chip(panel, label, *on).on_hover_text(tip).clicked() { *on = !*on; }
        }
    }
}

struct Hit {
    line: usize,
    start: usize,
    end: usize,
    before: String,
    found: String,
    after: String,
}

struct FileHits {
    path: PathBuf,
    hits: Vec<Hit>,
}

#[derive(Default)]
pub struct Search {
    find: Query,
    find_with: String,
    pub open: bool,
    expanded: bool,
    focus: bool,
    current: usize,
    jump: bool,
    global: Query,
    global_with: String,
    pub global_focus: bool,
    results: Vec<FileHits>,
    key: Option<(PathBuf, Query, bool, u64)>,
    job: Option<mpsc::Receiver<Vec<FileHits>>>,
    ticket: Arc<AtomicU64>,
    pending: Option<Instant>,
    pub revision: u64,
    collapsed: HashSet<PathBuf>,
    armed: bool,
    goto: Option<(PathBuf, usize, usize)>,
}

fn editor_id(path: &Path) -> egui::Id { egui::Id::unique(("editor", path)) }

fn matches(re: &Regex, text: &str) -> Vec<(usize, usize)> {
    re.find_iter(text).filter(|m| !m.is_empty()).map(|m| (m.start(), m.end())).collect()
}

fn replace(re: &Regex, text: &str, with: &str, regex: bool, only: Option<usize>) -> (String, usize) {
    let (mut out, mut last, mut count) = (String::new(), 0, 0);
    for found in re.captures_iter(text) {
        let Some(m) = found.get(0) else { continue };
        if m.is_empty() || only.is_some_and(|start| start != m.start()) { continue; }
        out.push_str(&text[last..m.start()]);
        if regex { found.expand(with, &mut out); } else { out.push_str(with); }
        last = m.end();
        count += 1;
    }
    out.push_str(&text[last..]);
    (out, count)
}

fn read(path: &Path, buffer: &mut String) -> bool {
    buffer.clear();
    fs::File::open(path).and_then(|f| f.take(1_000_000).read_to_string(buffer)).is_ok() && !buffer.contains('\0')
}

fn walk(dir: &Path, hidden: bool, visit: &mut impl FnMut(&Path) -> bool) -> bool {
    let Ok(read) = fs::read_dir(dir) else { return true };
    let mut entries: Vec<_> = read.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let file = entry.file_name().to_string_lossy().into_owned();
        if !hidden && file.starts_with('.') { continue; }
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() {
            if matches!(file.as_str(), ".git" | "node_modules" | "target") { continue; }
            if !walk(&entry.path(), hidden, visit) { return false; }
        } else if kind.is_file() && entry.metadata().is_ok_and(|m| m.len() <= 1_000_000) && !visit(&entry.path()) {
            return false;
        }
    }
    true
}

fn hits(re: &Regex, text: &str, room: usize) -> Vec<Hit> {
    let (mut line, mut seen) = (1, 0);
    matches(re, text).into_iter().take(room).map(|(start, end)| {
        line += text[seen..start].matches('\n').count();
        seen = start;
        let begin = text[..start].rfind('\n').map_or(0, |i| i + 1);
        let stop = text[end..].find('\n').map_or(text.len(), |i| end + i);
        let head = text[begin..start].trim_start();
        let skip = head.chars().count().saturating_sub(24);
        Hit {
            line,
            start,
            end,
            before: head.chars().skip(skip).collect(),
            found: text[start..end].chars().take_while(|c| *c != '\n').take(120).collect(),
            after: text[end..stop].chars().take(80).collect(),
        }
    }).collect()
}

fn char_rect(galley: &egui::Galley, index: usize) -> Rect {
    galley.pos_from_cursor(CCursor::new(index))
}

fn span(galley: &egui::Galley, origin: egui::Pos2, text: &str, start: usize, end: usize) -> Rect {
    let a = text[..start].chars().count();
    let b = a + text[start..end].chars().count();
    let (first, last) = (char_rect(galley, a), char_rect(galley, b));
    let right = if (first.top() - last.top()).abs() < 1.0 { last.left() } else { galley.rect.right() };
    Rect::from_min_max(first.min, pos2(right, first.bottom())).translate(origin.to_vec2())
}

impl App {
    pub(super) fn open_find(&mut self, ctx: &egui::Context, replacing: bool) {
        let Some(t) = self.tabs.get(self.active).filter(|t| t.diff.is_none()) else { return };
        let selected = egui::text_edit::TextEditState::load(ctx, editor_id(&t.path))
            .and_then(|s| s.cursor.char_range())
            .map(|r| {
                let (a, b) = (r.primary.index.0.min(r.secondary.index.0), r.primary.index.0.max(r.secondary.index.0));
                t.text.chars().skip(a).take(b - a).collect::<String>()
            })
            .filter(|s| !s.is_empty() && !s.contains('\n'));
        if let Some(s) = selected { self.search.find.text = s; }
        self.settings_open = false;
        self.search.open = true;
        self.search.expanded |= replacing;
        self.search.focus = true;
        self.search.current = 0;
        self.search.jump = true;
    }

    pub(super) fn close_find(&mut self, ctx: &egui::Context) {
        self.search.open = false;
        if let Some(t) = self.tabs.get(self.active) { ctx.memory_mut(|m| m.request_focus(editor_id(&t.path))); }
    }

    pub(super) fn open_search(&mut self) {
        self.settings_open = false;
        self.sidebar = true;
        self.view = View::Search;
        self.search.global_focus = true;
    }

    pub(super) fn find_widget(&mut self, ui: &egui::Ui) {
        if !self.search.open { return; }
        let Some(t) = self.tabs.get_mut(self.active).filter(|t| t.diff.is_none()) else { return };
        let s = &mut self.search;
        let (mut close, mut changed) = (false, false);
        let corner = ui.max_rect().right_top() + vec2(-14.0, 4.0);
        egui::Area::new(egui::Id::unique("find")).order(egui::Order::Foreground).pivot(Align2::RIGHT_TOP).fixed_pos(corner).show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                let before = s.find.clone();
                let (mut step, mut one, mut all) = (0i32, false, false);
                let re = s.find.build();
                let found = match &re { Some(Ok(re)) => matches(re, &t.text), _ => Vec::new() };
                ui.horizontal(|ui| {
                    let arrow = if s.expanded { icons::KEYBOARD_ARROW_DOWN } else { icons::CHEVRON_RIGHT };
                    if ui::icon(ui, arrow, "Toggle Replace").clicked() { s.expanded = !s.expanded; }
                    let field = ui.add(egui::TextEdit::singleline(&mut s.find.text).hint_text("Find").desired_width(220.0));
                    if s.focus { field.request_focus(); s.focus = false; }
                    if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        step = if ui.input(|i| i.modifiers.shift) { -1 } else { 1 };
                        field.request_focus();
                    }
                    s.find.toggles(ui);
                    let count = match &re {
                        Some(Err(e)) => e.clone(),
                        _ if found.is_empty() => "No results".into(),
                        _ => format!("{} of {}", s.current.min(found.len() - 1) + 1, found.len()),
                    };
                    ui.add_sized(vec2(80.0, 24.0), egui::Label::new(count));
                    if ui::icon(ui, icons::ARROW_UPWARD, "Previous (Shift+Enter)").clicked() { step = -1; }
                    if ui::icon(ui, icons::ARROW_DOWNWARD, "Next (Enter)").clicked() { step = 1; }
                    if ui::icon(ui, icons::CLOSE, "Close (Esc)").clicked() { close = true; }
                });
                if s.expanded {
                    ui.horizontal(|ui| {
                        ui.add_space(36.0);
                        let field = ui.add(egui::TextEdit::singleline(&mut s.find_with).hint_text("Replace").desired_width(220.0));
                        if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) { one = true; field.request_focus(); }
                        if ui.add(MaterialButton::filled_tonal("Replace").size(ButtonSize::ExtraSmall)).clicked() { one = true; }
                        if ui.add(MaterialButton::text("Replace All").size(ButtonSize::ExtraSmall)).clicked() { all = true; }
                    });
                }
                if s.find != before {
                    s.current = 0;
                    s.jump = true;
                    return;
                }
                if found.is_empty() { return; }
                let len = found.len() as i32;
                s.current = s.current.min(found.len() - 1);
                if step != 0 {
                    s.current = (s.current as i32 + step).rem_euclid(len) as usize;
                    s.jump = true;
                }
                if let Some(Ok(re)) = &re {
                    if one || all {
                        let only = one.then(|| found[s.current].0);
                        let (text, count) = replace(re, &t.text, &s.find_with, s.find.regex, only);
                        if count > 0 {
                            t.text = text;
                            changed = true;
                            s.jump = true;
                        }
                    }
                }
            });
        });
        if changed {
            t.dirty = true;
            self.quit_armed = false;
            self.close_armed = None;
        }
        if close { self.close_find(ui.ctx()); }
    }

    pub(super) fn reveal_target(&mut self, ctx: &egui::Context) -> Option<usize> {
        let t = self.tabs.get(self.active).filter(|t| t.diff.is_none())?;
        if !self.search.goto.as_ref().is_some_and(|g| g.0 == t.path) { return None; }
        let (path, start, end) = self.search.goto.take()?;
        let text = &t.text;
        let a = text.get(..start)?.chars().count();
        let b = text.get(..end)?.chars().count();
        let id = editor_id(&path);
        let mut state = egui::text_edit::TextEditState::load(ctx, id).unwrap_or_default();
        state.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(a), CCursor::new(b))));
        state.store(ctx, id);
        ctx.memory_mut(|m| m.request_focus(id));
        Some(a)
    }
}

impl Search {
    pub fn release(&mut self) {
        if self.key.is_none() { return; }
        self.ticket.fetch_add(1, Ordering::Relaxed);
        self.key = None;
        self.pending = None;
        self.job = None;
        self.armed = false;
        self.results = Vec::new();
        unsafe { libc::malloc_trim(0); }
    }

    pub fn id(path: &Path) -> egui::Id { editor_id(path) }

    pub fn paint(&mut self, ui: &egui::Ui, galley: &egui::Galley, origin: egui::Pos2, text: &str, target: Option<usize>) {
        if let Some(index) = target {
            ui.scroll_to_rect(char_rect(galley, index).translate(origin.to_vec2()), Some(egui::Align::Center));
        }
        if !self.open { return; }
        let Some(Ok(re)) = self.find.build() else { return };
        let found = matches(&re, text);
        if found.is_empty() { return; }
        let current = self.current.min(found.len() - 1);
        let accent = ui.visuals().selection.stroke.color;
        let first = current.saturating_sub(250);
        for (i, (start, end)) in found.iter().enumerate().skip(first).take(500) {
            let rect = span(galley, origin, text, *start, *end);
            ui.painter().rect_filled(rect, 3.0, accent.gamma_multiply(if i == current { 0.45 } else { 0.2 }));
            if i == current {
                ui.painter().rect_stroke(rect, 3.0, Stroke::new(1.0_f32, accent), StrokeKind::Inside);
                if self.jump {
                    ui.scroll_to_rect(rect, Some(egui::Align::Center));
                    self.jump = false;
                }
            }
        }
    }
}

enum Action {
    Open(PathBuf, usize, usize),
    Replace(Option<PathBuf>, Option<usize>),
}

impl App {
    fn run_search(&mut self, ctx: &egui::Context) {
        let key = (self.root.clone(), self.search.global.clone(), self.hidden, self.search.revision);
        if self.search.key.as_ref() != Some(&key) {
            self.search.release();
            self.search.key = Some(key);
            self.search.pending = Some(Instant::now());
        }
        let Some(since) = self.search.pending else { return };
        if since.elapsed() < DELAY {
            ctx.request_repaint_after(DELAY - since.elapsed());
            return;
        }
        self.search.pending = None;
        let Some(Ok(re)) = self.search.global.build() else { return };
        let (tx, rx) = mpsc::channel();
        self.search.job = Some(rx);
        let ticket = self.search.ticket.clone();
        let mine = ticket.load(Ordering::Relaxed);
        let (root, hidden, ctx) = (self.root.clone(), self.hidden, ctx.clone());
        let open: HashMap<PathBuf, String> = self.tabs.iter().filter(|t| t.dirty && t.diff.is_none()).map(|t| (t.path.clone(), t.text.clone())).collect();
        thread::spawn(move || {
            let (mut out, mut total, mut seen) = (Vec::new(), 0, 0);
            let mut buffer = String::new();
            walk(&root, hidden, &mut |path| {
                if ticket.load(Ordering::Relaxed) != mine { return false; }
                seen += 1;
                let text = match open.get(path) {
                    Some(text) => text.as_str(),
                    None if read(path, &mut buffer) => buffer.as_str(),
                    None => return seen < FILES,
                };
                let list = hits(&re, text, LIMIT - total);
                total += list.len();
                if !list.is_empty() { out.push(FileHits { path: path.to_path_buf(), hits: list }); }
                total < LIMIT && seen < FILES
            });
            drop(buffer);
            if ticket.load(Ordering::Relaxed) == mine { let _ = tx.send(out); }
            unsafe { libc::malloc_trim(0); }
            ctx.request_repaint();
        });
    }

    fn replace_in_project(&mut self, only: Option<PathBuf>, at: Option<usize>) {
        let Some(Ok(re)) = self.search.global.build() else { return };
        let mut files = Vec::new();
        match only {
            Some(path) => files.push(path),
            None => {
                walk(&self.root, self.hidden, &mut |p| { files.push(p.to_path_buf()); true });
            }
        }
        let (mut total, mut changed, mut failed) = (0, 0, 0);
        for path in files {
            let tab: Option<&mut Tab> = self.tabs.iter_mut().find(|t| t.path == path && t.diff.is_none());
            let dirty = tab.as_ref().is_some_and(|t| t.dirty);
            let text = match &tab {
                Some(t) if dirty => t.text.clone(),
                _ => match fs::read_to_string(&path) { Ok(s) if !s.contains('\0') => s, _ => continue },
            };
            let (new, count) = replace(&re, &text, &self.search.global_with, self.search.global.regex, at);
            if count == 0 { continue; }
            if !dirty && fs::write(&path, &new).is_err() {
                failed += 1;
                continue;
            }
            if let Some(t) = tab { t.text = new; }
            if let Ok(mut b) = self.live.buffers.lock() { b.remove(&path); }
            total += count;
            changed += 1;
        }
        self.status = format!("Replaced {total} in {changed} files");
        if failed > 0 { self.status += &format!(", {failed} failed"); }
        self.search.revision += 1;
        self.bump();
        self.refresh();
    }

    pub(super) fn search_panel(&mut self, ui: &mut egui::Ui) {
        ui.strong("SEARCH");
        ui.add_space(6.0);
        let s = &mut self.search;
        let field = ui.add(egui::TextEdit::singleline(&mut s.global.text).hint_text("Search").desired_width(f32::INFINITY));
        if s.global_focus { field.request_focus(); s.global_focus = false; }
        let typed = ui.add(egui::TextEdit::singleline(&mut s.global_with).hint_text("Replace").desired_width(f32::INFINITY));
        if typed.changed() { s.armed = false; }
        let mut action = None;
        ui.horizontal(|ui| {
            s.global.toggles(ui);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let label = if s.armed { "Confirm" } else { "Replace All" };
                if ui.add_enabled(!s.results.is_empty() && s.job.is_none() && s.pending.is_none(), MaterialButton::filled_tonal(label).size(ButtonSize::ExtraSmall)).clicked() {
                    if s.armed { action = Some(Action::Replace(None, None)); }
                    s.armed = !s.armed;
                }
            });
        });
        self.run_search(ui.ctx());
        let s = &mut self.search;
        if let Some(out) = s.job.as_ref().and_then(|r| r.try_recv().ok()) {
            s.results = out;
            s.job = None;
        }
        let total: usize = s.results.iter().map(|f| f.hits.len()).sum();
        if s.armed {
            ui.label("Press Confirm to rewrite files on disk");
        } else if let Some(Err(e)) = s.global.build() {
            ui.weak(e);
        } else if s.job.is_some() || s.pending.is_some() {
            ui.weak("Searching...");
        } else if !s.global.text.is_empty() {
            let more = if total >= LIMIT { "+" } else { "" };
            ui.weak(format!("{total}{more} results in {} files", s.results.len()));
        }
        let replacing = !s.global_with.is_empty();
        let root = self.root.clone();
        egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            let v = ui.visuals().clone();
            let (text, accent) = (v.text_color(), v.selection.stroke.color);
            for file in &s.results {
                let closed = s.collapsed.contains(&file.path);
                let (rect, res) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
                ui::state(ui, &res, rect, 10, false);
                let y = rect.center().y;
                let button = Rect::from_center_size(pos2(rect.right() - 32.0, y), vec2(60.0, 20.0));
                let clip = ui.painter().with_clip_rect(Rect::from_min_max(rect.min, pos2(button.left() - 4.0, rect.bottom())).intersect(ui.clip_rect()));
                clip.text(pos2(rect.left() + 8.0, y), Align2::CENTER_CENTER, if closed { icons::CHEVRON_RIGHT } else { icons::KEYBOARD_ARROW_DOWN }, icons::font(16.0), text);
                let (icon, color) = badge(&file.path);
                clip.text(pos2(rect.left() + 24.0, y), Align2::CENTER_CENTER, icon, FontId::monospace(11.0), color);
                let title = clip.text(pos2(rect.left() + 36.0, y), Align2::LEFT_CENTER, name(&file.path), FontId::proportional(13.5), text);
                let folder = file.path.parent().and_then(|p| p.strip_prefix(&root).ok()).map_or(String::new(), |p| p.display().to_string());
                clip.text(pos2(title.right() + 8.0, y), Align2::LEFT_CENTER, folder, FontId::proportional(11.5), text.gamma_multiply(0.55));
                let over = res.hovered() && ui.rect_contains_pointer(button);
                let tail = if res.hovered() && replacing { "Replace".to_string() } else { file.hits.len().to_string() };
                ui.painter().text(button.center(), Align2::CENTER_CENTER, tail, FontId::proportional(11.5), if over { accent } else { text });
                if res.clicked() {
                    if over && replacing {
                        action = Some(Action::Replace(Some(file.path.clone()), None));
                    } else if closed {
                        s.collapsed.remove(&file.path);
                    } else {
                        s.collapsed.insert(file.path.clone());
                    }
                }
                if closed { continue; }
                for hit in &file.hits {
                    let (rect, res) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
                    if !ui.is_rect_visible(rect) { continue; }
                    ui::state(ui, &res, rect, 10, false);
                    let button = Rect::from_center_size(pos2(rect.right() - 32.0, rect.center().y), vec2(60.0, 20.0));
                    let showing = res.hovered() && replacing;
                    let end = if showing { button.left() - 4.0 } else { rect.right() };
                    let format = |color, background, strike| TextFormat {
                        font_id: FontId::monospace(12.0),
                        color,
                        background,
                        strikethrough: strike,
                        ..Default::default()
                    };
                    let none = egui::Color32::TRANSPARENT;
                    let mut job = LayoutJob::default();
                    job.append(&hit.before, 0.0, format(text.gamma_multiply(0.75), none, Stroke::NONE));
                    let strike = if replacing { Stroke::new(1.0_f32, text) } else { Stroke::NONE };
                    job.append(&hit.found, 0.0, format(text, accent.gamma_multiply(0.3), strike));
                    if replacing { job.append(&s.global_with, 0.0, format(accent, none, Stroke::NONE)); }
                    job.append(&hit.after, 0.0, format(text.gamma_multiply(0.75), none, Stroke::NONE));
                    let galley = ui.painter().layout_job(job);
                    let clip = ui.painter().with_clip_rect(Rect::from_min_max(rect.min, pos2(end, rect.bottom())).intersect(ui.clip_rect()));
                    clip.galley(pos2(rect.left() + 26.0, rect.center().y - galley.size().y / 2.0), galley, text);
                    let over = showing && ui.rect_contains_pointer(button);
                    if showing { ui.painter().text(button.center(), Align2::CENTER_CENTER, "Replace", FontId::proportional(11.5), if over { accent } else { text }); }
                    let clicked = res.clicked();
                    res.on_hover_text(format!("Line {}", hit.line));
                    if clicked {
                        action = Some(if over { Action::Replace(Some(file.path.clone()), Some(hit.start)) } else { Action::Open(file.path.clone(), hit.start, hit.end) });
                    }
                }
            }
        });
        match action {
            Some(Action::Open(path, start, end)) => {
                self.search.open = false;
                self.search.goto = Some((path.clone(), start, end));
                self.open(path);
            }
            Some(Action::Replace(path, at)) => self.replace_in_project(path, at),
            None => {}
        }
    }
}
