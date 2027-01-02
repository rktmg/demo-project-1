// SPDX-License-Identifier: GPL-3.0-or-later
//! Project, media pool, timelines, tracks and clips. Clips and media items sit behind `Arc`, so
//! a copy of a whole project (one undo step, one render snapshot) costs a few pointers.

use crate::audiofx::{AudioFx, Automation, Bus, BusSend};
use crate::comp::Comp;
use crate::curve::Curve;
use crate::effects::{Effect, Generator};
use crate::grade::{Grade, Still};
use crate::params::{ParamId, Params};
use crate::path::Motion;
use crate::time::Rational;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub type Id = u64;

fn yes() -> bool {
    true
}
fn is_true(b: &bool) -> bool {
    *b
}
fn is_false(b: &bool) -> bool {
    !*b
}
fn one() -> f64 {
    1.0
}
fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

// ---- media pool ---------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum MediaKind {
    Video,
    Audio,
    Image,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MediaItem {
    pub id: Id,
    pub path: PathBuf,
    /// Path from the project file's folder, so a moved project folder still finds its media.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relative: Option<PathBuf>,
    pub name: String,
    pub kind: MediaKind,
    pub duration_us: i64,
    /// Size as displayed: rotation and pixel aspect are applied.
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default = "default_fps")]
    pub fps: Rational,
    #[serde(default)]
    pub has_audio: bool,
    #[serde(default)]
    pub channels: u32,
    #[serde(default)]
    pub codec: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub bin: String,
    /// The colour matrix is BT.601 (else BT.709).
    #[serde(default)]
    pub bt601: bool,
    /// Bits per channel.
    #[serde(default = "eight")]
    pub depth: u8,
    /// Index into `colorspace::NAMES`: how the camera wrote the colours.
    #[serde(default, skip_serializing_if = "is_default")]
    pub space: usize,
    /// Whether the picture may be see-through.
    #[serde(default = "yes")]
    pub alpha: bool,
    /// A smaller copy that is quick to decode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proxy: Option<PathBuf>,
    /// Timecode of the first frame, from the camera.
    #[serde(default, skip_serializing_if = "is_default")]
    pub start_timecode: i64,
    #[serde(default, skip_serializing_if = "is_default")]
    pub notes: String,
    /// 0 to 5 stars.
    #[serde(default, skip_serializing_if = "is_default")]
    pub rating: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<Marker>,
}

fn eight() -> u8 {
    8
}

fn default_fps() -> Rational {
    Rational::new(25, 1)
}

impl MediaItem {
    /// An item that only names a file; probing fills in the rest.
    pub fn stub(path: PathBuf, kind: MediaKind) -> Self {
        Self {
            id: 0,
            name: path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default(),
            path,
            relative: None,
            kind,
            duration_us: 0,
            width: 0,
            height: 0,
            fps: default_fps(),
            has_audio: false,
            channels: 0,
            codec: String::new(),
            bin: String::new(),
            bt601: false,
            depth: 8,
            space: 0,
            alpha: true,
            proxy: None,
            start_timecode: 0,
            notes: String::new(),
            rating: 0,
            color: None,
            markers: Vec::new(),
        }
    }

    pub fn has_video(&self) -> bool {
        self.kind != MediaKind::Audio
    }
}

// ---- clips --------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Align {
    Left,
    #[default]
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Title {
    pub text: String,
    pub font: String,
    /// Pixels in timeline space.
    pub size: f32,
    pub bold: bool,
    pub italic: bool,
    pub color: [u8; 4],
    pub align: Align,
    /// Block position, fraction of the frame from the top left.
    pub x: f32,
    pub y: f32,
    pub background: [u8; 4],
    pub outline: f32,
    pub outline_color: [u8; 4],
    pub shadow: bool,
    /// Extra space between letters, in thousandths of the size.
    #[serde(default)]
    pub tracking: f32,
    #[serde(default = "line_height")]
    pub line_height: f32,
    #[serde(default)]
    pub motion: TitleMotion,
    /// Frames the motion takes at the start, and at the end where it has one.
    #[serde(default = "motion_frames")]
    pub motion_frames: i64,
}

fn line_height() -> f32 {
    1.2
}
fn motion_frames() -> i64 {
    20
}

/// Ways a title comes and goes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TitleMotion {
    #[default]
    None,
    /// Letter by letter.
    WriteOn,
    FadeLetters,
    /// Each line rises into place.
    Rise,
    /// Letters grow into place.
    Pop,
    /// Rolls up through the frame over the whole clip.
    Roll,
    /// Runs from right to left over the whole clip.
    Crawl,
}

impl TitleMotion {
    pub const ALL: [TitleMotion; 7] = [
        TitleMotion::None,
        TitleMotion::WriteOn,
        TitleMotion::FadeLetters,
        TitleMotion::Rise,
        TitleMotion::Pop,
        TitleMotion::Roll,
        TitleMotion::Crawl,
    ];
    pub fn label(self) -> &'static str {
        match self {
            TitleMotion::None => "None",
            TitleMotion::WriteOn => "Write On",
            TitleMotion::FadeLetters => "Fade Letters",
            TitleMotion::Rise => "Rise",
            TitleMotion::Pop => "Pop",
            TitleMotion::Roll => "Roll",
            TitleMotion::Crawl => "Crawl",
        }
    }
}

impl Default for Title {
    fn default() -> Self {
        Self {
            text: "Basic Title".into(),
            font: String::new(),
            size: 96.0,
            bold: false,
            italic: false,
            color: [255; 4],
            align: Align::Center,
            x: 0.5,
            y: 0.5,
            background: [0; 4],
            outline: 0.0,
            outline_color: [0, 0, 0, 255],
            shadow: false,
            tracking: 0.0,
            line_height: 1.2,
            motion: TitleMotion::None,
            motion_frames: 20,
        }
    }
}

