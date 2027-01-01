use eframe::egui::{self, Color32, Rounding, Stroke};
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

fn hsl(c: Color32) -> (f32, f32) {
    let (r, g, b) = (c.r() as f32 / 255.0, c.g() as f32 / 255.0, c.b() as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    if d == 0.0 { return (0.0, 0.0); }
    let h = if max == r { ((g - b) / d).rem_euclid(6.0) } else if max == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 };
    (h * 60.0, d / (1.0 - (max + min - 1.0).abs()))
}

fn tone(h: f32, s: f32, l: f32) -> Color32 {
    let a = s * l.min(1.0 - l);
    let f = |n: f32| {
        let k = (n + h / 30.0) % 12.0;
        ((l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)) * 255.0).round() as u8
    };
    Color32::from_rgb(f(0.0), f(8.0), f(4.0))
}

fn scheme(accent: Color32, dark: bool) -> Palette {
    let (h, s) = hsl(accent);
    let n = 0.12 * (s / 0.34).min(1.0);
    if dark {
        Palette {
            base: tone(h, n, 0.08), card: tone(h, n, 0.135), high: tone(h, n, 0.175), text: tone(h, n, 0.9),
            accent: tone(h, (s * 2.5).min(1.0), 0.83), select: tone(h, n * 1.3, 0.31), line: tone(h, n * 0.6, 0.29),
        }
    } else {
        let l = if (35.0..200.0).contains(&h) { 0.32 } else { 0.48 };
        Palette {
            base: tone(h, n * 2.5, 0.948), card: tone(h, (n * 8.0).min(1.0), 0.984), high: tone(h, n * 1.5, 0.895), text: tone(h, n * 0.7, 0.115),
            accent: tone(h, s, l), select: tone(h, (s * 1.9).min(0.75), 0.92), line: tone(h, n, 0.79),
        }
    }
}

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

pub fn palette(mode: Mode, accent: Color32) -> (Palette, bool) {
    let dark = mode.dark();
    if !mode.dux() { return (scheme(accent, dark), true); }
    let json: Option<Value> = fs::read_to_string(dux_file()).ok().and_then(|s| serde_json::from_str(&s).ok());
    let side = if dark { "dark" } else { "light" };
    let fallback = scheme(ACCENT, dark);
    let mut found = false;
    let mut get = |name: &str, other: Color32| {
        let c = json.as_ref().and_then(|j| {
            let root = j.get("colors").unwrap_or(j);
            root.get(side).and_then(|s| s.get(name)).and_then(hex).or_else(|| root.get(name).and_then(|n| n.get(side)).and_then(hex))
        });
        found |= c.is_some();
        c.unwrap_or(other)
    };
    let p = Palette {
        base: get("surface", fallback.base),
        card: get("surface_container", fallback.card),
        high: get("surface_container_high", fallback.high),
        text: get("on_surface", fallback.text),
        accent: get("primary", fallback.accent),
        select: get("secondary_container", fallback.select),
        line: get("outline_variant", fallback.line),
    };
    (p, found)
}

pub fn apply(ctx: &egui::Context, mode: Mode, accent: Color32) -> bool {
    let (p, found) = palette(mode, accent);
    let mut v = if mode.dark() { egui::Visuals::dark() } else { egui::Visuals::light() };
    v.panel_fill = p.base;
    v.window_fill = p.card;
    v.extreme_bg_color = p.card;
    v.faint_bg_color = p.high;
    v.override_text_color = Some(p.text);
    v.hyperlink_color = p.accent;
    v.selection.bg_fill = p.select;
    v.selection.stroke = Stroke::new(1.0_f32, p.accent);
    v.text_cursor.stroke = Stroke::new(2.0_f32, p.accent);
    v.window_rounding = Rounding::same(24.0);
    v.menu_rounding = Rounding::same(14.0);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.line);
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.rounding = Rounding::same(16.0);
    }
    for w in [&mut v.widgets.inactive, &mut v.widgets.open] {
        w.bg_fill = p.high;
        w.weak_bg_fill = p.high;
    }
    v.widgets.hovered.weak_bg_fill = p.select;
    v.widgets.active.weak_bg_fill = p.select;
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.button_padding = egui::vec2(12.0, 6.0);
        s.spacing.item_spacing = egui::vec2(8.0, 6.0);
        s.spacing.interact_size.y = 30.0;
        s.spacing.menu_margin = egui::Margin::same(10.0);
        s.spacing.window_margin = egui::Margin::same(20.0);
    });
    found
}
