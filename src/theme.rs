use eframe::egui::{self, Color32, CornerRadius, Stroke};
use egui_material3::{color::Variant, ColorRole, MaterialTheme};
use serde_json::Value;
use std::{fs, path::PathBuf, time::SystemTime};

#[derive(Clone, Copy, PartialEq)]
pub enum Mode { Light, Dark, DuxLight, DuxDark }

pub const MODES: [(Mode, &str); 4] = [(Mode::Dark, "Dark"), (Mode::Light, "Light"), (Mode::DuxDark, "Dux Shell Dark"), (Mode::DuxLight, "Dux Shell Light")];

impl Mode {
    pub fn dark(self) -> bool { matches!(self, Mode::Dark | Mode::DuxDark) }
    pub fn dux(self) -> bool { matches!(self, Mode::DuxLight | Mode::DuxDark) }
}

pub const ACCENT: Color32 = Color32::from_rgb(0x67, 0x50, 0xa4);

pub const ACCENTS: [Color32; 6] = [
    ACCENT,
    Color32::from_rgb(0x9c, 0x41, 0x72),
    Color32::from_rgb(0xb3, 0x26, 0x1e),
    Color32::from_rgb(0x8b, 0x50, 0x00),
    Color32::from_rgb(0x38, 0x6a, 0x20),
    Color32::from_rgb(0x00, 0x61, 0xa4),
];

pub struct Palette { pub card: Color32, pub base: Color32, pub high: Color32, pub text: Color32, pub accent: Color32, pub select: Color32, pub line: Color32 }

pub fn home() -> PathBuf { PathBuf::from(std::env::var("HOME").unwrap_or_default()) }

fn dux_file() -> PathBuf {
    std::env::var("XDG_CACHE_HOME").map(PathBuf::from).unwrap_or_else(|_| home().join(".cache")).join("dms/dms-colors.json")
}

pub fn dux_stamp() -> Option<SystemTime> { fs::metadata(dux_file()).and_then(|m| m.modified()).ok() }

fn hex(v: &Value) -> Option<Color32> {
    let s = v.as_str().or_else(|| v.get("color")?.as_str()).or_else(|| v.get("hex")?.as_str())?;
    Color32::from_hex(s).ok()
}

const ROLES: [(ColorRole, &str); 17] = [
    (ColorRole::Primary, "primary"),
    (ColorRole::OnPrimary, "on_primary"),
    (ColorRole::PrimaryContainer, "primary_container"),
    (ColorRole::OnPrimaryContainer, "on_primary_container"),
    (ColorRole::SecondaryContainer, "secondary_container"),
    (ColorRole::OnSecondaryContainer, "on_secondary_container"),
    (ColorRole::Surface, "surface"),
    (ColorRole::OnSurface, "on_surface"),
    (ColorRole::OnSurfaceVariant, "on_surface_variant"),
    (ColorRole::SurfaceContainerLowest, "surface_container_lowest"),
    (ColorRole::SurfaceContainerLow, "surface_container_low"),
    (ColorRole::SurfaceContainer, "surface_container"),
    (ColorRole::SurfaceContainerHigh, "surface_container_high"),
    (ColorRole::SurfaceContainerHighest, "surface_container_highest"),
    (ColorRole::Outline, "outline"),
    (ColorRole::OutlineVariant, "outline_variant"),
    (ColorRole::Error, "error"),
];

pub fn palette(mode: Mode, accent: Color32) -> (Palette, MaterialTheme, bool) {
    let dark = mode.dark();
    let seed = if mode.dux() { ACCENT } else { accent };
    let mut theme = MaterialTheme::from_seed(seed, Variant::TonalSpot, dark, 0.0);
    let mut found = !mode.dux();
    if mode.dux() {
        let json: Option<Value> = fs::read_to_string(dux_file()).ok().and_then(|s| serde_json::from_str(&s).ok());
        let side = if dark { "dark" } else { "light" };
        for (role, name) in ROLES {
            let color = json.as_ref().and_then(|j| {
                let root = j.get("colors").unwrap_or(j);
                root.get(side).and_then(|s| s.get(name)).and_then(hex).or_else(|| root.get(name).and_then(|n| n.get(side)).and_then(hex))
            });
            if let Some(color) = color {
                theme.colors.set(role, color);
                found = true;
            }
        }
    }
    let role = |r| theme.color(r);
    let (base, card) = if mode.dux() {
        (role(ColorRole::Surface), role(ColorRole::SurfaceContainer))
    } else if dark {
        (role(ColorRole::SurfaceContainerLowest), role(ColorRole::SurfaceContainer))
    } else {
        (role(ColorRole::SurfaceContainer), role(ColorRole::SurfaceContainerLowest))
    };
    let palette = Palette {
        base,
        card,
        high: role(ColorRole::SurfaceContainerHigh),
        text: role(ColorRole::OnSurface),
        accent: role(ColorRole::Primary),
        select: role(ColorRole::SecondaryContainer),
        line: role(ColorRole::OutlineVariant),
    };
    (palette, theme, found)
}

pub fn apply(ctx: &egui::Context, mode: Mode, accent: Color32) -> bool {
    let (p, theme, found) = palette(mode, accent);
    MaterialTheme::set(ctx, theme);
    ctx.set_theme(if mode.dark() { egui::Theme::Dark } else { egui::Theme::Light });
    let mut v = if mode.dark() { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = p.base;
    v.window_fill = p.card;
    v.extreme_bg_color = p.card;
    v.text_edit_bg_color = Some(p.high);
    v.faint_bg_color = p.high;
    v.override_text_color = Some(p.text);
    v.hyperlink_color = p.accent;
    v.selection.bg_fill = p.select;
    v.selection.stroke = Stroke::new(1.0_f32, p.accent);
    v.text_cursor.stroke = Stroke::new(2.0_f32, p.accent);
    v.window_corner_radius = CornerRadius::same(24);
    v.menu_corner_radius = CornerRadius::same(16);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.line);
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.corner_radius = CornerRadius::same(12);
        w.expansion = 0.0;
    }
    for w in [&mut v.widgets.inactive, &mut v.widgets.open, &mut v.widgets.hovered, &mut v.widgets.active] {
        w.bg_fill = p.high;
        w.weak_bg_fill = p.high;
        w.bg_stroke = Stroke::NONE;
    }
    v.widgets.hovered.weak_bg_fill = p.high.lerp_to_gamma(p.text, 0.08);
    v.widgets.active.weak_bg_fill = p.high.lerp_to_gamma(p.text, 0.14);
    ctx.set_visuals(v);
    ctx.global_style_mut(|s| {
        s.spacing.button_padding = egui::vec2(12.0, 6.0);
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.interact_size.y = 30.0;
        s.spacing.scroll = egui::style::ScrollStyle::floating();
        s.spacing.scroll.fade.strength = 0.0;
    });
    found
}
