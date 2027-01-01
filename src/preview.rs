use super::{ext, App};
use eframe::egui::{self, pos2, vec2, Rect, Sense, Shape};
use egui_commonmark::{CommonMarkCache, CommonMarkViewer};
use std::process::Command;

enum Block {
    Text(String),
    Table(Vec<Vec<String>>),
}

fn cells(line: &str) -> Vec<String> {
    let line = line.trim().replace("\\|", "\u{1}");
    let line = line.strip_prefix('|').unwrap_or(&line);
    let line = line.strip_suffix('|').unwrap_or(line);
    line.split('|').map(|c| c.trim().replace('\u{1}', "|")).collect()
}

fn separator(line: &str) -> bool {
    let line = line.trim();
    line.contains('-') && line.contains('|') && line.chars().all(|c| matches!(c, '|' | '-' | ':' | ' '))
}

fn reference(line: &str) -> bool {
    line.starts_with('[') && !line.starts_with("[!") && !line.starts_with("[^") && line.contains("]: ")
}

fn blocks(source: &str) -> Vec<Block> {
    let lines: Vec<&str> = source.lines().collect();
    let references: String = lines.iter().filter(|l| reference(l)).map(|l| format!("{l}\n")).collect();
    let (mut out, mut text, mut fence, mut i) = (Vec::new(), String::new(), false, 0);
    let flush = |text: &mut String, out: &mut Vec<Block>| {
        if !text.trim().is_empty() { out.push(Block::Text(format!("{text}\n\n{references}"))); }
        text.clear();
    };
    while i < lines.len() {
        let line = lines[i];
        if line.trim_start().starts_with("```") || line.trim_start().starts_with("~~~") { fence = !fence; }
        if !fence && line.trim_start().starts_with('|') && lines.get(i + 1).is_some_and(|l| separator(l)) {
            flush(&mut text, &mut out);
            let mut rows = vec![cells(line)];
            i += 2;
            while i < lines.len() && lines[i].trim_start().starts_with('|') {
                rows.push(cells(lines[i]));
                i += 1;
            }
            out.push(Block::Table(rows));
            continue;
        }
        text.push_str(line);
        text.push('\n');
        if !fence && line.trim().is_empty() && text.len() > 2000 { flush(&mut text, &mut out); }
        i += 1;
    }
    flush(&mut text, &mut out);
    out
}

fn inline(ui: &mut egui::Ui, source: &str, header: bool) {
    let source = source.replace("<br>", " ").replace("<br/>", " ");
    let mut rest = source.as_str();
    let mut strong = header;
    let mut plain = String::new();
    let flush = |ui: &mut egui::Ui, plain: &mut String, strong: bool| {
        if plain.is_empty() { return; }
        let text = egui::RichText::new(plain.as_str());
        ui.label(if strong { text.strong() } else { text });
        plain.clear();
    };
    while let Some(c) = rest.chars().next() {
        if let Some(after) = rest.strip_prefix("**") {
            flush(ui, &mut plain, strong);
            strong = !strong;
            rest = after;
            continue;
        }
        if c == '`' {
            if let Some((code, after)) = rest[1..].split_once('`') {
                flush(ui, &mut plain, strong);
                ui.label(egui::RichText::new(code).code());
                rest = after;
                continue;
            }
        }
        if c == '[' {
            if let Some((label, tail)) = rest[1..].split_once("](") {
                if let Some((url, after)) = tail.split_once(')').filter(|_| !label.contains('[')) {
                    flush(ui, &mut plain, strong);
                    ui.hyperlink_to(label.replace("**", "").replace('`', ""), url);
                    rest = after;
                    continue;
                }
            }
        }
        plain.push(c);
        rest = &rest[c.len_utf8()..];
    }
    flush(ui, &mut plain, strong);
}