impl Title {
    pub fn lower_third() -> Self {
        Self {
            text: "Name\nRole".into(),
            size: 54.0,
            align: Align::Left,
            x: 0.07,
            y: 0.82,
            background: [0, 0, 0, 170],
            ..Self::default()
        }
    }

    /// The look of subtitles unless a track says otherwise.
    pub fn caption() -> Self {
        Self {
            text: String::new(),
            size: 54.0,
            y: 0.88,
            outline: 3.0,
            ..Self::default()
        }
    }

    /// Ready-made titles of the library: name, text and look.
    pub fn presets() -> Vec<(&'static str, Title)> {
        let base = Title::default;
        vec![
            ("Text", base()),
            ("Lower Third", Title::lower_third()),
            ("Lower Third Right", Title { align: Align::Right, x: 0.93, ..Title::lower_third() }),
            ("Text Box", Title { background: [20, 24, 34, 220], size: 72.0, ..base() }),
            ("Outlined", Title { bold: true, outline: 6.0, size: 120.0, ..base() }),
            ("Write On", Title { motion: TitleMotion::WriteOn, motion_frames: 48, ..base() }),
            ("Fade Letters", Title { motion: TitleMotion::FadeLetters, motion_frames: 36, ..base() }),
            ("Rise", Title { motion: TitleMotion::Rise, bold: true, ..base() }),
            ("Pop", Title { motion: TitleMotion::Pop, bold: true, size: 130.0, ..base() }),
            (
                "Rolling Credits",
                Title {
                    text: "Directed by\nName\n\nEdited by\nName\n\nMusic\nName\n\nThank you".into(),
                    motion: TitleMotion::Roll,
                    size: 60.0,
                    ..base()
                },
            ),
            ("Crawl", Title { motion: TitleMotion::Crawl, size: 54.0, y: 0.92, ..base() }),
        ]
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ClipKind {
    Media { media: Id },
    Title(Title),
    Solid([u8; 3]),
    /// Applies its grade and effects to everything below it.
    Adjustment,
    Generator(Generator),
    /// Another timeline: a compound clip or a multicam clip.
    Nested { timeline: Id },
    /// A subtitle.
    Caption(String),
    /// A picture made only by the clip's node graph.
    Composition,
}

macro_rules! transitions {
    ($($id:ident $label:literal,)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum TransitionKind {
            $($id,)*
            /// Sound: equal power (+3 dB).
            CrossFade,
            /// Sound: straight gains (0 dB), for the same sound on both sides.
            LinearFade,
        }
        impl TransitionKind {
            pub const VIDEO: &'static [TransitionKind] = &[$(TransitionKind::$id),*];
            pub const AUDIO: &'static [TransitionKind] = &[TransitionKind::CrossFade, TransitionKind::LinearFade];
            pub fn label(self) -> &'static str {
                match self {
                    $(TransitionKind::$id => $label,)*
                    TransitionKind::CrossFade => "Cross Fade +3 dB",
                    TransitionKind::LinearFade => "Cross Fade 0 dB",
                }
            }
        }
    };
}

transitions! {
    CrossDissolve "Cross Dissolve",
    AdditiveDissolve "Additive Dissolve",
    BlurDissolve "Blur Dissolve",
    DipToBlack "Dip to Black",
    DipToWhite "Dip to White",
    NoiseDissolve "Noise Dissolve",
    PixelDissolve "Mosaic Dissolve",
    WipeLeft "Wipe Left",
    WipeRight "Wipe Right",
    WipeUp "Wipe Up",
    WipeDown "Wipe Down",
    DiagonalWipe "Diagonal Wipe",
    ClockWipe "Clock Wipe",
    BarnDoor "Barn Door",
    Blinds "Venetian Blinds",
    Checker "Checkerboard",
    IrisCircle "Iris Circle",
    IrisDiamond "Iris Diamond",
    IrisStar "Iris Star",
    Slide "Slide",
    SlideUp "Slide Up",
    Push "Push",
    PushUp "Push Up",
    Split "Split",
    Zoom "Zoom",
    CrossZoom "Cross Zoom",
    Spin "Spin",
    WhipPan "Whip Pan",
    Glitch "Glitch",
    LightLeak "Light Leak",
}

impl TransitionKind {
    pub fn is_audio(self) -> bool {
        Self::AUDIO.contains(&self)
    }
}

/// Where a transition lies on its cut.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Alignment {
    #[default]
    Center,
    /// Starts at the cut.
    Start,
    /// Ends at the cut.
    End,
}

impl Alignment {
    pub const ALL: [Alignment; 3] = [Alignment::Center, Alignment::Start, Alignment::End];
    pub fn label(self) -> &'static str {
        match self {
            Alignment::Center => "Center on Edit",
            Alignment::Start => "Start on Edit",
            Alignment::End => "End on Edit",
        }
    }
}

/// At a cut a transition belongs to the head of the incoming clip. At a free end it fades from
/// or to nothing, inside the clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transition {
    pub kind: TransitionKind,
    pub duration: i64,
    #[serde(default, skip_serializing_if = "is_default")]
    pub align: Alignment,
    /// Runs the other way round.
    #[serde(default, skip_serializing_if = "is_default")]
    pub reverse: bool,
}

