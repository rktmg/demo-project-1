// SPDX-License-Identifier: GPL-3.0-or-later
//! The catalogue of picture effects, generators and their parameters. The pixels are made in
//! `yc-render`. Everything is described by one table, which the inspector, the library, the
//! compositing nodes and the renderer all read.

use crate::anim::Anim;
use serde::{Deserialize, Serialize};

/// How a value is shown and edited. All values are stored as numbers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Control {
    Number,
    Toggle,
    Choice(&'static [&'static str]),
    /// This value and the next two are red, green and blue.
    Color,
    /// This value and the next one are a point, as fractions of the picture from its top left.
    Point,
    /// Belongs to the `Color` or `Point` before it.
    Part,
    Angle,
}

#[derive(Clone, Copy, Debug)]
pub struct EffectParam {
    pub label: &'static str,
    pub min: f64,
    pub max: f64,
    pub default: f64,
    pub control: Control,
}

pub(crate) const fn n(label: &'static str, min: f64, max: f64, default: f64) -> EffectParam {
    EffectParam { label, min, max, default, control: Control::Number }
}
pub(crate) const fn angle(label: &'static str, default: f64) -> EffectParam {
    EffectParam { label, min: -720.0, max: 720.0, default, control: Control::Angle }
}
pub(crate) const fn on(label: &'static str, default: bool) -> EffectParam {
    EffectParam { label, min: 0.0, max: 1.0, default: default as u8 as f64, control: Control::Toggle }
}
pub(crate) const fn pick(label: &'static str, names: &'static [&'static str]) -> EffectParam {
    EffectParam { label, min: 0.0, max: names.len() as f64 - 1.0, default: 0.0, control: Control::Choice(names) }
}
pub(crate) const fn part(label: &'static str, control: Control, default: f64) -> EffectParam {
    let (min, max) = if matches!(control, Control::Color) { (0.0, 1.0) } else { (-2.0, 3.0) };
    EffectParam { label, min, max, default, control }
}

/// `rgb!("Name", r, g, b)` and `point!("Name", x, y)` expand to the entries they need.
macro_rules! list {
    (@out [$($done:tt)*]) => { &[$($done)*] };
    (@out [$($done:tt)*] color($l:literal, $r:literal, $g:literal, $b:literal), $($rest:tt)*) => {
        list!(@out [$($done)* part($l, Control::Color, $r), part("G", Control::Part, $g), part("B", Control::Part, $b),] $($rest)*)
    };
    (@out [$($done:tt)*] point($l:literal, $x:literal, $y:literal), $($rest:tt)*) => {
        list!(@out [$($done)* part($l, Control::Point, $x), part("Y", Control::Part, $y),] $($rest)*)
    };
    (@out [$($done:tt)*] $e:expr, $($rest:tt)*) => { list!(@out [$($done)* $e,] $($rest)*) };
    ($($all:tt)*) => { list!(@out [] $($all)*) };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectGroup {
    Blur,
    Light,
    Color,
    Key,
    Stylize,
    Distort,
    Time,
}

impl EffectGroup {
    pub const ALL: [EffectGroup; 7] = [
        EffectGroup::Blur,
        EffectGroup::Light,
        EffectGroup::Color,
        EffectGroup::Key,
        EffectGroup::Stylize,
        EffectGroup::Distort,
        EffectGroup::Time,
    ];
    pub fn label(self) -> &'static str {
        match self {
            EffectGroup::Blur => "Blur and Sharpen",
            EffectGroup::Light => "Light",
            EffectGroup::Color => "Color",
            EffectGroup::Key => "Keying",
            EffectGroup::Stylize => "Stylize",
            EffectGroup::Distort => "Distort",
            EffectGroup::Time => "Time",
        }
    }
}

macro_rules! effects {
    ($($id:ident $group:ident $label:literal [$($p:tt)*];)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        pub enum EffectKind { $($id),* }
        impl EffectKind {
            pub const ALL: &'static [EffectKind] = &[$(EffectKind::$id),*];
            pub fn label(self) -> &'static str { match self { $(EffectKind::$id => $label),* } }
            pub fn group(self) -> EffectGroup { match self { $(EffectKind::$id => EffectGroup::$group),* } }
            /// Lengths are pixels of a 1080-line picture, so an effect looks the same at every
            /// preview and export size.
            pub fn params(self) -> &'static [EffectParam] {
                match self { $(EffectKind::$id => { const P: &[EffectParam] = list!($($p)*); P }),* }
            }
        }
    };
}

