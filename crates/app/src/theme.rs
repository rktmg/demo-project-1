// SPDX-License-Identifier: GPL-3.0-or-later
//! Colours, sizes and fonts, in one place.

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle};
use crate::prefs::Look;
use std::sync::atomic::{AtomicBool, AtomicPtr, Ordering};
use std::sync::Arc;

/// The colours of a look.
#[derive(Clone, Debug)]
pub struct Theme {
    pub back: Color32,
    pub panel: Color32,
    pub header: Color32,
    pub field: Color32,
    pub hover: Color32,
    pub button: Color32,
    pub line: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub bright: Color32,
    pub accent: Color32,
    pub accent_dark: Color32,
    pub playhead: Color32,
    pub selected: Color32,
    pub danger: Color32,
    pub good: Color32,
    pub clip_video: Color32,
    pub clip_audio: Color32,
    pub clip_title: Color32,
    pub clip_solid: Color32,
    pub clip_adjust: Color32,
    pub clip_nested: Color32,
    pub clip_offline: Color32,
    pub light: bool,
}

const fn rgb(v: u32) -> Color32 {
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

impl Theme {
    pub fn new(look: Look, accent: [u8; 3]) -> Self {
        // Back, panel, header, field, hover, button, line, text, dim, bright.
        // Each look is one hue in even steps of lightness, so panels part without hard lines.
        let c: [u32; 10] = match look {
            Look::Graphite => [0x0f1012, 0x191a1d, 0x202226, 0x111214, 0x31343a, 0x292b30, 0x08090a, 0xcdd0d6, 0x8b9099, 0xf4f5f7],
            Look::Slate => [0x10131a, 0x1a1e27, 0x212632, 0x11151d, 0x323949, 0x2a303d, 0x090b10, 0xccd2dd, 0x8891a3, 0xf2f5fa],
            Look::Midnight => [0x060a14, 0x0d1322, 0x131b2e, 0x080d19, 0x21304e, 0x19243c, 0x03060c, 0xc4d0e6, 0x7a8aaa, 0xeff4ff],
            Look::Light => [0xd5d8dd, 0xf0f1f4, 0xe4e6ea, 0xffffff, 0xced3db, 0xd9dde3, 0xbcc1ca, 0x2a2e36, 0x626978, 0x0c0e13],
        };
        let light = look == Look::Light;
        let c = c.map(rgb);
        let accent = Color32::from_rgb(accent[0], accent[1], accent[2]);
        let accent_dark = accent.lerp_to_gamma(if light { Color32::WHITE } else { Color32::BLACK }, if light { 0.5 } else { 0.45 });
        let clip = |v: u32| if light { rgb(v).lerp_to_gamma(Color32::WHITE, 0.22) } else { rgb(v) };
        Self {
            back: c[0],
            panel: c[1],
            header: c[2],
            field: c[3],
            hover: c[4],
            button: c[5],
            line: c[6],
            text: c[7],
            dim: c[8],
            bright: c[9],
            accent,
            accent_dark,
            playhead: rgb(0xff5a46),
            selected: if light { rgb(0xc77400) } else { rgb(0xf7b53c) },
            danger: rgb(0xe25450),
            good: if light { rgb(0x2f9a5c) } else { rgb(0x4ebe78) },
            clip_video: clip(0x35618f),
            clip_audio: clip(0x2c6e5c),
            clip_title: clip(0x77568f),
            clip_solid: clip(0x585f6e),
            clip_adjust: clip(0x8a6a37),
            clip_nested: clip(0x3d6f7e),
            clip_offline: clip(0x8e2a2e),
            light,
        }
    }

    /// A tone between the background (0) and white (255); light looks turn it around.
    pub fn gray(&self, n: u8) -> Color32 {
        if self.light { Color32::from_gray(232 - (n as f32 * 0.86) as u8) } else { Color32::from_gray(n) }
    }

    /// Text on the accent colour and on clips, readable in every look.
    pub fn on_clip(&self) -> Color32 {
        rgb(0xf2f3f7)
    }
}

static NOW: AtomicPtr<Theme> = AtomicPtr::new(std::ptr::null_mut());

/// The look in use.
pub fn th() -> &'static Theme {
    let p = NOW.load(Ordering::Acquire);
    if p.is_null() {
        choose(Look::Graphite, ACCENT);
        return th();
    }
    // Looks are never freed: they are small, and pieces of the interface may still hold one.
    unsafe { &*p }
}

pub fn choose(look: Look, accent: [u8; 3]) {
    NOW.store(Box::leak(Box::new(Theme::new(look, accent))), Ordering::Release);
}

/// The blue of ice in the shade: what is active or chosen. The orange-red of the playhead and the
/// marigold of the selection are the other two colours with a meaning of their own.
pub const ACCENT: [u8; 3] = [82, 153, 240];

/// Sizes the whole interface shares.
pub mod size {
    /// Corners of controls, and of cards and windows.
    pub const ROUND: f32 = 5.0;
    pub const ROUND_CARD: f32 = 6.0;
    /// Bars over panels.
    pub const BAR: f32 = 34.0;
    /// One line of a list and one row of settings.
    pub const LINE: f32 = 26.0;
    pub const ROW: f32 = 22.0;
    /// From the edge of a panel to what is in it.
    pub const EDGE: f32 = 12.0;
}