impl Transition {
    pub fn new(kind: TransitionKind, duration: i64) -> Self {
        Self { kind, duration, align: Alignment::Center, reverse: false }
    }
    pub fn before_cut(&self) -> i64 {
        match self.align {
            Alignment::Center => self.duration / 2,
            Alignment::Start => 0,
            Alignment::End => self.duration,
        }
    }
    pub fn after_cut(&self) -> i64 {
        self.duration - self.before_cut()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum BlendMode {
    #[default]
    Normal,
    Add,
    Screen,
    Lighten,
    Multiply,
    Darken,
    Overlay,
    SoftLight,
    Difference,
    HardLight,
    ColorDodge,
    ColorBurn,
    Exclusion,
    Subtract,
    Hue,
    Saturation,
    Color,
    Luminosity,
}

impl BlendMode {
    pub const ALL: [BlendMode; 18] = [
        BlendMode::Normal,
        BlendMode::Add,
        BlendMode::Screen,
        BlendMode::Lighten,
        BlendMode::Multiply,
        BlendMode::Darken,
        BlendMode::Overlay,
        BlendMode::SoftLight,
        BlendMode::Difference,
        BlendMode::HardLight,
        BlendMode::ColorDodge,
        BlendMode::ColorBurn,
        BlendMode::Exclusion,
        BlendMode::Subtract,
        BlendMode::Hue,
        BlendMode::Saturation,
        BlendMode::Color,
        BlendMode::Luminosity,
    ];
    pub fn label(self) -> &'static str {
        crate::comp::BLENDS[self as usize]
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Marker {
    pub frame: i64,
    pub name: String,
    #[serde(default)]
    pub note: String,
    pub color: [u8; 3],
}

/// Luma, red, green and blue.
pub type Curves = [Curve; 4];

fn no_curves(c: &Curves) -> bool {
    c.iter().all(Curve::is_identity)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    pub id: Id,
    pub kind: ClipKind,
    pub name: String,
    pub start: i64,
    pub duration: i64,
    /// The lowest source time the clip uses, also when it is reversed.
    #[serde(default)]
    pub source_in_us: i64,
    /// Length of the media; 0 = unlimited (stills, titles, solids).
    #[serde(default)]
    pub source_duration_us: i64,
    #[serde(default = "one")]
    pub speed: f64,
    #[serde(default, skip_serializing_if = "is_false")]
    pub reverse: bool,
    #[serde(default = "yes", skip_serializing_if = "is_true")]
    pub enabled: bool,
    /// Clips that share a non-zero group are the picture and sound of one source.
    #[serde(default)]
    pub link: Id,
    #[serde(default)]
    pub params: Params,
    /// Only read from old project files; the curves live in the grade's nodes.
    #[serde(default, skip_serializing_if = "no_curves")]
    pub curves: Curves,
    #[serde(default)]
    pub blend: BlendMode,
    #[serde(default, skip_serializing_if = "is_false")]
    pub flip_h: bool,
    #[serde(default, skip_serializing_if = "is_false")]
    pub flip_v: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<Effect>,
    #[serde(default)]
    pub fade_in: i64,
    #[serde(default)]
    pub fade_out: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition_in: Option<Transition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transition_out: Option<Transition>,
    /// Clip-local frames.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<Marker>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub grade: Grade,
    /// The Compositing page's graph; it runs before the effects and the grade.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comp: Option<Arc<Comp>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub audio_fx: Vec<AudioFx>,
    /// The pitch follows the speed, as on a tape.
    #[serde(default, skip_serializing_if = "is_default")]
    pub tape: bool,
    /// The angle a multicam clip shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub angle: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stabilize: Option<Stabilize>,
    /// How frames between two source frames are made.
    #[serde(default, skip_serializing_if = "is_default")]
    pub between: Between,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub zoom_move: Option<ZoomMove>,
}

/// Frames that lie between two frames of the source, in slow motion or at another rate.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Between {
    #[default]
    Nearest,
    Blend,
    /// Follows the movement in the picture.
    Flow,
}

impl Between {
    pub const ALL: [Between; 3] = [Between::Nearest, Between::Blend, Between::Flow];
    pub fn label(self) -> &'static str {
        match self {
            Between::Nearest => "Nearest",
            Between::Blend => "Frame Blend",
            Between::Flow => "Optical Flow",
        }
    }
}

/// The measured camera path of a clip and how much of it is taken out.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stabilize {
    /// Indexed by source frame; each step adds up all movement since the first.
    pub path: Arc<Motion>,
    /// 0 to 1: how strongly.
    pub strength: f32,
    /// Seconds of movement that are smoothed over; a locked camera when `lock` is set.
    pub smooth: f32,
    #[serde(default)]
    pub lock: bool,
    /// Zoom in until no border shows.
    #[serde(default = "yes")]
    pub fill: bool,
}

/// A slow move from one part of the picture to another (Dynamic Zoom).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ZoomMove {
    /// Centre as a fraction of the frame, and width as a fraction of the frame's.
    pub from: [f32; 3],
    pub to: [f32; 3],
    #[serde(default)]
    pub ease: crate::anim::Interp,
}

impl Default for ZoomMove {
    fn default() -> Self {
        Self { from: [0.5, 0.5, 1.0], to: [0.5, 0.5, 0.75], ease: crate::anim::Interp::Linear }
    }
}

impl Clip {
    pub fn new(kind: ClipKind, name: impl Into<String>, start: i64, duration: i64) -> Self {
        Self {
            id: 0,
            kind,
            name: name.into(),
            start,
            duration,
            source_in_us: 0,
            source_duration_us: 0,
            speed: 1.0,
            reverse: false,
            enabled: true,
            link: 0,
            params: Params::default(),
            curves: Default::default(),
            blend: BlendMode::Normal,
            flip_h: false,
            flip_v: false,
            effects: Vec::new(),
            fade_in: 0,
            fade_out: 0,
            transition_in: None,
            transition_out: None,
            markers: Vec::new(),
            color: None,
            grade: Grade::default(),
            comp: None,
            audio_fx: Vec::new(),
            tape: false,
            angle: None,
            stabilize: None,
            between: Between::Nearest,
            zoom_move: None,
        }
    }

    pub fn end(&self) -> i64 {
        self.start + self.duration
    }

    pub fn contains(&self, frame: i64) -> bool {
        frame >= self.start && frame < self.end()
    }

