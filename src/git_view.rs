use super::{icons, ui, views::{self, tint, Diff, Op}, App, Tab};
use egui_material3::{ButtonSize, MaterialButton};
use eframe::egui::{self, pos2, vec2, Align2, FontId, RichText, Sense, Stroke};
use std::collections::HashSet;

struct Commit { hash: String, subject: String, author: String, when: String, refs: String, unpushed: bool }

#[derive(Default)]
pub struct Scm {
    pub ahead: usize,
    pub behind: usize,
    upstream: bool,
    branches: Vec<String>,
    log: Vec<Commit>,
    open: Option<(String, Vec<(char, String)>)>,
}

fn menu_row(ui: &mut egui::Ui, icon: &str, label: &str, selected: bool) -> bool {
    let (rect, res) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
    ui::state(ui, &res, rect, 10, selected);
    let v = ui.visuals();
    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    p.text(pos2(rect.left() + 18.0, rect.center().y), Align2::CENTER_CENTER, icon, icons::font(18.0), v.text_color());
    p.text(pos2(rect.left() + 36.0, rect.center().y), Align2::LEFT_CENTER, label, FontId::proportional(14.0), v.text_color());
    res.clicked()
}

pub fn cmd(args: &[&str]) -> Vec<String> { args.iter().map(|s| s.to_string()).collect() }

fn push_cmd() -> Vec<String> { cmd(&["push", "-u", "origin", "HEAD", "--follow-tags"]) }

impl App {
    pub(super) fn load_scm(&mut self) {
        let count = self.query(&["rev-list", "--left-right", "--count", "@{upstream}...HEAD"]);
        let upstream = count.is_some();
        let count = count.unwrap_or_default();
        let mut n = count.split_whitespace().filter_map(|x| x.parse().ok());
        self.scm.behind = n.next().unwrap_or(0);
        self.scm.ahead = n.next().unwrap_or(0);
        self.scm.upstream = upstream;
        let range = if upstream { "@{upstream}..HEAD" } else { "HEAD" };
        let local: HashSet<String> = self.query(&["rev-list", "--max-count=200", range]).unwrap_or_default().lines().map(String::from).collect();
        self.scm.branches = self.query(&["branch", "--format=%(refname:short)"]).unwrap_or_default().lines().map(String::from).collect();
        self.scm.log = self.query(&["log", "-60", "--pretty=format:%H%x1f%s%x1f%an%x1f%ar%x1f%D"]).unwrap_or_default().lines().filter_map(|line| {
            let mut f = line.split('\x1f').map(String::from);
            let hash = f.next()?;
            let unpushed = local.contains(&hash);
            Some(Commit { hash, subject: f.next()?, author: f.next()?, when: f.next()?, refs: f.next().unwrap_or_default(), unpushed })
        }).collect();
    }

