use super::icons;
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, Response, Sense};
use egui_material3::{ColorRole, MaterialTheme};

pub fn color(ui: &egui::Ui, role: ColorRole) -> Color32 { MaterialTheme::of(ui.ctx()).color(role) }

pub fn state(ui: &egui::Ui, res: &Response, rect: Rect, radius: u8, selected: bool) {
    let hover = ui.ctx().animate_bool_with_time(res.id.with("hover"), res.hovered(), 0.12);
    if selected { ui.painter().rect_filled(rect, radius, color(ui, ColorRole::SecondaryContainer)); }
    let amount = if res.is_pointer_button_down_on() { 0.14 } else { 0.08 * hover };
    if amount > 0.0 { ui.painter().rect_filled(rect, radius, color(ui, ColorRole::OnSurface).gamma_multiply(amount)); }
}

pub fn icon(ui: &mut egui::Ui, glyph: &str, tip: &str) -> Response {
    let (rect, res) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
    state(ui, &res, rect, 14, false);
    let tone = color(ui, ColorRole::OnSurfaceVariant).gamma_multiply(if ui.is_enabled() { 1.0 } else { 0.4 });
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, glyph, icons::font(17.0), tone);
    if tip.is_empty() { res } else { res.on_hover_text(tip) }
}

pub fn chip(ui: &mut egui::Ui, label: &str, selected: bool) -> Response {
    let ink = color(ui, if selected { ColorRole::OnSecondaryContainer } else { ColorRole::OnSurfaceVariant });
    let galley = ui.painter().layout_no_wrap(label.to_owned(), FontId::proportional(12.5), ink);
    let (rect, res) = ui.allocate_exact_size(vec2(galley.size().x + 20.0, 24.0), Sense::click());
    state(ui, &res, rect, 12, selected);
    ui.painter().galley(pos2(rect.left() + 10.0, rect.center().y - galley.size().y / 2.0), galley, ink);
    res
}

fn rows(ui: &mut egui::Ui, items: &[(&str, bool)]) -> Option<usize> {
    let font = FontId::proportional(13.5);
    let width = items.iter().map(|(label, _)| ui.painter().layout_no_wrap((*label).to_owned(), font.clone(), Color32::WHITE).size().x).fold(148.0, f32::max) + 32.0;
    ui.spacing_mut().item_spacing.y = 2.0;
    let mut picked = None;
    for (i, (label, enabled)) in items.iter().enumerate() {
        ui.add_enabled_ui(*enabled, |ui| {
            let (rect, res) = ui.allocate_exact_size(vec2(width, 32.0), Sense::click());
            state(ui, &res, rect, 16, false);
            let ink = color(ui, ColorRole::OnSurface).gamma_multiply(if *enabled { 1.0 } else { 0.38 });
            ui.painter().text(pos2(rect.left() + 16.0, rect.center().y), Align2::LEFT_CENTER, *label, font.clone(), ink);
            if res.clicked() {
                picked = Some(i);
                ui.close();
            }
        });
    }
    picked
}

fn frame(ctx: &egui::Context) -> egui::Frame {
    egui::Frame::popup(&ctx.global_style()).fill(MaterialTheme::of(ctx).color(ColorRole::SurfaceContainerHigh)).stroke(egui::Stroke::NONE).corner_radius(22).inner_margin(egui::Margin::same(6))
}

fn open(popup: egui::Popup<'_>, ctx: &egui::Context, items: &[(&str, bool)]) -> Option<usize> {
    popup.frame(frame(ctx)).show(|ui| rows(ui, items)).and_then(|shown| shown.inner)
}

pub fn context(res: &Response, items: &[(&str, bool)]) -> Option<usize> {
    open(egui::Popup::context_menu(res), &res.ctx, items)
}

pub fn dropdown(ctx: &egui::Context, res: &Response, items: &[(&str, bool)]) -> Option<usize> {
    open(egui::Popup::menu(res), ctx, items)
}

pub fn round_corners(painter: &egui::Painter, rect: Rect, radius: f32, fill: Color32) {
    use std::f32::consts::{FRAC_PI_2, PI};
    let corners = [
        (rect.left_top(), vec2(radius, radius), PI),
        (rect.right_top(), vec2(-radius, radius), PI + FRAC_PI_2),
        (rect.right_bottom(), vec2(-radius, -radius), 0.0),
        (rect.left_bottom(), vec2(radius, -radius), FRAC_PI_2),
    ];
    for (corner, offset, start) in corners {
        let center = corner + offset;
        let arc: Vec<egui::Pos2> = (0..=12).map(|i| center + egui::Vec2::angled(start + FRAC_PI_2 * i as f32 / 12.0) * radius).collect();
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(corner, fill);
        for point in &arc { mesh.colored_vertex(*point, fill); }
        for i in 1..arc.len() as u32 { mesh.add_triangle(0, i, i + 1); }
        painter.add(mesh);
        painter.add(egui::Shape::line(arc, egui::Stroke::new(1.0_f32, fill)));
    }
}
