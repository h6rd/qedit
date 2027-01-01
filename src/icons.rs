use eframe::egui::{self, FontData, FontDefinitions, FontFamily, FontId, FontTweak};
use egui_material3::{fonts, tokens::typography};
use std::sync::Arc;

pub const FOLDER_COPY: &str = "\u{ebbd}";
pub const FORK_RIGHT: &str = "\u{ebac}";
pub const SETTINGS: &str = "\u{e8b8}";
pub const REFRESH: &str = "\u{e5d5}";
pub const UNDO: &str = "\u{e166}";
pub const ADD: &str = "\u{e145}";
pub const REMOVE: &str = "\u{e15b}";
pub const CLOSE: &str = "\u{e5cd}";
pub const MORE_HORIZ: &str = "\u{e5d3}";
pub const ARROW_UPWARD: &str = "\u{e5d8}";
pub const ARROW_DOWNWARD: &str = "\u{e5db}";
pub const CHECK: &str = "\u{e668}";
pub const KEYBOARD_ARROW_DOWN: &str = "\u{e313}";
pub const CHEVRON_RIGHT: &str = "\u{e5cc}";
pub const PLAY_ARROW: &str = "\u{e037}";
pub const STOP: &str = "\u{e047}";
pub const SYNC: &str = "\u{e627}";
pub const CLOUD_UPLOAD: &str = "\u{e2c3}";
pub const CALL_SPLIT: &str = "\u{e0b6}";

pub fn font(size: f32) -> FontId { FontId::new(size, FontFamily::Name("icons".into())) }

pub fn install(ctx: &egui::Context) {
    let mut defs = FontDefinitions::default();
    let symbols: &'static [u8] = include_bytes!("../assets/fonts/icons.ttf");
    let inline = FontData::from_static(symbols).tweak(FontTweak { y_offset_factor: 0.12, ..Default::default() });
    defs.font_data.insert("icons".into(), Arc::new(FontData::from_static(symbols)));
    defs.font_data.insert("inline".into(), Arc::new(inline));
    defs.families.insert(FontFamily::Name("icons".into()), vec!["icons".into()]);
    fonts::add_roboto(&mut defs);
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        if let Some(list) = defs.families.get_mut(&family) { list.insert(1, "inline".into()); }
    }
    fonts::add_symbols(&mut defs);
    fonts::complete_weight_families(&mut defs);
    typography::record_font_families(ctx, &defs);
    typography::apply_text_styles(ctx);
    ctx.set_fonts(defs);
}