    pub(super) fn scm_top(&mut self, ui: &mut egui::Ui, steps: &mut Vec<Vec<String>>) {
        let busy = self.job.is_some();
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if busy { ui.spinner(); } else {
                    let more = ui::icon(ui, icons::MORE_HORIZ, "");
                    const LABELS: [&str; 7] = ["Fetch", "Pull", "Push Tags", "Stash All", "Pop Stash", "Push", "Create Tag"];
                    match ui::dropdown(ui.ctx(), &more, &LABELS.map(|label| (label, true))) {
                        Some(0) => steps.push(cmd(&["fetch", "--all", "--prune"])),
                        Some(1) => steps.push(cmd(&["pull", "--ff-only"])),
                        Some(2) => steps.push(cmd(&["push", "origin", "--tags"])),
                        Some(3) => steps.push(cmd(&["stash", "push", "-u"])),
                        Some(4) => steps.push(cmd(&["stash", "pop"])),
                        Some(5) => steps.push(push_cmd()),
                        Some(6) => self.prompt = Some((Op::Tag, self.root.clone(), String::new())),
                        _ => {}
                    }
                    if ui::icon(ui, icons::REFRESH, "Refresh").clicked() { self.refresh(); }
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    ui.add(egui::Label::new(RichText::new("SOURCE CONTROL").strong()).truncate());
                });
            });
        });
        ui.add_enabled_ui(!busy, |ui| {
            ui.menu_button(format!("{} {} {}", icons::CALL_SPLIT, self.branch, icons::KEYBOARD_ARROW_DOWN), |ui| {
                ui.set_width(240.0);
                ui.spacing_mut().item_spacing.y = 2.0;
                egui::ScrollArea::vertical().max_height(260.0).show(ui, |ui| {
                    for b in &self.scm.branches {
                        let on = *b == self.branch;
                        if menu_row(ui, if on { icons::CHECK } else { "" }, b, on) { steps.push(cmd(&["switch", b])); ui.close(); }
                    }
                });
                ui.separator();
                if menu_row(ui, icons::ADD, "New branch", false) { self.prompt = Some((Op::Branch, self.root.clone(), String::new())); ui.close(); }
            });
        });
        ui.add(egui::TextEdit::multiline(&mut self.message).hint_text("Commit message").desired_rows(2).desired_width(f32::INFINITY).margin(egui::Margin::symmetric(12, 8)));

        let (ahead, behind) = (self.scm.ahead, self.scm.behind);
        let msg = self.message.trim().to_string();
        let staged = self.changes.iter().any(|c| c.staged);
        let unsaved = self.tabs.iter().any(|t| t.dirty);
        let dirty = !self.changes.is_empty();
        let (label, glyph, ready) = if dirty {
            ("Commit".to_string(), "check", !msg.is_empty() && !unsaved)
        } else if self.scm.upstream && ahead + behind > 0 {
            (format!("Sync Changes  {}{behind} {}{ahead}", icons::ARROW_DOWNWARD, icons::ARROW_UPWARD), "sync", true)
        } else if !self.scm.upstream && !self.scm.log.is_empty() {
            ("Publish Branch".to_string(), "cloud_upload", true)
        } else {
            ("Commit".to_string(), "check", false)
        };
        let mut commit: Vec<Vec<String>> = Vec::new();
        if !staged { commit.push(cmd(&["add", "-A"])); }
        commit.push(cmd(&["commit", "-m", &msg]));
        ui.horizontal(|ui| {
            let width = ui.available_width() - if dirty { 46.0 } else { 0.0 };
            let main = MaterialButton::filled(label).leading_icon(glyph).min_size(vec2(width, 40.0));
            if ui.add_enabled(ready && !busy, main).clicked() {
                if dirty { steps.extend(commit.clone()); } else {
                    if behind > 0 { steps.push(cmd(&["pull", "--rebase"])); }
                    if ahead > 0 || !self.scm.upstream { steps.push(push_cmd()); }
                }
            }
            if dirty {
                let more = ui::icon(ui, icons::KEYBOARD_ARROW_DOWN, "More commit actions");
                let items = [("Commit and Push", !busy && !msg.is_empty() && !unsaved), ("Amend Last Commit", !busy && !unsaved)];
                match ui::dropdown(ui.ctx(), &more, &items) {
                    Some(0) => {
                        steps.extend(commit.clone());
                        steps.push(push_cmd());
                    }
                    Some(1) => {
                        if !staged { steps.push(cmd(&["add", "-A"])); }
                        steps.push(if msg.is_empty() { cmd(&["commit", "--amend", "--no-edit"]) } else { cmd(&["commit", "--amend", "-m", &msg]) });
                    }
                    _ => {}
                }
            }
        });
        if dirty && ahead > 0 {
            let push = MaterialButton::filled_tonal(format!("Push {ahead} commit(s)")).size(ButtonSize::ExtraSmall).leading_icon("arrow_upward").min_size(vec2(ui.available_width(), 32.0));
            if ui.add_enabled(!busy, push).clicked() { steps.push(push_cmd()); }
        }
        if ahead > 0 && ui.add_enabled(!busy, MaterialButton::text("Undo last commit").size(ButtonSize::ExtraSmall).leading_icon("undo")).clicked() {
            steps.push(cmd(&["reset", "--soft", "HEAD~1"]));
        }
        if unsaved { ui.weak("Save your files before committing"); }
    }

    pub(super) fn history(&mut self, ui: &mut egui::Ui, steps: &mut Vec<Vec<String>>) {
        let (mut toggle, mut file) = (None, None);
        egui::Panel::bottom("history").resizable(true).default_size(280.0).size_range(80.0..=700.0).frame(egui::Frame::NONE).show(ui, |ui| {
            ui.add_space(6.0);
            ui.strong("GRAPH");
            egui::ScrollArea::vertical().id_salt("graph").auto_shrink(false).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                for c in &self.scm.log {
                    let (rect, res) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::click());
                    let v = ui.visuals().clone();
                    ui::state(ui, &res, rect, 12, false);
                    let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                    let x = rect.left() + 10.0;
                    let accent = v.selection.stroke.color;
                    p.line_segment([pos2(x, rect.top()), pos2(x, rect.bottom())], Stroke::new(2.0_f32, accent.gamma_multiply(0.5)));
                    p.circle(pos2(x, rect.center().y), 4.5, if c.unpushed { v.panel_fill } else { accent }, Stroke::new(2.0_f32, accent));
                    p.text(pos2(x + 14.0, rect.top() + 13.0), Align2::LEFT_CENTER, &c.subject, FontId::proportional(13.5), v.text_color());
                    let mut meta = format!("{} · {}", c.author, c.when);
                    if c.unpushed { meta = format!("not pushed · {meta}"); }
                    if !c.refs.is_empty() { meta = format!("[{}]  {meta}", c.refs.replace("HEAD -> ", "")); }
                    p.text(pos2(x + 14.0, rect.top() + 30.0), Align2::LEFT_CENTER, meta, FontId::proportional(11.0), v.text_color().gamma_multiply(0.55));
                    if res.clicked() { toggle = Some(c.hash.clone()); }
                    match ui::context(&res, &[("Copy Hash", true), ("Revert Commit", true)]) {
                        Some(0) => ui.ctx().copy_text(c.hash.clone()),
                        Some(1) => steps.push(cmd(&["revert", "--no-edit", &c.hash])),
                        _ => {}
                    }
                    if let Some((hash, files)) = &self.scm.open {
                        if *hash != c.hash { continue; }
                        for (code, path) in files {
                            let text = RichText::new(format!("      {code}  {path}")).color(tint(*code));
                            if ui.add(egui::Button::new(text).frame(false).wrap_mode(egui::TextWrapMode::Truncate)).clicked() { file = Some((hash.clone(), *code, path.clone())); }
                        }
                    }
                }
            });
        });
        if let Some(hash) = toggle {
            if self.scm.open.as_ref().is_some_and(|o| o.0 == hash) { self.scm.open = None; } else {
                let raw = self.query(&["-c", "core.quotepath=false", "show", "--name-status", "--no-renames", "--diff-merges=first-parent", "--pretty=format:", &hash]).unwrap_or_default();
                let files = raw.lines().filter_map(|l| l.split_once('\t').map(|(c, p)| (c.chars().next().unwrap_or('M'), p.to_string()))).collect();
                self.scm.open = Some((hash, files));
            }
        }
        if let Some((hash, code, rel)) = file { self.open_commit_diff(hash, code, rel); }
    }

    fn open_commit_diff(&mut self, hash: String, code: char, rel: String) {
        let spec = format!(":(top){rel}");
        let raw = self.query(&["show", "--no-color", "--no-ext-diff", "--diff-merges=first-parent", "--pretty=format:", "-U1000000", &hash, "--", &spec]).unwrap_or_default();
        let rev: String = hash.chars().take(7).collect();
        let path = self.top.join(&rel);
        let found = self.tabs.iter().position(|t| t.path == path && t.diff.as_ref().is_some_and(|d| d.rev == rev));
        self.active = match found {
            Some(i) => i,
            None => {
                let diff = Diff { rows: views::parse_diff(&raw), rel, code, staged: false, rev };
                self.tabs.push(Tab { path, text: String::new(), dirty: false, diff: Some(diff) });
                self.tabs.len() - 1
            }
        };
        self.reveal = true;
        self.settings_open = false;
    }
}