static HEAVY: AtomicBool = AtomicBool::new(false);

/// The heavier cut of the interface's typeface, for headings and names.
pub fn heavy(size: f32) -> FontId {
    // Asking for a family before the toolkit has read it is an error there.
    if HEAVY.load(Ordering::Relaxed) { FontId::new(size, FontFamily::Name("heavy".into())) } else { FontId::proportional(size) }
}

/// Once per window picture: fonts that were handed over arrive with the next one.
pub fn meet_fonts(ctx: &egui::Context) {
    if !HEAVY.load(Ordering::Relaxed) && ctx.fonts(|f| f.families().contains(&FontFamily::Name("heavy".into()))) {
        HEAVY.store(true, Ordering::Relaxed);
        apply(ctx);
    }
}

pub const MARKER_COLORS: [[u8; 3]; 6] =
    [[74, 146, 255], [78, 190, 120], [240, 190, 70], [232, 92, 84], [190, 110, 220], [80, 200, 210]];

/// Hands the look to the toolkit.
pub fn apply(ctx: &egui::Context) {
    let t = th();
    ctx.set_theme(if t.light { egui::Theme::Light } else { egui::Theme::Dark });
    ctx.all_styles_mut(|s| {
        s.text_styles = [
            (TextStyle::Small, FontId::proportional(11.0)),
            (TextStyle::Body, FontId::proportional(12.5)),
            (TextStyle::Button, FontId::proportional(12.5)),
            (TextStyle::Heading, heavy(16.0)),
            (TextStyle::Monospace, FontId::monospace(12.0)),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(6.0, 6.0);
        s.spacing.button_padding = egui::vec2(10.0, 4.0);
        s.spacing.interact_size.y = 24.0;
        s.spacing.menu_margin = egui::Margin::same(6);
        s.spacing.window_margin = egui::Margin::same(18);
        s.spacing.combo_width = 90.0;
        s.spacing.scroll = egui::style::ScrollStyle { bar_width: 7.0, floating: true, ..egui::style::ScrollStyle::thin() };
        s.interaction.selectable_labels = false;
        let v = &mut s.visuals;
        *v = if t.light { egui::Visuals::light() } else { egui::Visuals::dark() };
        v.panel_fill = t.panel;
        v.window_fill = t.header;
        v.extreme_bg_color = t.field;
        v.faint_bg_color = t.header;
        v.window_stroke = Stroke::new(1.0, t.gray(62));
        v.window_corner_radius = CornerRadius::same(10);
        v.menu_corner_radius = CornerRadius::same(8);
        v.window_shadow = egui::Shadow { offset: [0, 10], blur: 32, spread: 0, color: Color32::from_black_alpha(140) };
        v.popup_shadow = egui::Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(120) };
        v.button_frame = true;
        v.selection.bg_fill = t.accent_dark;
        v.selection.stroke = Stroke::new(1.0, t.bright);
        v.hyperlink_color = t.accent;
        let r = CornerRadius::same(size::ROUND as u8);
        for (w, fill, text) in [
            (&mut v.widgets.noninteractive, t.panel, t.text),
            (&mut v.widgets.inactive, t.button, t.text),
            (&mut v.widgets.hovered, t.hover, t.bright),
            (&mut v.widgets.active, t.accent_dark, t.bright),
            (&mut v.widgets.open, t.hover, t.bright),
        ] {
            w.bg_fill = fill;
            w.weak_bg_fill = fill;
            w.fg_stroke = Stroke::new(1.0, text);
            w.bg_stroke = Stroke::NONE;
            w.corner_radius = r;
            w.expansion = 0.0;
        }
        // Empty boxes and the rails of sliders have to be seen on every panel.
        v.widgets.inactive.bg_fill = t.gray(66);
        v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, t.line);
    });
}

/// Adds system fonts for scripts the built-in font does not have, so file names and titles
/// in Nepali or Japanese are readable in the interface.
pub fn load_fonts(ctx: &egui::Context, db: &fontdb::Database) {
    let mut fonts = egui::FontDefinitions::default();
    fonts.font_data.insert("own devanagari".into(), Arc::new(egui::FontData::from_static(yc_render::DEVANAGARI[0])));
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
    for family in [FontFamily::Proportional, FontFamily::Monospace] {
        fonts.families.entry(family).or_default().push("own devanagari".into());
    }
    // The heavier cut of the first family that has one; without one the usual letters serve.
    let mut names = Vec::new();
    for f in ["Inter", "SF Pro Text", "Segoe UI", "Noto Sans", "Helvetica Neue"] {
        let q = fontdb::Query { families: &[fontdb::Family::Name(f)], weight: fontdb::Weight::SEMIBOLD, ..Default::default() };
        let Some(id) = db.query(&q).filter(|id| db.face(*id).is_some_and(|f| f.weight.0 >= 500)) else { continue };
        if let Some(data) = db.with_face_data(id, |d, index| {
            let mut f = egui::FontData::from_owned(d.to_vec());
            f.index = index;
            f
        }) {
            fonts.font_data.insert("ui heavy".into(), Arc::new(data));
            names.push("ui heavy".to_string());
        }
        break;
    }
    names.extend(fonts.families[&FontFamily::Proportional].clone());
    fonts.families.insert(FontFamily::Name("heavy".into()), names);
    ctx.set_fonts(fonts);
}