    pub fn media_id(&self) -> Option<Id> {
        match self.kind {
            ClipKind::Media { media } => Some(media),
            _ => None,
        }
    }

    pub fn nested_id(&self) -> Option<Id> {
        match self.kind {
            ClipKind::Nested { timeline } => Some(timeline),
            _ => None,
        }
    }

    /// The speed curve, when the clip has one. A reversed clip plays at one speed.
    pub fn ramp(&self) -> Option<&crate::anim::Anim> {
        self.params.anim(ParamId::Speed).filter(|_| !self.reverse)
    }

    /// Speed at a clip-local frame, 1 = as recorded.
    pub fn speed_at(&self, local: f64) -> f64 {
        self.speed * self.ramp().map_or(1.0, |r| r.at_f(local) / 100.0)
    }

    /// Source time from the clip's first frame to a clip-local position.
    pub fn span_us_f(&self, x: f64, fps: Rational) -> f64 {
        let frame_us = 1e6 * fps.den as f64 / fps.num as f64;
        let Some(r) = self.ramp() else { return x * self.speed * frame_us };
        // Sum of the speed over whole frames, then the rest. Outside the keys it is constant.
        let sum = |from: f64, to: f64| -> f64 {
            let (first, last) = match (r.keys.first(), r.keys.last()) {
                (Some(a), Some(b)) => (a.frame as f64, b.frame as f64),
                _ => return (to - from) * r.base / 100.0,
            };
            let mut total = 0.0;
            let mut at = from;
            if at < first {
                let end = to.min(first);
                total += (end - at) * r.at_f(first) / 100.0;
                at = end;
            }
            while at < to.min(last) {
                let next = (at.floor() + 1.0).min(to).min(last);
                total += (next - at) * r.at_f((at + next) / 2.0) / 100.0;
                at = next;
            }
            total + (to - at).max(0.0) * r.at_f(last) / 100.0
        };
        let v = if x >= 0.0 { sum(0.0, x) } else { -sum(x, 0.0) };
        v * self.speed * frame_us
    }

    /// Source time covered by the first `frames` timeline frames.
    pub fn span_us(&self, frames: i64, fps: Rational) -> i64 {
        if self.speed == 1.0 && self.ramp().is_none() {
            fps.frames_to_us(frames)
        } else {
            self.span_us_f(frames as f64, fps).round() as i64
        }
    }

    /// Source time shown at a clip-local frame. Defined outside the clip as well: transitions
    /// show the handles.
    pub fn source_us(&self, local: i64, fps: Rational) -> i64 {
        let x = if self.reverse { self.duration - 1 - local } else { local };
        self.source_in_us + self.span_us(x, fps)
    }

    /// Whole timeline frames that fit into a stretch of media at a speed.
    fn frames_in(us: i64, speed: f64, fps: Rational) -> i64 {
        // A little tolerance, or rounding to microseconds would hide the last whole frame.
        fps.us_to_frames((us as f64 / speed) as i64 + 1).max(0)
    }

    /// Frames of media before the head and after the tail; `i64::MAX` when unlimited.
    pub fn handles(&self, fps: Rational) -> (i64, i64) {
        if self.source_duration_us == 0 {
            return (i64::MAX, i64::MAX);
        }
        let used = self.source_in_us + self.span_us(self.duration, fps);
        // Before the first and after the last key the speed stays what it is there.
        let (first, last) = match self.ramp().map(|r| (r.keys.first(), r.keys.last())) {
            Some((Some(a), Some(b))) if a.frame > 0 || b.frame > self.duration => {
                // Keys beyond the ends would bend the handles; the slowest estimate is safe.
                let top = self.ramp().unwrap().keys.iter().map(|k| k.value).fold(0.0, f64::max) / 100.0;
                (self.speed * top, self.speed * top)
            }
            _ => (self.speed_at(-1.0), self.speed_at(self.duration as f64)),
        };
        let low = Self::frames_in(self.source_in_us, first, fps);
        let high = Self::frames_in(self.source_duration_us - used, last, fps);
        if self.reverse { (high, low) } else { (low, high) }
    }

    /// Moves the head by `by` frames (positive = shorter). Keyframes stay on the picture.
    pub fn trim_head(&mut self, by: i64, fps: Rational) {
        if !self.reverse {
            self.source_in_us += self.span_us(by, fps);
            if self.source_duration_us > 0 {
                self.source_in_us = self.source_in_us.max(0);
            }
        }
        self.start += by;
        self.duration -= by;
        self.shift_local(-by);
        self.limit_fades();
    }

    /// Moves the tail by `by` frames (positive = longer).
    pub fn trim_tail(&mut self, by: i64, fps: Rational) {
        if self.reverse {
            self.source_in_us -= self.span_us(by, fps);
            if self.source_duration_us > 0 {
                self.source_in_us = self.source_in_us.max(0);
            }
        }
        self.duration += by;
        self.limit_fades();
    }

    fn shift_local(&mut self, by: i64) {
        self.params.shift_keys(by);
        for e in &mut self.effects {
            e.values.iter_mut().for_each(|v| v.shift(by));
        }
        for e in &mut self.audio_fx {
            e.values.iter_mut().for_each(|v| v.shift(by));
        }
        if let ClipKind::Generator(g) = &mut self.kind {
            g.values.iter_mut().for_each(|v| v.shift(by));
        }
        self.grade.shift(by);
        if let Some(c) = &mut self.comp {
            Arc::make_mut(c).shift(by);
        }
        self.markers.iter_mut().for_each(|m| m.frame += by);
    }

    pub fn limit_fades(&mut self) {
        self.fade_in = self.fade_in.clamp(0, self.duration.max(0));
        self.fade_out = self.fade_out.clamp(0, (self.duration - self.fade_in).max(0));
    }