effects! {
    GaussianBlur Blur "Gaussian Blur" [n("Radius", 0.0, 200.0, 12.0),];
    DirectionalBlur Blur "Directional Blur" [n("Length", 0.0, 400.0, 60.0), angle("Angle", 0.0),];
    ZoomBlur Blur "Zoom Blur" [n("Amount", 0.0, 1.0, 0.15), point("Center", 0.5, 0.5),];
    LensBlur Blur "Lens Blur" [n("Radius", 0.0, 80.0, 14.0), n("Highlights", 0.0, 4.0, 1.0),];
    TiltShift Blur "Tilt-Shift" [n("Blur", 0.0, 100.0, 24.0), n("Position", 0.0, 1.0, 0.5), n("Sharp Area", 0.0, 1.0, 0.25), n("Falloff", 0.01, 1.0, 0.25), angle("Angle", 0.0),];
    Sharpen Blur "Sharpen" [n("Amount", 0.0, 5.0, 0.6), n("Radius", 0.5, 20.0, 1.5),];
    Denoise Blur "Noise Reduction" [n("Strength", 0.0, 1.0, 0.4), n("Radius", 1.0, 8.0, 3.0), n("Color Strength", 0.0, 1.0, 0.6),];
    Glow Light "Glow" [n("Threshold", 0.0, 1.0, 0.65), n("Radius", 0.0, 300.0, 45.0), n("Strength", 0.0, 4.0, 0.8), color("Tint", 1.0, 1.0, 1.0),];
    LightRays Light "Light Rays" [n("Threshold", 0.0, 1.0, 0.7), n("Length", 0.0, 1.0, 0.45), n("Strength", 0.0, 4.0, 0.9), point("Source", 0.5, 0.2),];
    LensFlare Light "Lens Flare" [n("Brightness", 0.0, 3.0, 1.0), n("Size", 0.1, 4.0, 1.0), point("Source", 0.25, 0.25), color("Tint", 1.0, 0.85, 0.65),];
    Vignette Light "Vignette" [n("Amount", 0.0, 1.0, 0.6), n("Size", 0.0, 1.5, 0.75), n("Softness", 0.01, 1.0, 0.5),];
    Invert Color "Invert" [n("Mix", 0.0, 1.0, 1.0),];
    BlackWhite Color "Black and White" [n("Mix", 0.0, 1.0, 1.0), n("Red", -1.0, 2.0, 0.21), n("Green", -1.0, 2.0, 0.72), n("Blue", -1.0, 2.0, 0.07),];
    Duotone Color "Duotone" [n("Mix", 0.0, 1.0, 1.0), color("Shadows", 0.05, 0.08, 0.3), color("Highlights", 1.0, 0.85, 0.6),];
    ColorReplace Color "Color Replace" [color("From", 0.8, 0.1, 0.1), color("To", 0.1, 0.3, 0.8), n("Tolerance", 0.0, 1.0, 0.15), n("Softness", 0.0, 1.0, 0.15),];
    ColorSpace Color "Color Space Transform" [pick("From", crate::colorspace::NAMES), pick("Tone Mapping", crate::colorspace::TONE_NAMES), n("Exposure", -8.0, 8.0, 0.0),];
    ChannelMixer Color "Channel Mixer" [n("Red from Red", -2.0, 2.0, 1.0), n("Red from Green", -2.0, 2.0, 0.0), n("Red from Blue", -2.0, 2.0, 0.0), n("Green from Red", -2.0, 2.0, 0.0), n("Green from Green", -2.0, 2.0, 1.0), n("Green from Blue", -2.0, 2.0, 0.0), n("Blue from Red", -2.0, 2.0, 0.0), n("Blue from Green", -2.0, 2.0, 0.0), n("Blue from Blue", -2.0, 2.0, 1.0),];
    ChromaKey Key "Chroma Key" [n("Key Hue", 0.0, 360.0, 120.0), n("Tolerance", 0.0, 180.0, 45.0), n("Softness", 0.0, 90.0, 20.0), n("Despill", 0.0, 1.0, 0.8), n("Shrink", 0.0, 20.0, 0.0), n("Edge Blur", 0.0, 20.0, 0.0),];
    LumaKey Key "Luma Key" [n("Low", 0.0, 1.0, 0.1), n("High", 0.0, 1.0, 1.0), n("Softness", 0.0, 1.0, 0.1), on("Invert", false),];
    Mosaic Stylize "Mosaic" [n("Block Size", 1.0, 400.0, 24.0),];
    FilmGrain Stylize "Film Grain" [n("Amount", 0.0, 1.0, 0.15), n("Size", 0.5, 6.0, 1.4), on("Color", false),];
    Posterize Stylize "Posterize" [n("Levels", 2.0, 32.0, 6.0),];
    Emboss Stylize "Emboss" [n("Amount", 0.0, 8.0, 2.0), angle("Angle", 45.0), n("Mix", 0.0, 1.0, 1.0),];
    EdgeDetect Stylize "Edge Detect" [n("Strength", 0.0, 8.0, 2.0), on("Keep Color", false), on("Invert", false),];
    Sketch Stylize "Pencil Sketch" [n("Detail", 0.5, 20.0, 5.0), n("Contrast", 0.2, 4.0, 1.4), on("Color", false),];
    Halftone Stylize "Halftone" [n("Dot Size", 2.0, 60.0, 9.0), angle("Angle", 30.0), on("Color", true),];
    OldTv Stylize "CRT Screen" [n("Scan Lines", 0.0, 1.0, 0.5), n("Line Size", 1.0, 20.0, 3.0), n("Curvature", 0.0, 0.5, 0.12), n("Glow", 0.0, 1.0, 0.3),];
    Vhs Stylize "VHS" [n("Amount", 0.0, 1.0, 0.6), n("Color Bleed", 0.0, 60.0, 16.0), n("Noise", 0.0, 1.0, 0.3), n("Tracking", 0.0, 1.0, 0.3),];
    Glitch Stylize "Glitch" [n("Amount", 0.0, 1.0, 0.5), n("Block Size", 4.0, 200.0, 40.0), n("Color Split", 0.0, 80.0, 14.0), n("Speed", 0.1, 30.0, 8.0),];
    FilmDamage Stylize "Film Damage" [n("Scratches", 0.0, 1.0, 0.4), n("Dust", 0.0, 1.0, 0.4), n("Flicker", 0.0, 1.0, 0.25), n("Jitter", 0.0, 20.0, 2.0),];
    Letterbox Stylize "Letterbox" [n("Aspect", 0.2, 5.0, 2.39), color("Color", 0.0, 0.0, 0.0),];
    DropShadow Stylize "Drop Shadow" [n("Distance", 0.0, 200.0, 14.0), angle("Angle", 45.0), n("Blur", 0.0, 100.0, 16.0), n("Opacity", 0.0, 1.0, 0.6), color("Color", 0.0, 0.0, 0.0),];
    Outline Stylize "Outline" [n("Width", 0.0, 60.0, 6.0), n("Opacity", 0.0, 1.0, 1.0), color("Color", 1.0, 1.0, 1.0),];
    RoundCorners Stylize "Round Corners" [n("Radius", 0.0, 540.0, 48.0), n("Softness", 0.0, 60.0, 1.0),];
    LensDistortion Distort "Lens Distortion" [n("Amount", -1.0, 1.0, 0.15), n("Zoom", 0.5, 2.0, 1.0),];
    ChromaticAberration Distort "Chromatic Aberration" [n("Amount", 0.0, 60.0, 6.0), on("From the Middle", true), angle("Angle", 0.0),];
    Wave Distort "Wave" [n("Height", 0.0, 200.0, 14.0), n("Length", 4.0, 2000.0, 220.0), n("Speed", -10.0, 10.0, 0.6), angle("Angle", 0.0),];
    Ripple Distort "Ripple" [n("Height", 0.0, 100.0, 12.0), n("Length", 4.0, 1000.0, 90.0), n("Speed", -10.0, 10.0, 1.0), point("Center", 0.5, 0.5),];
    Swirl Distort "Swirl" [angle("Angle", 90.0), n("Radius", 0.01, 2.0, 0.5), point("Center", 0.5, 0.5),];
    Bulge Distort "Bulge and Pinch" [n("Amount", -1.0, 1.0, 0.4), n("Radius", 0.01, 2.0, 0.5), point("Center", 0.5, 0.5),];
    Mirror Distort "Mirror" [pick("Side", &["Left to right", "Right to left", "Top to bottom", "Bottom to top"]), n("Position", 0.0, 1.0, 0.5),];
    Kaleidoscope Distort "Kaleidoscope" [n("Segments", 2.0, 24.0, 6.0), angle("Rotation", 0.0), n("Zoom", 0.1, 4.0, 1.0), point("Center", 0.5, 0.5),];
    CornerPin Distort "Corner Pin" [point("Top Left", 0.0, 0.0), point("Top Right", 1.0, 0.0), point("Bottom Right", 1.0, 1.0), point("Bottom Left", 0.0, 1.0),];
    CameraShake Distort "Camera Shake" [n("Amount", 0.0, 200.0, 16.0), n("Rotation", 0.0, 20.0, 0.6), n("Speed", 0.1, 20.0, 2.5), on("Fill Edges", true),];
    Tile Distort "Tile" [n("Columns", 1.0, 20.0, 3.0), n("Rows", 1.0, 20.0, 3.0), on("Mirror", false),];
    Echo Time "Echo" [n("Echoes", 1.0, 12.0, 4.0), n("Frames Apart", 1.0, 60.0, 3.0), n("Decay", 0.0, 1.0, 0.6), pick("Mix", &["Average", "Lighten", "Add"]),];
    FrameBlend Time "Motion Trails" [n("Frames", 1.0, 16.0, 4.0),];
    Stutter Time "Stop Motion" [n("Hold Frames", 1.0, 60.0, 3.0),];
    Strobe Time "Strobe" [n("Every", 2.0, 120.0, 8.0), n("Length", 1.0, 60.0, 2.0), color("Color", 1.0, 1.0, 1.0), n("Opacity", 0.0, 1.0, 1.0),];
}

