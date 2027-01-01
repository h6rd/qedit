use super::{icons, shapes, theme, App};
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, Sense, Stroke, StrokeKind};
use egui_material3::{ButtonSize, IconButtonSize, MaterialButton, MaterialIconButton, MaterialSwitch};

const ROW: f32 = 64.0;

fn section(ui: &mut egui::Ui, title: &str, body: impl FnOnce(&mut egui::Ui)) {
    let v = ui.visuals().clone();
    ui.add_space(20.0);
    ui.label(egui::RichText::new(title).size(14.0).color(v.selection.stroke.color));
    ui.add_space(4.0);
    egui::Frame::new()
        .fill(v.faint_bg_color.gamma_multiply(0.55))
        .corner_radius(20)
        .inner_margin(egui::Margin::symmetric(20, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 0.0;
            body(ui);
        });
}

fn row(ui: &mut egui::Ui, title: &str, hint: &str, control: f32) -> (Rect, Rect) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    let color = ui.visuals().text_color();
    let painter = ui.painter();
    painter.text(pos2(rect.left(), rect.center().y - 10.0), Align2::LEFT_CENTER, title, FontId::proportional(15.5), color);
    painter.text(pos2(rect.left(), rect.center().y + 11.0), Align2::LEFT_CENTER, hint, FontId::proportional(12.5), color.gamma_multiply(0.65));
    let area = Rect::from_min_max(pos2(rect.right() - control, rect.top()), rect.max);
    (rect, area)
}

fn divider(ui: &mut egui::Ui) {
    let stroke = ui.visuals().widgets.noninteractive.bg_stroke;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, stroke);
}

fn switch(ui: &mut egui::Ui, on: &mut bool, title: &str, hint: &str) {
    let (_, area) = row(ui, title, hint, 60.0);
    ui.put(Rect::from_center_size(area.center(), vec2(52.0, 32.0)), MaterialSwitch::new(on));
}

fn round_button(ui: &mut egui::Ui, center: egui::Pos2, icon: &str) -> bool {
    let rect = Rect::from_center_size(center, vec2(48.0, 48.0));
    ui.put(rect, MaterialIconButton::filled_tonal(icon).size(IconButtonSize::Small)).clicked()
}

fn stepper(ui: &mut egui::Ui, value: &mut f32, title: &str, hint: &str) {
    let (_, area) = row(ui, title, hint, 132.0);
    let y = area.center().y;
    if round_button(ui, pos2(area.left() + 24.0, y), "remove") { *value = (*value - 1.0).max(10.0); }
    if round_button(ui, pos2(area.right() - 24.0, y), "add") { *value = (*value + 1.0).min(24.0); }
    ui.painter().text(area.center(), Align2::CENTER_CENTER, format!("{value:.0}"), FontId::proportional(16.0), ui.visuals().text_color());
}