fn table(ui: &mut egui::Ui, rows: &[Vec<String>]) {
    let columns = rows.first().map_or(0, Vec::len);
    if columns == 0 { return; }
    let weights: Vec<f32> = (0..columns)
        .map(|c| rows.iter().filter_map(|r| r.get(c)).map(|s| s.chars().count()).max().unwrap_or(0).clamp(8, 60) as f32)
        .collect();
    let sum: f32 = weights.iter().sum();
    let gap = 12.0;
    let total = (ui.available_width() - 24.0).max(columns as f32 * 110.0);
    let space = total - gap * (columns - 1) as f32 - columns as f32 * 60.0;
    let widths: Vec<f32> = weights.iter().map(|w| 60.0 + space.max(0.0) * w / sum).collect();
    egui::ScrollArea::horizontal().show(ui, |ui| {
        let stroke = ui.visuals().widgets.noninteractive.bg_stroke;
        egui::Frame::new().stroke(stroke).corner_radius(12).inner_margin(egui::Margin::same(8)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for (index, row) in rows.iter().enumerate() {
                let background = ui.painter().add(Shape::Noop);
                let shown = ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for (c, width) in widths.iter().enumerate() {
                        ui.allocate_ui_with_layout(vec2(*width, 24.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                            ui.set_width(*width);
                            ui.add_space(4.0);
                            ui.horizontal_wrapped(|ui| {
                                ui.spacing_mut().item_spacing.x = 0.0;
                                inline(ui, row.get(c).map_or("", String::as_str), index == 0);
                            });
                            ui.add_space(4.0);
                        });
                    }
                });
                if index % 2 == 1 {
                    ui.painter().set(background, Shape::rect_filled(shown.response.rect.expand2(vec2(4.0, 0.0)), 6.0, ui.visuals().faint_bg_color.gamma_multiply(0.6)));
                }
            }
        });
    });
}

fn column(ui: &mut egui::Ui, source: &str, cache: &mut CommonMarkCache) {
    let full = ui.available_width();
    let width = (full - 48.0).clamp(100.0, 820.0);
    for (i, block) in blocks(source).iter().enumerate() {
        ui.push_id(i, |ui| {
            let origin = ui.cursor().min + vec2(((full - width) / 2.0).max(0.0), 0.0);
            let area = Rect::from_min_max(origin, pos2(origin.x + width, f32::INFINITY));
            let mut child = ui.new_child(egui::UiBuilder::new().max_rect(area).layout(egui::Layout::top_down(egui::Align::Min)));
            child.set_clip_rect(ui.clip_rect().intersect(Rect::from_x_y_ranges(area.x_range(), f32::NEG_INFINITY..=f32::INFINITY)));
            child.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
            match block {
                Block::Text(text) => { CommonMarkViewer::new().show(&mut child, cache, text); }
                Block::Table(rows) => table(&mut child, rows),
            }
            let used = Rect::from_min_max(origin, pos2(origin.x + width, child.min_rect().bottom()));
            ui.allocate_rect(used, Sense::hover());
        });
        ui.add_space(8.0);
    }
}

impl App {
    pub(super) fn previewing(&self) -> bool {
        self.tabs.get(self.active).is_some_and(|t| t.diff.is_none() && ext(&t.path) == "md" && self.previews.contains(&t.path))
    }

    pub(super) fn toggle_preview(&mut self) {
        let Some(t) = self.tabs.get(self.active) else { return };
        if !self.previews.remove(&t.path) {
            self.previews.insert(t.path.clone());
            self.search.open = false;
        }
        self.settings_open = false;
    }

    pub(super) fn show_preview(&mut self, ui: &mut egui::Ui) {
        let Some(t) = self.tabs.get(self.active) else { return };
        let cache = &mut self.markdown;
        egui::ScrollArea::vertical().id_salt(("preview", &t.path)).auto_shrink(false).show(ui, |ui| {
            ui.add_space(16.0);
            column(ui, &t.text, cache);
            ui.add_space(32.0);
        });
        let link = ui.ctx().output_mut(|o| {
            let i = o.commands.iter().position(|c| matches!(c, egui::OutputCommand::OpenUrl(_)))?;
            match o.commands.remove(i) { egui::OutputCommand::OpenUrl(link) => Some(link.url), _ => None }
        });
        if let Some(url) = link {
            if let Ok(mut child) = Command::new("xdg-open").arg(&url).spawn() {
                std::thread::spawn(move || child.wait());
            }
        }
    }
}
