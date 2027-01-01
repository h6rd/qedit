use super::App;
use eframe::egui::{self, pos2, vec2, Color32, Rect};
use similar::{capture_diff_slices, Algorithm, DiffOp};
use std::{collections::hash_map::DefaultHasher, hash::{Hash, Hasher}, path::PathBuf};

#[derive(Clone, Copy, PartialEq)]
enum Kind { Added, Modified, Removed }

pub struct Mark { line: usize, len: usize, kind: Kind }

#[derive(Default)]
pub struct Gutter {
    pub epoch: u64,
    loaded: Option<(PathBuf, u64)>,
    base: Option<String>,
    hash: u64,
    pub marks: Vec<Mark>,
}

fn color(kind: Kind) -> Color32 {
    match kind {
        Kind::Added => Color32::from_rgb(90, 175, 110),
        Kind::Modified => Color32::from_rgb(80, 150, 230),
        Kind::Removed => Color32::from_rgb(220, 90, 90),
    }
}

fn compare(old: &str, new: &str) -> Vec<Mark> {
    let old: Vec<&str> = old.split('\n').map(|l| l.trim_end_matches('\r')).collect();
    let new: Vec<&str> = new.split('\n').map(|l| l.trim_end_matches('\r')).collect();
    capture_diff_slices(Algorithm::Myers, &old, &new).into_iter().filter_map(|op| match op {
        DiffOp::Equal { .. } => None,
        DiffOp::Insert { new_index, new_len, .. } => Some(Mark { line: new_index, len: new_len, kind: Kind::Added }),
        DiffOp::Replace { new_index, new_len, .. } => Some(Mark { line: new_index, len: new_len, kind: Kind::Modified }),
        DiffOp::Delete { new_index, .. } => Some(Mark { line: new_index, len: 0, kind: Kind::Removed }),
    }).collect()
}

pub fn side(painter: &egui::Painter, origin: egui::Pos2, galley: &egui::Galley, marks: &[Mark]) {
    let x = origin.x - 8.0;
    for m in marks {
        let Some(first) = galley.rows.get(m.line.min(galley.rows.len().saturating_sub(1))) else { continue };
        let top = origin.y + first.rect().top();
        if m.kind == Kind::Removed {
            let y = if m.line >= galley.rows.len() { origin.y + first.rect().bottom() } else { top };
            painter.rect_filled(Rect::from_min_size(pos2(x - 2.0, y - 2.0), vec2(10.0, 4.0)), 2.0, color(m.kind));
        } else {
            let last = &galley.rows[(m.line + m.len - 1).min(galley.rows.len() - 1)];
            let bar = Rect::from_min_max(pos2(x, top + 1.0), pos2(x + 4.0, origin.y + last.rect().bottom() - 1.0));
            painter.rect_filled(bar, 2.0, color(m.kind));
        }
    }
}

pub fn overview(ui: &egui::Ui, area: Rect, marks: &[Mark], lines: usize) {
    let step = (area.height() / lines.max(1) as f32).min(18.0);
    for m in marks {
        let y = area.top() + m.line as f32 * step;
        let height = (m.len as f32 * step).max(3.0);
        ui.painter().rect_filled(Rect::from_min_size(pos2(area.right() - 6.0, y), vec2(6.0, height)), 2.0, color(m.kind));
    }
}

impl App {
    pub(super) fn update_gutter(&mut self) {
        let Some(t) = self.tabs.get(self.active).filter(|t| t.diff.is_none()) else { return };
        let key = (t.path.clone(), self.gutter.epoch);
        let mut stale = false;
        if self.gutter.loaded.as_ref() != Some(&key) {
            let spec = t.path.strip_prefix(&self.top).ok().map(|p| format!(":{}", p.display()));
            let base = spec.filter(|_| self.repo).and_then(|s| self.query(&["show", &s]));
            stale = base != self.gutter.base || self.gutter.loaded.as_ref().map(|k| &k.0) != Some(&key.0);
            self.gutter.base = base;
            self.gutter.loaded = Some(key);
        }
        let mut hasher = DefaultHasher::new();
        t.text.hash(&mut hasher);
        let hash = hasher.finish();
        if stale || hash != self.gutter.hash {
            self.gutter.hash = hash;
            self.gutter.marks = self.gutter.base.as_deref().map_or_else(Vec::new, |b| compare(b, &t.text));
        }
    }
}