impl App {
    fn themes(&mut self, ui: &mut egui::Ui) {
        ui.add_space(12.0);
        let gap = 12.0;
        let count = if ui.available_width() >= 560.0 { 4.0 } else { 2.0 };
        let width = (ui.available_width() - gap * (count - 1.0)) / count;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(gap, gap);
            for (mode, label) in theme::MODES {
                let p = theme::palette(mode, self.accent).0;
                let (rect, res) = ui.allocate_exact_size(vec2(width, 124.0), Sense::click());
                let preview = Rect::from_min_size(rect.min, vec2(width, 92.0));
                let painter = ui.painter();
                painter.rect_filled(preview, 16.0, p.base);
                let card = Rect::from_min_max(preview.min + vec2(30.0, 10.0), preview.max - vec2(8.0, 10.0));
                painter.rect_filled(card, 10.0, p.card);
                for (i, (part, color)) in [(0.5, p.accent), (0.75, p.text), (0.4, p.text)].into_iter().enumerate() {
                    let at = card.min + vec2(10.0, 16.0 + i as f32 * 16.0);
                    painter.rect_filled(Rect::from_min_size(at, vec2((card.width() - 20.0) * part, 6.0)), 3.0, color);
                }
                painter.rect_filled(Rect::from_min_size(preview.min + vec2(7.0, 14.0), vec2(16.0, 8.0)), 4.0, p.select);
                let selected = self.mode == mode;
                let v = ui.visuals();
                let ring = if selected { Stroke::new(3.0_f32, v.selection.stroke.color) } else { v.widgets.noninteractive.bg_stroke };
                let color = if selected { v.selection.stroke.color } else { v.text_color() };
                ui.painter().rect_stroke(preview, 16, ring, StrokeKind::Inside);
                if selected {
                    let corner = preview.right_top() + vec2(-14.0, 14.0);
                    shapes::blob(ui.painter(), corner, 11.0, 8.0, 0.18, 0.0, v.selection.stroke.color);
                    ui.painter().text(corner, Align2::CENTER_CENTER, icons::CHECK, icons::font(13.0), v.panel_fill);
                }
                ui.painter().text(pos2(rect.center().x, rect.bottom() - 13.0), Align2::CENTER_CENTER, label, FontId::proportional(13.0), color);
                if res.clicked() { self.mode = mode; }
            }
        });
        ui.add_space(12.0);
    }

    fn accents(&mut self, ui: &mut egui::Ui) {
        ui.add_space(12.0);
        ui.label(egui::RichText::new("Accent color").size(15.5));
        ui.add_space(10.0);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(12.0, 12.0);
            for color in theme::ACCENTS {
                let (rect, res) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::click());
                let selected = self.accent == color;
                let t = ui.ctx().animate_bool(res.id, selected);
                shapes::blob(ui.painter(), rect.center(), 18.0 + 2.0 * t, 8.0, 0.18 * t, 0.8 * t, color);
                if selected { ui.painter().text(rect.center(), Align2::CENTER_CENTER, icons::CHECK, icons::font(18.0), Color32::WHITE); }
                if res.clicked() { self.accent = color; }
            }
            self.custom_accent(ui);
        });
        ui.add_space(14.0);
    }

    fn custom_accent(&mut self, ui: &mut egui::Ui) {
        let (rect, res) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::click());
        let custom = !theme::ACCENTS.contains(&self.accent);
        let v = ui.visuals();
        let t = ui.ctx().animate_bool(res.id, custom);
        let fill = if custom { self.accent } else { v.faint_bg_color };
        shapes::blob(ui.painter(), rect.center(), 18.0 + 2.0 * t, 8.0, 0.18 * t, 0.8 * t, fill);
        let ink = if !custom { v.text_color() } else if u32::from(self.accent.r()) * 3 + u32::from(self.accent.g()) * 6 + u32::from(self.accent.b()) > 1280 { Color32::BLACK } else { Color32::WHITE };
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, icons::ADD, icons::font(18.0), ink);
        egui::Popup::from_toggle_button_response(&res).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
            ui.set_min_width(240.0);
            ui.spacing_mut().slider_width = 220.0;
            egui::widgets::color_picker::color_picker_color32(ui, &mut self.accent, egui::widgets::color_picker::Alpha::Opaque);
            if ui.add(MaterialButton::text("Reset").size(ButtonSize::ExtraSmall)).clicked() { self.accent = theme::ACCENT; }
        });
        res.on_hover_text("Custom color");
    }

    pub(super) fn settings_page(&mut self, ui: &mut egui::Ui) {
        let before = (self.mode, self.font, self.hidden, self.accent);
        let full = ui.available_width();
        let width = (full - 32.0).min(680.0);
        ui.horizontal_top(|ui| {
            ui.add_space(((full - width) / 2.0).max(0.0));
            ui.vertical(|ui| {
                ui.set_width(width);
                ui.add_space(24.0);
                ui.label(egui::RichText::new("Settings").size(28.0));
                section(ui, "Appearance", |ui| {
                    self.themes(ui);
                    if !self.mode.dux() {
                        divider(ui);
                        self.accents(ui);
                    }
                });
                section(ui, "Editor", |ui| {
                    stepper(ui, &mut self.font, "Font size", "Code and line numbers");
                    divider(ui);
                    switch(ui, &mut self.hidden, "Hidden files", "Show dotfiles in the explorer");
                });
                ui.add_space(24.0);
            });
        });
        if before.0 != self.mode || before.3 != self.accent {
            if !theme::apply(ui.ctx(), self.mode, self.accent) { self.status = "Dux Shell colors not found".into(); }
            self.stamp = theme::dux_stamp();
        }
        if before != (self.mode, self.font, self.hidden, self.accent) { self.store(); }
    }
}
