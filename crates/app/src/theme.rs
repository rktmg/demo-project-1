// SPDX-License-Identifier: GPL-3.0-or-later
//! Colours, sizes and fonts, in one place.

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle};
use std::sync::Arc;

pub const BACK: Color32 = Color32::from_rgb(20, 21, 25);
pub const PANEL: Color32 = Color32::from_rgb(29, 30, 36);
pub const HEADER: Color32 = Color32::from_rgb(35, 37, 44);
pub const FIELD: Color32 = Color32::from_rgb(22, 23, 28);
pub const HOVER: Color32 = Color32::from_rgb(48, 51, 61);
pub const LINE: Color32 = Color32::from_rgb(13, 14, 17);
pub const TEXT: Color32 = Color32::from_rgb(206, 209, 217);
pub const DIM: Color32 = Color32::from_rgb(135, 140, 153);
pub const BRIGHT: Color32 = Color32::from_rgb(242, 243, 247);
pub const ACCENT: Color32 = Color32::from_rgb(74, 146, 255);
pub const ACCENT_DARK: Color32 = Color32::from_rgb(38, 82, 148);
pub const PLAYHEAD: Color32 = Color32::from_rgb(255, 92, 72);
pub const SELECTED: Color32 = Color32::from_rgb(255, 176, 66);
pub const DANGER: Color32 = Color32::from_rgb(226, 84, 80);
pub const GOOD: Color32 = Color32::from_rgb(78, 190, 120);

pub const CLIP_VIDEO: Color32 = Color32::from_rgb(56, 98, 156);
pub const CLIP_AUDIO: Color32 = Color32::from_rgb(47, 120, 88);
pub const CLIP_TITLE: Color32 = Color32::from_rgb(132, 92, 152);
pub const CLIP_SOLID: Color32 = Color32::from_rgb(98, 104, 120);
pub const CLIP_ADJUST: Color32 = Color32::from_rgb(148, 112, 58);
pub const CLIP_NESTED: Color32 = Color32::from_rgb(70, 118, 132);
pub const CLIP_OFFLINE: Color32 = Color32::from_rgb(142, 42, 46);

pub const MARKER_COLORS: [[u8; 3]; 6] =
    [[74, 146, 255], [78, 190, 120], [240, 190, 70], [232, 92, 84], [190, 110, 220], [80, 200, 210]];

pub fn apply(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Small, 10.5),
            (TextStyle::Body, 12.5),
            (TextStyle::Button, 12.5),
            (TextStyle::Heading, 15.0),
        ]
        .into_iter()
        .map(|(t, size)| (t, FontId::new(size, FontFamily::Proportional)))
        .chain([(TextStyle::Monospace, FontId::new(12.0, FontFamily::Monospace))])
        .collect();
        s.spacing.item_spacing = egui::vec2(6.0, 5.0);
        s.spacing.button_padding = egui::vec2(8.0, 3.0);
        s.spacing.interact_size.y = 20.0;
        s.interaction.selectable_labels = false;
        let v = &mut s.visuals;
        *v = egui::Visuals::dark();
        v.panel_fill = PANEL;
        v.window_fill = HEADER;
        v.extreme_bg_color = FIELD;
        v.faint_bg_color = HEADER;
        v.window_stroke = Stroke::new(1.0, Color32::from_rgb(62, 65, 77));
        v.selection.bg_fill = ACCENT_DARK;
        v.selection.stroke = Stroke::new(1.0, BRIGHT);
        v.hyperlink_color = ACCENT;
        let r = CornerRadius::same(4);
        for (w, fill, text) in [
            (&mut v.widgets.noninteractive, PANEL, TEXT),
            (&mut v.widgets.inactive, Color32::from_rgb(44, 47, 56), TEXT),
            (&mut v.widgets.hovered, HOVER, BRIGHT),
            (&mut v.widgets.active, ACCENT_DARK, BRIGHT),
            (&mut v.widgets.open, HOVER, BRIGHT),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.fg_stroke = Stroke::new(1.0, text);
            w.bg_stroke = Stroke::NONE;
            w.corner_radius = r;
            w.expansion = 0.0;
        }
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);
    });
}

/// Adds system fonts for scripts the built-in font does not have, so file names and titles
/// in Nepali or Japanese are readable in the interface.
pub fn load_fonts(ctx: &egui::Context, db: &fontdb::Database) {
    let mut fonts = egui::FontDefinitions::default();
    let mut add = |name: &str, families: &[&str], first: bool| {
        for f in families {
            let q = fontdb::Query { families: &[fontdb::Family::Name(f)], ..Default::default() };
            let Some(id) = db.query(&q) else { continue };
            let Some(data) = db.with_face_data(id, |d, index| {
                let mut f = egui::FontData::from_owned(d.to_vec());
                f.index = index;
                f
            }) else {
                continue;
            };
            fonts.font_data.insert(name.into(), Arc::new(data));
            for family in [FontFamily::Proportional, FontFamily::Monospace] {
                let list = fonts.families.entry(family.clone()).or_default();
                if first && family == FontFamily::Proportional {
                    list.insert(0, name.into());
                } else {
                    list.push(name.into());
                }
            }
            return;
        }
    };
    add("ui", &["Inter", "SF Pro Text", "Segoe UI", "Noto Sans", "Helvetica Neue"], true);
    add(
        "devanagari",
        &[
            "Noto Sans Devanagari",
            "Kohinoor Devanagari",
            "Devanagari MT",
            "Devanagari Sangam MN",
            "Nirmala UI",
            "Mangal",
            "Lohit Devanagari",
            "FreeSans",
        ],
        false,
    );
    add(
        "japanese",
        &["Noto Sans CJK JP", "Noto Sans JP", "Hiragino Sans", "Yu Gothic", "Meiryo", "IPAGothic", "WenQuanYi Zen Hei"],
        false,
    );
    ctx.set_fonts(fonts);
}