    /// Level of the fade handles, 0 to 1, at a fractional local frame.
    pub fn fade_at(&self, local: f64) -> f64 {
        let mut v: f64 = 1.0;
        if self.fade_in > 0 {
            v = v.min(local / self.fade_in as f64);
        }
        if self.fade_out > 0 {
            v = v.min((self.duration as f64 - local) / self.fade_out as f64);
        }
        v.clamp(0.0, 1.0)
    }

    pub fn is_animated(&self) -> bool {
        self.params.iter().any(|(_, a)| a.is_animated())
            || self.effects.iter().any(|e| e.values.iter().any(|a| a.is_animated()))
            || self.grade.is_animated()
            || self.comp.as_ref().is_some_and(|c| c.is_animated())
    }

    /// Whether the clip has a grade that shows.
    pub fn is_graded(&self) -> bool {
        !self.grade.is_neutral()
    }

    /// Brings data of older project files into today's form.
    pub fn repair(&mut self) {
        // Until format 2 a clip had a single set of grade values among its own.
        let old = self.params.iter().any(|(p, _)| p.is_grade()) || !no_curves(&self.curves);
        if old && self.grade.nodes.is_empty() {
            let node = self.grade.node_mut(0);
            node.params.copy_from(&self.params, |p| p.is_grade());
            node.curves = std::mem::take(&mut self.curves);
            self.params.copy_from(&Params::default(), |p| p.is_grade());
        }
        self.effects.iter_mut().for_each(Effect::repair);
        self.audio_fx.iter_mut().for_each(AudioFx::repair);
        self.grade.repair();
        if let ClipKind::Generator(g) = &mut self.kind {
            g.repair();
        }
        if let Some(c) = &mut self.comp {
            Arc::make_mut(c).repair();
        }
    }
}

// ---- tracks and timelines -----------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TrackKind {
    Video,
    Audio,
    Subtitle,
}

