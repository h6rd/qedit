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

pub fn palette(mode: Mode) -> (Palette, bool) {
    let dark = mode.dark();
    let json: Option<Value> = if mode.dux() { fs::read_to_string(dux_file()).ok().and_then(|s| serde_json::from_str(&s).ok()) } else { None };
    let side = if dark { "dark" } else { "light" };
    let mut found = false;
    let mut get = |name: &str, l: u32, d: u32| {
        let c = json.as_ref().and_then(|j| {
            let root = j.get("colors").unwrap_or(j);
            root.get(side).and_then(|s| s.get(name)).and_then(hex).or_else(|| root.get(name).and_then(|n| n.get(side)).and_then(hex))
        });
        found |= c.is_some();
        c.unwrap_or_else(|| { let v = if dark { d } else { l }; Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8) })
    };
    let p = Palette {
        base: get("surface", 0xf3f3f3, 0x181818),
        card: get("surface_container", 0xffffff, 0x1f1f1f),
        high: get("surface_container_high", 0xe8e8e8, 0x2b2b2b),
        text: get("on_surface", 0x3b3b3b, 0xcccccc),
        accent: get("primary", 0x005fb8, 0x3794ff),
        select: get("secondary_container", 0xdbe4f5, 0x37373d),
        line: get("outline_variant", 0xe5e5e5, 0x2b2b2b),
    };
    (p, !mode.dux() || found)
}

pub fn apply(ctx: &egui::Context, mode: Mode) -> bool {
    let (p, found) = palette(mode);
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
    v.window_rounding = Rounding::same(12.0);
    v.menu_rounding = Rounding::same(10.0);
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.line);
    for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
        w.rounding = Rounding::same(8.0);
    }
    for w in [&mut v.widgets.inactive, &mut v.widgets.open] {
        w.bg_fill = p.high;
        w.weak_bg_fill = p.high;
    }
    v.widgets.hovered.weak_bg_fill = p.select;
    v.widgets.active.weak_bg_fill = p.select;
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.spacing.button_padding = egui::vec2(10.0, 5.0);
        s.spacing.item_spacing = egui::vec2(6.0, 5.0);
    });
    found
}
