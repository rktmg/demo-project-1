// SPDX-License-Identifier: GPL-3.0-or-later
//! Project, media pool, timelines, tracks and clips. Clips and media items sit behind `Arc`, so
//! a copy of a whole project (one undo step, one render snapshot) costs a few pointers.

use crate::curve::Curve;
use crate::effects::Effect;
use crate::params::Params;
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
}

fn default_fps() -> Rational {
    Rational::new(25, 1)
}

impl MediaItem {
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
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum ClipKind {
    Media { media: Id },
    Title(Title),
    Solid([u8; 3]),
    /// Applies its grade and effects to everything below it.
    Adjustment,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum TransitionKind {
    CrossDissolve,
    DipToBlack,
    DipToWhite,
    WipeLeft,
    WipeRight,
    WipeDown,
    Slide,
    Push,
    /// Sound: equal power (+3 dB).
    CrossFade,
}

impl TransitionKind {
    pub const VIDEO: [TransitionKind; 8] = [
        TransitionKind::CrossDissolve,
        TransitionKind::DipToBlack,
        TransitionKind::DipToWhite,
        TransitionKind::WipeLeft,
        TransitionKind::WipeRight,
        TransitionKind::WipeDown,
        TransitionKind::Slide,
        TransitionKind::Push,
    ];

    pub fn label(self) -> &'static str {
        match self {
            TransitionKind::CrossDissolve => "Cross Dissolve",
            TransitionKind::DipToBlack => "Dip to Black",
            TransitionKind::DipToWhite => "Dip to White",
            TransitionKind::WipeLeft => "Wipe Left",
            TransitionKind::WipeRight => "Wipe Right",
            TransitionKind::WipeDown => "Wipe Down",
            TransitionKind::Slide => "Slide",
            TransitionKind::Push => "Push",
            TransitionKind::CrossFade => "Cross Fade",
        }
    }
}

/// At a cut a transition belongs to the head of the incoming clip and is centred on the cut.
/// At a free end it fades from or to nothing, inside the clip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transition {
    pub kind: TransitionKind,
    pub duration: i64,
}

impl Transition {
    pub fn before_cut(&self) -> i64 {
        self.duration / 2
    }
    pub fn after_cut(&self) -> i64 {
        self.duration - self.duration / 2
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
}

impl BlendMode {
    pub const ALL: [BlendMode; 9] = [
        BlendMode::Normal,
        BlendMode::Add,
        BlendMode::Screen,
        BlendMode::Lighten,
        BlendMode::Multiply,
        BlendMode::Darken,
        BlendMode::Overlay,
        BlendMode::SoftLight,
        BlendMode::Difference,
    ];
    pub fn label(self) -> &'static str {
        match self {
            BlendMode::Normal => "Normal",
            BlendMode::Add => "Add",
            BlendMode::Screen => "Screen",
            BlendMode::Lighten => "Lighten",
            BlendMode::Multiply => "Multiply",
            BlendMode::Darken => "Darken",
            BlendMode::Overlay => "Overlay",
            BlendMode::SoftLight => "Soft Light",
            BlendMode::Difference => "Difference",
        }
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

    /// Source time covered by `frames` timeline frames.
    pub fn span_us(&self, frames: i64, fps: Rational) -> i64 {
        if self.speed == 1.0 {
            fps.frames_to_us(frames)
        } else {
            (fps.frames_to_us(frames) as f64 * self.speed).round() as i64
        }
    }

    /// Source time shown at a clip-local frame. Defined outside the clip as well: transitions
    /// show the handles.
    pub fn source_us(&self, local: i64, fps: Rational) -> i64 {
        let x = if self.reverse { self.duration - 1 - local } else { local };
        self.source_in_us + self.span_us(x, fps)
    }

    fn frames_in(&self, us: i64, fps: Rational) -> i64 {
        // A little tolerance, or rounding to microseconds would hide the last whole frame.
        fps.us_to_frames(((us as f64) / self.speed) as i64 + 1).max(0)
    }

    /// Frames of media before the head and after the tail; `i64::MAX` when unlimited.
    pub fn handles(&self, fps: Rational) -> (i64, i64) {
        if self.source_duration_us == 0 {
            return (i64::MAX, i64::MAX);
        }
        let low = self.frames_in(self.source_in_us, fps);
        let used = self.source_in_us + self.span_us(self.duration, fps);
        let high = self.frames_in(self.source_duration_us - used, fps);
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
    }
}

// ---- tracks and timelines -----------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TrackKind {
    Video,
    Audio,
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
    pub fn label(self) -> String {
        format!("{}{}", if self.kind == TrackKind::Video { "V" } else { "A" }, self.index + 1)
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
        }
    }

    pub fn tracks_mut(&mut self, kind: TrackKind) -> &mut Vec<Track> {
        match kind {
            TrackKind::Video => &mut self.video,
            TrackKind::Audio => &mut self.audio,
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
            .collect()
    }

    pub fn all_tracks(&self) -> impl Iterator<Item = &Track> {
        self.video.iter().chain(&self.audio)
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
            _ => format!(
                "{} {}",
                if r.kind == TrackKind::Video { "Video" } else { "Audio" },
                r.index + 1
            ),
        }
    }
}

// ---- project ------------------------------------------------------------------------------

pub const FORMAT: u32 = 1;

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
        self.timelines.iter().any(|t| t.clips().any(|c| c.media_id() == Some(id)))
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
