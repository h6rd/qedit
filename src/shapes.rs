use eframe::egui::{self, vec2, Color32, Pos2, Shape, Stroke};
use std::f32::consts::TAU;

pub fn blob(painter: &egui::Painter, center: Pos2, radius: f32, lobes: f32, depth: f32, turn: f32, color: Color32) {
    const STEPS: u32 = 96;
    let points: Vec<Pos2> = (0..STEPS).map(|i| {
        let angle = i as f32 / STEPS as f32 * TAU;
        let r = radius * (1.0 - depth * (0.5 - 0.5 * (lobes * angle).cos()));
        center + vec2((angle + turn).cos(), (angle + turn).sin()) * r
    }).collect();
    let mut mesh = egui::Mesh::default();
    mesh.colored_vertex(center, color);
    for p in &points { mesh.colored_vertex(*p, color); }
    for i in 0..STEPS { mesh.add_triangle(0, i + 1, (i + 1) % STEPS + 1); }
    painter.add(Shape::mesh(mesh));
    painter.add(Shape::closed_line(points, Stroke::new(1.0_f32, color)));
}