impl TrackKind {
    pub const ALL: [TrackKind; 3] = [TrackKind::Subtitle, TrackKind::Video, TrackKind::Audio];
    pub fn label(self) -> &'static str {
        match self {
            TrackKind::Video => "Video",
            TrackKind::Audio => "Audio",
            TrackKind::Subtitle => "Subtitle",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TrackRef {
    pub kind: TrackKind,
    pub index: usize,
}

impl TrackRef {
    pub fn video(index: usize) -> Self {
        Self { kind: TrackKind::Video, index }
    }
    pub fn audio(index: usize) -> Self {
        Self { kind: TrackKind::Audio, index }
    }
    pub fn subtitle(index: usize) -> Self {
        Self { kind: TrackKind::Subtitle, index }
    }
    pub fn label(self) -> String {
        let letter = match self.kind {
            TrackKind::Video => "V",
            TrackKind::Audio => "A",
            TrackKind::Subtitle => "ST",
        };
        format!("{letter}{}", self.index + 1)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Track {
    pub id: Id,
    #[serde(default)]
    pub name: String,
    /// Video: shown in the output.
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub solo: bool,
    /// Commands without an explicit target act on this track.
    #[serde(default = "yes")]
    pub auto_select: bool,
    /// Ripple edits on other tracks move this one along.
    #[serde(default = "yes")]
    pub sync_lock: bool,
    #[serde(default)]
    pub gain_db: f64,
    #[serde(default)]
    pub pan: f64,
    #[serde(default)]
    pub height: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<[u8; 3]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fx: Vec<AudioFx>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sends: Vec<BusSend>,
    /// The bus the track goes into; `None` = the main mix.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<Id>,
    #[serde(default, skip_serializing_if = "Automation::is_empty")]
    pub automation: Automation,
    /// Voice-over is recorded onto this track.
    #[serde(default, skip_serializing_if = "is_default")]
    pub armed: bool,
    /// Look of the captions on a subtitle track.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<Box<Title>>,
    /// Sorted by start, never overlapping.
    #[serde(default)]
    pub clips: Vec<Arc<Clip>>,
}

impl Track {
    pub fn new(id: Id) -> Self {
        Self {
            id,
            name: String::new(),
            enabled: true,
            locked: false,
            muted: false,
            solo: false,
            auto_select: true,
            sync_lock: true,
            gain_db: 0.0,
            pan: 0.0,
            height: 0.0,
            color: None,
            fx: Vec::new(),
            sends: Vec::new(),
            output: None,
            automation: Automation::new(),
            armed: false,
            style: None,
            clips: Vec::new(),
        }
    }

    pub fn end(&self) -> i64 {
        self.clips.last().map_or(0, |c| c.end())
    }

    pub fn index_at(&self, frame: i64) -> Option<usize> {
        let i = self.clips.partition_point(|c| c.end() <= frame);
        self.clips.get(i).filter(|c| c.start <= frame).map(|_| i)
    }

    pub fn clip_at(&self, frame: i64) -> Option<&Arc<Clip>> {
        self.index_at(frame).map(|i| &self.clips[i])
    }

    pub fn is_empty_in(&self, a: i64, b: i64) -> bool {
        let i = self.clips.partition_point(|c| c.end() <= a);
        self.clips.get(i).is_none_or(|c| c.start >= b)
    }

    /// The empty range around `frame`, if clips follow it.
    pub fn gap_at(&self, frame: i64) -> Option<(i64, i64)> {
        let i = self.clips.partition_point(|c| c.end() <= frame);
        let next = self.clips.get(i)?;
        let from = if i == 0 { 0 } else { self.clips[i - 1].end() };
        (next.start > frame && next.start > from).then_some((from, next.start))
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum TimelineKind {
    #[default]
    Normal,
    /// Made from clips of another timeline.
    Compound,
    /// Each video track is a camera.
    Multicam,
}

/// A line over the viewer. Horizontal ones lie at a height.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Guide {
    pub horizontal: bool,
    /// Fraction of the frame.
    pub at: f32,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Timeline {
    pub id: Id,
    pub name: String,
    pub fps: Rational,
    pub width: u32,
    pub height: u32,
    /// Timecode of frame 0.
    #[serde(default)]
    pub start_timecode: i64,
    /// Index 0 is V1, the bottom picture.
    pub video: Vec<Track>,
    pub audio: Vec<Track>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subtitle: Vec<Track>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub kind: TimelineKind,
    /// Timecode counts like a clock at 29.97 and 59.94 frames per second.
    #[serde(default, skip_serializing_if = "is_default")]
    pub drop_frame: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub buses: Vec<Bus>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub master_fx: Vec<AudioFx>,
    #[serde(default, skip_serializing_if = "Automation::is_empty")]
    pub master_automation: Automation,
    /// Lies over the finished picture.
    #[serde(default, skip_serializing_if = "is_default")]
    pub grade: Grade,
    /// Aspect ratio the output is masked to; 0 = none.
    #[serde(default, skip_serializing_if = "is_default")]
    pub blanking: f32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub guides: Vec<Guide>,
    #[serde(default)]
    pub mark_in: Option<i64>,
    /// First frame after the marked range.
    #[serde(default)]
    pub mark_out: Option<i64>,
    #[serde(default)]
    pub markers: Vec<Marker>,
    #[serde(default)]
    pub master_db: f64,
    pub next_id: Id,
}

impl Timeline {
    pub fn new(id: Id, name: impl Into<String>, fps: Rational, width: u32, height: u32) -> Self {
        let mut t = Self {
            id,
            name: name.into(),
            fps,
            width,
            height,
            start_timecode: 3600 * fps.timecode_base(),
            video: Vec::new(),
            audio: Vec::new(),
            subtitle: Vec::new(),
            kind: TimelineKind::Normal,
            drop_frame: false,
            buses: Vec::new(),
            master_fx: Vec::new(),
            master_automation: Automation::new(),
            grade: Grade::default(),
            blanking: 0.0,
            guides: Vec::new(),
            mark_in: None,
            mark_out: None,
            markers: Vec::new(),
            master_db: 0.0,
            next_id: 1,
        };
        for kind in [TrackKind::Video, TrackKind::Audio] {
            for _ in 0..2 {
                let id = t.new_id();
                t.tracks_mut(kind).push(Track::new(id));
            }
        }
        t
    }

    pub fn new_id(&mut self) -> Id {
        self.next_id += 1;
        self.next_id - 1
    }

    pub fn tracks(&self, kind: TrackKind) -> &Vec<Track> {
        match kind {
            TrackKind::Video => &self.video,
            TrackKind::Audio => &self.audio,
            TrackKind::Subtitle => &self.subtitle,
        }
    }

    pub fn tracks_mut(&mut self, kind: TrackKind) -> &mut Vec<Track> {
        match kind {
            TrackKind::Video => &mut self.video,
            TrackKind::Audio => &mut self.audio,
            TrackKind::Subtitle => &mut self.subtitle,
        }
    }

    pub fn track(&self, r: TrackRef) -> Option<&Track> {
        self.tracks(r.kind).get(r.index)
    }

    pub fn track_mut(&mut self, r: TrackRef) -> Option<&mut Track> {
        self.tracks_mut(r.kind).get_mut(r.index)
    }

    pub fn track_refs(&self) -> Vec<TrackRef> {
        (0..self.video.len())
            .map(TrackRef::video)
            .chain((0..self.audio.len()).map(TrackRef::audio))
            .chain((0..self.subtitle.len()).map(TrackRef::subtitle))
            .collect()
    }

    pub fn all_tracks(&self) -> impl Iterator<Item = &Track> {
        self.video.iter().chain(&self.audio).chain(&self.subtitle)
    }

    pub fn all_tracks_mut(&mut self) -> impl Iterator<Item = &mut Track> {
        self.video.iter_mut().chain(&mut self.audio).chain(&mut self.subtitle)
    }

    pub fn bus(&self, id: Id) -> Option<&Bus> {
        self.buses.iter().find(|b| b.id == id)
    }

    /// Timecode of a frame, counted from the timeline's start.
    pub fn timecode(&self, frame: i64) -> String {
        crate::time::timecode_of(self.start_timecode + frame, self.fps, self.drop_frame)
    }

    /// A length as timecode.
    pub fn length_text(&self, frames: i64) -> String {
        crate::time::timecode_of(frames, self.fps, self.drop_frame)
    }

    pub fn clips(&self) -> impl Iterator<Item = &Arc<Clip>> {
        self.all_tracks().flat_map(|t| &t.clips)
    }

    pub fn duration(&self) -> i64 {
        self.all_tracks().map(Track::end).max().unwrap_or(0)
    }

    pub fn find(&self, id: Id) -> Option<(TrackRef, usize)> {
        self.track_refs().into_iter().find_map(|r| {
            let i = self.track(r)?.clips.iter().position(|c| c.id == id)?;
            Some((r, i))
        })
    }

    pub fn clip(&self, id: Id) -> Option<&Arc<Clip>> {
        self.clips().find(|c| c.id == id)
    }

    pub fn clip_mut(&mut self, id: Id) -> Option<&mut Clip> {
        let (r, i) = self.find(id)?;
        Some(Arc::make_mut(&mut self.track_mut(r)?.clips[i]))
    }

    /// `ids` and every clip linked to one of them.
    pub fn with_linked(&self, ids: &[Id]) -> Vec<Id> {
        let groups: Vec<Id> =
            self.clips().filter(|c| c.link != 0 && ids.contains(&c.id)).map(|c| c.link).collect();
        self.clips()
            .filter(|c| ids.contains(&c.id) || (c.link != 0 && groups.contains(&c.link)))
            .map(|c| c.id)
            .collect()
    }

    pub fn marked_range(&self) -> Option<(i64, i64)> {
        match (self.mark_in, self.mark_out) {
            (Some(a), Some(b)) if a < b => Some((a, b)),
            _ => None,
        }
    }

    pub fn track_name(&self, r: TrackRef) -> String {
        match self.track(r) {
            Some(t) if !t.name.is_empty() => t.name.clone(),
            _ => format!("{} {}", r.kind.label(), r.index + 1),
        }
    }
}

// ---- project ------------------------------------------------------------------------------

/// 2: grades are nodes; nested timelines, subtitles, buses.
pub const FORMAT: u32 = 2;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Project {
    pub format: u32,
    pub name: String,
    pub media: Vec<Arc<MediaItem>>,
    #[serde(default)]
    pub bins: Vec<String>,
    pub timelines: Vec<Timeline>,
    #[serde(default)]
    pub active: usize,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stills: Vec<Still>,
    pub next_id: Id,
}

impl Project {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            format: FORMAT,
            name: name.into(),
            media: Vec::new(),
            bins: Vec::new(),
            timelines: vec![Timeline::new(1, "Timeline 1", Rational::new(24, 1), 1920, 1080)],
            active: 0,
            stills: Vec::new(),
            next_id: 2,
        }
    }

    pub fn new_id(&mut self) -> Id {
        self.next_id += 1;
        self.next_id - 1
    }

    pub fn timeline(&self) -> &Timeline {
        &self.timelines[self.active]
    }

    pub fn timeline_mut(&mut self) -> &mut Timeline {
        &mut self.timelines[self.active]
    }

    pub fn timeline_by_id(&self, id: Id) -> Option<&Timeline> {
        self.timelines.iter().find(|t| t.id == id)
    }

    /// Whether a timeline shows another one, directly or through others.
    pub fn reaches(&self, from: Id, to: Id) -> bool {
        from == to
            || self
                .timeline_by_id(from)
                .is_some_and(|t| t.clips().filter_map(|c| c.nested_id()).any(|n| self.reaches(n, to)))
    }

    /// The clips that place a timeline into the active one: picture and sound, linked.
    pub fn make_nested(&self, timeline: Id, range: Option<(i64, i64)>) -> Vec<(TrackKind, Clip)> {
        let Some(t) = self.timeline_by_id(timeline) else { return Vec::new() };
        let parent = self.timeline();
        if self.reaches(timeline, parent.id) || t.duration() < 1 {
            return Vec::new();
        }
        let (a, b) = range.unwrap_or((0, t.duration()));
        let len = parent.fps.us_to_frames_round(t.fps.frames_to_us(b - a)).max(1);
        let mut c = Clip::new(ClipKind::Nested { timeline }, t.name.clone(), 0, len);
        c.source_in_us = t.fps.frames_to_us(a);
        c.source_duration_us = t.fps.frames_to_us(t.duration());
        if t.kind == TimelineKind::Multicam {
            c.angle = Some(0);
        }
        let mut out = Vec::new();
        if t.video.iter().any(|t| !t.clips.is_empty()) {
            out.push((TrackKind::Video, c.clone()));
        }
        if t.audio.iter().any(|t| !t.clips.is_empty()) {
            out.push((TrackKind::Audio, c));
        }
        out
    }

    pub fn media_item(&self, id: Id) -> Option<&Arc<MediaItem>> {
        self.media.iter().find(|m| m.id == id)
    }

    pub fn add_media(&mut self, mut item: MediaItem) -> Id {
        if let Some(m) = self.media.iter().find(|m| m.path == item.path) {
            return m.id;
        }
        item.id = self.new_id();
        let id = item.id;
        self.media.push(Arc::new(item));
        id
    }

    /// The clips that place `item` on a timeline: picture, sound, or a linked pair. `range` is a
    /// part of the source in microseconds.
    pub fn make_clips(
        &self,
        media: Id,
        range: Option<(i64, i64)>,
        still_frames: i64,
    ) -> Vec<(TrackKind, Clip)> {
        let Some(item) = self.media_item(media) else { return Vec::new() };
        let fps = self.timeline().fps;
        let (from, duration) = match (item.kind, range) {
            (MediaKind::Image, _) => (0, still_frames),
            (_, Some((a, b))) => (a, fps.us_to_frames_round(b - a)),
            _ => (0, fps.us_to_frames(item.duration_us + 1)),
        };
        let mut c = Clip::new(ClipKind::Media { media }, item.name.clone(), 0, duration.max(1));
        if item.kind != MediaKind::Image {
            c.source_in_us = from;
            c.source_duration_us = item.duration_us.max(fps.frames_to_us(1));
        }
        let mut out = Vec::new();
        if item.has_video() {
            out.push((TrackKind::Video, c.clone()));
        }
        if item.has_audio {
            out.push((TrackKind::Audio, c));
        }
        out
    }

    pub fn is_media_used(&self, id: Id) -> bool {
        self.timelines.iter().any(|t| {
            t.clips().any(|c| c.media_id() == Some(id) || c.comp.as_ref().is_some_and(|g| g.media().any(|m| m == id)))
        })
    }

    // ---- folders of the media pool ----

    /// The folders in use, those that are empty included.
    pub fn folders(&self) -> Vec<String> {
        let mut v = self.bins.clone();
        for m in self.media.iter().filter(|m| !m.bin.is_empty()) {
            if !v.contains(&m.bin) {
                v.push(m.bin.clone());
            }
        }
        v.sort_by_key(|b| b.to_lowercase());
        v
    }

    /// Makes a folder and returns its name, which gets a number when it is taken.
    pub fn add_folder(&mut self, name: &str) -> String {
        let (name, all) = (name.trim(), self.folders());
        let name = if name.is_empty() { "Folder" } else { name };
        let new = (1..).map(|n| if n == 1 { name.to_string() } else { format!("{name} {n}") }).find(|n| !all.contains(n)).unwrap();
        self.bins.push(new.clone());
        new
    }

    /// Puts media into a folder; an empty name takes it out.
    pub fn move_to_folder(&mut self, ids: &[Id], folder: &str) {
        for m in self.media.iter_mut().filter(|m| ids.contains(&m.id) && m.bin != folder) {
            Arc::make_mut(m).bin = folder.into();
        }
    }

    /// Gives a folder another name; an empty one dissolves it, its media stay in the pool.
    pub fn rename_folder(&mut self, old: &str, new: &str) {
        let ids: Vec<Id> = self.media.iter().filter(|m| m.bin == old).map(|m| m.id).collect();
        self.bins.retain(|b| b != old && b != new);
        if !new.is_empty() {
            self.bins.push(new.into());
        }
        self.move_to_folder(&ids, new);
    }

    // ---- other shapes of a timeline ----

    /// Gives the active timeline another size. Pictures that filled the old frame fill the new
    /// one when `fill`, else they are shown whole; small pictures and texts keep their place.
    pub fn reframe(&mut self, width: u32, height: u32, fill: bool) {
        let sizes: std::collections::HashMap<Id, (f64, f64)> =
            self.media.iter().filter(|m| m.has_video()).map(|m| (m.id, (m.width.max(1) as f64, m.height.max(1) as f64))).collect();
        let t = self.timeline_mut();
        let (old, new) = ((t.width as f64, t.height as f64), (width as f64, height as f64));
        // How much larger a picture is when it fills a frame than when it fits into it.
        let extra = |m: (f64, f64), f: (f64, f64)| {
            let (x, y) = (f.0 / m.0, f.1 / m.1);
            x.max(y) / x.min(y)
        };
        let (sx, sy) = (new.0 / old.0, new.1 / old.1);
        let times = |c: &mut Clip, p: ParamId, k: f64| {
            if (k - 1.0).abs() > 1e-9 && (p.info().default != 0.0 || c.params.get(p) != Default::default()) {
                c.params.modify(p, |a| {
                    a.base *= k;
                    a.keys.iter_mut().for_each(|x| x.value *= k);
                });
            }
        };
        for track in &mut t.video {
            for c in &mut track.clips {
                let c = Arc::make_mut(c);
                // How much of the clip's picture the frame shows, across and down.
                let shown = |c: &Clip, f: (f64, f64)| match &c.kind {
                    ClipKind::Composition => (f.0 / f.1, 1.0),
                    _ => {
                        let m = c.media_id().and_then(|m| sizes.get(&m).copied()).unwrap_or(old);
                        let k = (f.0 / m.0).min(f.1 / m.1);
                        let z = |p| c.params.at(p, 0).abs().max(1e-6);
                        ((f.0 / (m.0 * k * z(ParamId::ZoomX))).min(1.0), (f.1 / (m.1 * k * z(ParamId::ZoomY))).min(1.0))
                    }
                };
                let before = shown(c, old);
                match &mut c.kind {
                    ClipKind::Title(x) => x.size *= sx.min(sy).min(1.0) as f32,
                    ClipKind::Media { .. } | ClipKind::Nested { .. } => {
                        let m = c.media_id().and_then(|m| sizes.get(&m).copied()).unwrap_or(old);
                        // What was shown smaller than the frame is a picture in the picture.
                        let z = c.params.at(ParamId::ZoomX, 0);
                        if fill && z >= 0.95 {
                            let k = extra(m, new) * (z / extra(m, old)).max(1.0) / z;
                            times(c, ParamId::ZoomX, k);
                            times(c, ParamId::ZoomY, k);
                        }
                        times(c, ParamId::PosX, sx);
                        times(c, ParamId::PosY, sy);
                    }
                    _ => {}
                }
                let after = shown(c, new);
                if let Some(comp) = &mut c.comp {
                    let (x, y) = (after.0 / before.0, after.1 / before.1);
                    let k = if x.min(y) < 0.999 { x.min(y) } else { x.max(y) };
                    Arc::make_mut(comp).fit_text(k);
                }
            }
        }
        (t.width, t.height) = (width, height);
    }

    /// Makes data from a file safe to work with: whatever breaks a rule is fixed or dropped.
    pub fn repair(&mut self) {
        if self.timelines.is_empty() {
            let id = self.new_id();
            self.timelines.push(Timeline::new(id, "Timeline 1", default_fps(), 1920, 1080));
        }
        self.active = self.active.min(self.timelines.len() - 1);
        for t in &mut self.timelines {
            t.repair_loaded();
        }
        // A timeline inside itself would never end.
        for i in 0..self.timelines.len() {
            let id = self.timelines[i].id;
            let bad: Vec<Id> =
                self.timelines[i].clips().filter_map(|c| c.nested_id()).filter(|n| self.reaches(*n, id)).collect();
            for t in self.timelines[i].all_tracks_mut() {
                t.clips.retain(|c| c.nested_id().is_none_or(|n| !bad.contains(&n)));
            }
        }
        for s in &mut self.stills {
            s.grade.repair();
        }
    }

    pub fn relativize(&mut self, project_file: &Path) {
        let dir = project_file.parent().map(Path::to_path_buf).unwrap_or_default();
        for m in &mut self.media {
            let rel = m.path.strip_prefix(&dir).ok().map(Path::to_path_buf);
            if m.relative != rel {
                Arc::make_mut(m).relative = rel;
            }
        }
    }

    /// After loading: media that is gone from its old place but sits next to the project.
    pub fn relocate(&mut self, project_file: &Path) {
        let dir = project_file.parent().map(Path::to_path_buf).unwrap_or_default();
        for m in &mut self.media {
            if let (false, Some(rel)) = (m.path.exists(), m.relative.clone()) {
                if dir.join(&rel).exists() {
                    Arc::make_mut(m).path = dir.join(rel);
                }
            }
        }
    }
}