pub(crate) fn defaults(params: &[EffectParam]) -> Vec<Anim> {
    params.iter().map(|p| Anim::new(p.default)).collect()
}

/// Fills in values that data from another version does not have.
pub(crate) fn repair_values(params: &[EffectParam], values: &mut Vec<Anim>) {
    values.truncate(params.len());
    while values.len() < params.len() {
        values.push(Anim::new(params[values.len()].default));
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Effect {
    pub kind: EffectKind,
    pub enabled: bool,
    pub values: Vec<Anim>,
}

impl Effect {
    pub fn new(kind: EffectKind) -> Self {
        Self { kind, enabled: true, values: defaults(kind.params()) }
    }

    pub fn at(&self, i: usize, frame: i64) -> f64 {
        self.values.get(i).map_or_else(|| self.kind.params()[i].default, |a| a.at(frame))
    }

    pub fn repair(&mut self) {
        repair_values(self.kind.params(), &mut self.values);
    }
}

// ---- generators ---------------------------------------------------------------------------

macro_rules! generators {
    ($($id:ident $label:literal [$($p:tt)*];)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum GeneratorKind { $($id),* }
        impl GeneratorKind {
            pub const ALL: &'static [GeneratorKind] = &[$(GeneratorKind::$id),*];
            pub fn label(self) -> &'static str { match self { $(GeneratorKind::$id => $label),* } }
            pub fn params(self) -> &'static [EffectParam] {
                match self { $(GeneratorKind::$id => { const P: &[EffectParam] = list!($($p)*); P }),* }
            }
        }
    };
}

generators! {
    Gradient "Gradient" [pick("Shape", &["Linear", "Radial"]), angle("Angle", 90.0), color("Start", 0.08, 0.1, 0.22), color("End", 0.55, 0.3, 0.45), n("Offset", -1.0, 1.0, 0.0),];
    ColorBars "Color Bars" [];
    Checkerboard "Checkerboard" [n("Size", 2.0, 600.0, 90.0), color("First", 0.16, 0.16, 0.18), color("Second", 0.3, 0.3, 0.33),];
    Grid "Grid" [n("Size", 4.0, 800.0, 120.0), n("Line", 0.5, 40.0, 2.0), color("Lines", 0.9, 0.9, 0.95), color("Background", 0.08, 0.09, 0.12),];
    Clouds "Clouds" [n("Size", 10.0, 2000.0, 420.0), n("Detail", 1.0, 8.0, 5.0), n("Contrast", 0.1, 4.0, 1.4), n("Speed", 0.0, 5.0, 0.3), color("Low", 0.02, 0.05, 0.12), color("High", 0.7, 0.8, 0.95),];
    WhiteNoise "White Noise" [n("Size", 1.0, 40.0, 2.0), on("Color", false),];
    Countdown "Countdown" [n("Start At", 1.0, 60.0, 5.0), color("Color", 0.92, 0.9, 0.84), color("Background", 0.12, 0.12, 0.12),];
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Generator {
    pub kind: GeneratorKind,
    pub values: Vec<Anim>,
}

impl Generator {
    pub fn new(kind: GeneratorKind) -> Self {
        Self { kind, values: defaults(kind.params()) }
    }
    pub fn at(&self, i: usize, frame: i64) -> f64 {
        self.values.get(i).map_or_else(|| self.kind.params()[i].default, |a| a.at(frame))
    }
    pub fn repair(&mut self) {
        repair_values(self.kind.params(), &mut self.values);
    }
}

pub(crate) use list;
