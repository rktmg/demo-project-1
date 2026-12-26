// SPDX-License-Identifier: GPL-3.0-or-later
//! Colours, sizes and fonts, in one place.

use eframe::egui::{self, Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle};
use crate::prefs::Look;
use std::sync::atomic::{AtomicPtr, Ordering};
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
        let c: [u32; 10] = match look {
            Look::Slate => [0x141519, 0x1d1e24, 0x23252c, 0x16171c, 0x30333d, 0x2c2f38, 0x0d0e11, 0xced1d9, 0x878c99, 0xf2f3f7],
            Look::Graphite => [0x1b1b1b, 0x262626, 0x2e2e2e, 0x1e1e1e, 0x3b3b3b, 0x373737, 0x121212, 0xd2d2d2, 0x8e8e8e, 0xf5f5f5],
            Look::Midnight => [0x070b16, 0x0e1424, 0x141c30, 0x0a101e, 0x203050, 0x1a2640, 0x04070e, 0xc6d2e8, 0x7787a6, 0xf0f5ff],
            Look::Light => [0xd3d6dc, 0xe9ebef, 0xdde0e6, 0xfafbfc, 0xc8cdd8, 0xcfd3dc, 0xb4b9c4, 0x2b2f38, 0x666c7a, 0x0e1016],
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
            playhead: rgb(0xff5c48),
            selected: if light { rgb(0xd97800) } else { rgb(0xffb042) },
            danger: rgb(0xe25450),
            good: if light { rgb(0x2f9a5c) } else { rgb(0x4ebe78) },
            clip_video: clip(0x38629c),
            clip_audio: clip(0x2f7858),
            clip_title: clip(0x845c98),
            clip_solid: clip(0x626878),
            clip_adjust: clip(0x94703a),
            clip_nested: clip(0x467684),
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
        choose(Look::Slate, [74, 146, 255]);
        return th();
    }
    // Looks are never freed: they are small, and pieces of the interface may still hold one.
    unsafe { &*p }
}

pub fn choose(look: Look, accent: [u8; 3]) {
    NOW.store(Box::leak(Box::new(Theme::new(look, accent))), Ordering::Release);
}

pub const MARKER_COLORS: [[u8; 3]; 6] =
    [[74, 146, 255], [78, 190, 120], [240, 190, 70], [232, 92, 84], [190, 110, 220], [80, 200, 210]];

/// Hands the look to the toolkit.
pub fn apply(ctx: &egui::Context) {
    let t = th();
    ctx.set_theme(if t.light { egui::Theme::Light } else { egui::Theme::Dark });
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
        *v = if t.light { egui::Visuals::light() } else { egui::Visuals::dark() };
        v.panel_fill = t.panel;
        v.window_fill = t.header;
        v.extreme_bg_color = t.field;
        v.faint_bg_color = t.header;
        v.window_stroke = Stroke::new(1.0, t.gray(70));
        v.selection.bg_fill = t.accent_dark;
        v.selection.stroke = Stroke::new(1.0, t.bright);
        v.hyperlink_color = t.accent;
        let r = CornerRadius::same(4);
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
    ctx.set_fonts(fonts);
}
