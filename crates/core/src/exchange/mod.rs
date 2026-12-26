// SPDX-License-Identifier: GPL-3.0-or-later
//! Timelines from and for other programs: OpenTimelineIO, FCPXML and EDL both ways, and the
//! project files of Kinoklip. Nothing here touches the disk: the caller reads the text and
//! brings what it knows about the media files.

mod edl;
mod fcpxml;
mod graphs;
mod kinoklip;
mod otio;

use crate::model::*;
use crate::time::Rational;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Otio,
    FcpXml,
    Edl,
    /// Projects of Kinoklip; only read.
    Kinoklip,
}

impl Format {
    pub const WRITTEN: [Format; 3] = [Format::Otio, Format::FcpXml, Format::Edl];

    pub fn of(path: &Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        Some(match ext.as_str() {
            "otio" => Format::Otio,
            "fcpxml" => Format::FcpXml,
            "edl" => Format::Edl,
            "kkproj" => Format::Kinoklip,
            _ => return None,
        })
    }

    pub fn extension(self) -> &'static str {
        match self {
            Format::Otio => "otio",
            Format::FcpXml => "fcpxml",
            Format::Edl => "edl",
            Format::Kinoklip => "kkproj",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Format::Otio => "OpenTimelineIO",
            Format::FcpXml => "Final Cut Pro XML",
            Format::Edl => "Edit Decision List",
            Format::Kinoklip => "Kinoklip Project",
        }
    }
}

/// What came in.
#[derive(Debug, Default)]
pub struct Read {
    pub timelines: Vec<Id>,
    /// Things that could not be taken over.
    pub notes: Vec<String>,
}

/// Adds the timelines of a file to a project. `known` holds what is known about media files;
/// others become items that can be relinked.
pub fn read(format: Format, text: &str, p: &mut Project, known: &HashMap<PathBuf, MediaItem>) -> Result<Read, String> {
    let mut d = Desk { p, known, ids: HashMap::new(), out: Read::default() };
    match format {
        Format::Otio => otio::read(text, &mut d)?,
        Format::FcpXml => fcpxml::read(text, &mut d)?,
        Format::Edl => edl::read(text, &mut d)?,
        Format::Kinoklip => kinoklip::read(text, &mut d)?,
    }
    let out = d.out;
    if out.timelines.is_empty() {
        return Err("There is no timeline in this file".into());
    }
    for id in &out.timelines {
        let t = p.timeline_by_id(*id).unwrap();
        t.check().map_err(|e| format!("The timeline “{}” is damaged: {e}", t.name))?;
    }
    Ok(out)
}

/// The media files a text names, with what it says about them.
pub fn media(format: Format, text: &str) -> Result<Vec<MediaItem>, String> {
    let mut p = Project::new("scratch");
    read(format, text, &mut p, &HashMap::new())?;
    Ok(p.media.iter().map(|m| (**m).clone()).collect())
}

pub fn write(format: Format, p: &Project, t: &Timeline) -> String {
    match format {
        Format::Otio => otio::write(p, t),
        Format::FcpXml => fcpxml::write(p, t),
        _ => edl::write(p, t),
    }
}

/// Where a reader puts what it finds.
struct Desk<'a> {
    p: &'a mut Project,
    known: &'a HashMap<PathBuf, MediaItem>,
    ids: HashMap<PathBuf, Id>,
    out: Read,
}

impl Desk<'_> {
    fn note(&mut self, text: impl Into<String>) {
        let text = text.into();
        if !self.out.notes.contains(&text) {
            self.out.notes.push(text);
        }
    }

    /// The item for a file; `about` fills in what is not known about it.
    fn media(&mut self, path: &Path, about: impl FnOnce(&mut MediaItem)) -> Id {
        if let Some(id) = self.ids.get(path) {
            return *id;
        }
        let item = self.known.get(path).cloned().unwrap_or_else(|| {
            let mut m = MediaItem::stub(path.to_path_buf(), kind_of(path));
            about(&mut m);
            m
        });
        let id = self.p.add_media(item);
        self.ids.insert(path.to_path_buf(), id);
        id
    }

    fn item(&self, id: Id) -> &MediaItem {
        self.p.media_item(id).unwrap()
    }

    /// An empty timeline without tracks.
    fn timeline(&mut self, name: &str, fps: Rational, w: u32, h: u32) -> Timeline {
        let id = self.p.new_id();
        let mut t = Timeline::new(id, if name.is_empty() { "Imported" } else { name }, fps, w.max(16), h.max(16));
        (t.video, t.audio, t.start_timecode) = (Vec::new(), Vec::new(), 0);
        t
    }

    /// Puts clips on a track, which is made if it is not there.
    fn put(&mut self, t: &mut Timeline, r: TrackRef, clips: Vec<Clip>) {
        while t.track(r).is_none() {
            t.add_track(r.kind, None);
        }
        for mut c in clips {
            if c.duration < 1 || c.start < 0 {
                continue;
            }
            self.settle(&mut c, t.fps);
            let name = c.name.clone();
            if let Err(e) = t.overwrite(vec![(r, c)]) {
                self.note(format!("“{name}” could not be placed: {e}"));
            }
        }
    }

    /// Fits a clip to its media: the media must be long enough for it.
    fn settle(&mut self, c: &mut Clip, fps: Rational) {
        let Some(m) = c.media_id().and_then(|m| self.p.media_item(m)) else { return };
        if m.kind == MediaKind::Image {
            (c.source_in_us, c.source_duration_us) = (0, 0);
            return;
        }
        let end = c.source_in_us + c.span_us(c.duration, fps);
        if m.duration_us > 0 {
            c.source_duration_us = m.duration_us;
            // Rounding between frame rates may reach over the end by less than a frame.
            if end > m.duration_us && end - m.duration_us < 2 * fps.frames_to_us(1) {
                c.source_in_us = (c.source_in_us - (end - m.duration_us)).max(0);
            }
        }
        c.source_duration_us = c.source_duration_us.max(c.source_in_us + c.span_us(c.duration, fps));
    }

    /// Adds a finished timeline to the project.
    fn finish(&mut self, mut t: Timeline) -> Id {
        for kind in [TrackKind::Video, TrackKind::Audio] {
            if t.tracks(kind).is_empty() {
                t.add_track(kind, None);
            }
        }
        link(&mut t);
        let id = t.id;
        self.p.timelines.push(t);
        id
    }
}

/// Picture and sound of the same piece of media belong together.
fn link(t: &mut Timeline) {
    let mut free: HashMap<(Id, i64, i64, i64), Vec<Id>> = HashMap::new();
    for c in t.audio.iter().flat_map(|t| &t.clips).filter(|c| c.link == 0) {
        if let Some(m) = c.media_id().or(c.nested_id()) {
            free.entry((m, c.start, c.duration, c.source_in_us)).or_default().push(c.id);
        }
    }
    let pictures: Vec<_> = t.video.iter().flat_map(|t| &t.clips).filter(|c| c.link == 0).cloned().collect();
    for c in pictures {
        let Some(m) = c.media_id().or(c.nested_id()) else { continue };
        let Some(ids) = free.remove(&(m, c.start, c.duration, c.source_in_us)) else { continue };
        let group = t.new_id();
        for id in ids.into_iter().chain([c.id]) {
            t.clip_mut(id).unwrap().link = group;
        }
    }
}

fn kind_of(path: &Path) -> MediaKind {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "wav" | "mp3" | "aac" | "m4a" | "flac" | "ogg" | "opus" | "aif" | "aiff" | "wma" => MediaKind::Audio,
        "png" | "jpg" | "jpeg" | "tif" | "tiff" | "bmp" | "webp" | "gif" | "exr" | "dpx" => MediaKind::Image,
        _ => MediaKind::Video,
    }
}

/// `file:///a%20b.mov` as a path.
fn from_url(url: &str) -> PathBuf {
    let Some(rest) = url.strip_prefix("file://") else { return PathBuf::from(url) };
    let rest = rest.strip_prefix("localhost").unwrap_or(rest);
    let mut bytes = Vec::with_capacity(rest.len());
    let b = rest.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let hex = b.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
        match (b[i], hex) {
            (b'%', Some(v)) => {
                bytes.push(v);
                i += 3;
            }
            (c, _) => {
                bytes.push(c);
                i += 1;
            }
        }
    }
    let text = String::from_utf8_lossy(&bytes).into_owned();
    // "/C:/x" is a path of Windows.
    let t = text.as_bytes();
    let drive = t.len() > 2 && t[0] == b'/' && t[1].is_ascii_alphabetic() && t[2] == b':';
    PathBuf::from(if drive { text[1..].to_string() } else { text })
}

fn to_url(path: &Path) -> String {
    let text = path.to_string_lossy().replace('\\', "/");
    let mut out = String::from(if text.starts_with('/') { "file://" } else { "file:///" });
    for b in text.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'/' | b'-' | b'_' | b'.' | b'~' | b':' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// The rate that belongs to a number like 23.976.
fn rate(v: f64) -> Rational {
    let all = [
        (24000, 1001),
        (24, 1),
        (25, 1),
        (30000, 1001),
        (30, 1),
        (48000, 1001),
        (48, 1),
        (50, 1),
        (60000, 1001),
        (60, 1),
        (100, 1),
        (120000, 1001),
        (120, 1),
    ];
    let near = all.into_iter().map(|(n, d)| Rational::new(n, d)).min_by(|a, b| (a.as_f64() - v).abs().total_cmp(&(b.as_f64() - v).abs())).unwrap();
    if (near.as_f64() - v).abs() < 0.02 || !(1.0..=1000.0).contains(&v) { near } else { Rational::new((v * 1000.0).round() as i64, 1000) }
}

/// A clip of media with the parts every format knows.
fn media_clip(media: Id, name: &str, start: i64, duration: i64, source_in_us: i64) -> Clip {
    let mut c = Clip::new(ClipKind::Media { media }, name, start, duration);
    c.source_in_us = source_in_us.max(0);
    c
}

/// Sets a transition that a reader found at the head of the clip that starts at `cut`.
fn join(t: &mut Timeline, r: TrackRef, cut: i64, kind: TransitionKind, before: i64, after: i64) -> bool {
    let Some(track) = t.track(r) else { return false };
    let duration = (before + after).max(2);
    let next = track.clips.iter().find(|c| c.start == cut).map(|c| c.id);
    let last = track.clips.iter().find(|c| c.end() == cut).map(|c| c.id);
    let (id, edge) = match (next, last) {
        (Some(id), _) => (id, crate::edit::Edge::Start),
        (None, Some(id)) => (id, crate::edit::Edge::End),
        _ => return false,
    };
    let kind = if r.kind == TrackKind::Audio { TransitionKind::CrossFade } else { kind };
    if t.set_transition(id, edge, kind, duration).is_err() {
        return false;
    }
    if next.is_some() && last.is_some() {
        let align = if before == 0 { Alignment::Start } else if after == 0 { Alignment::End } else { Alignment::Center };
        let _ = t.align_transition(id, align);
    }
    true
}

fn shared(m: MediaItem) -> Arc<MediaItem> {
    Arc::new(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::Edge;
    use crate::{AudioFx, AudioFxKind, Effect, EffectKind, ParamId};

    fn sample() -> Project {
        let mut p = Project::new("Film");
        let mut m = MediaItem::stub("/media/A clip ü.mov".into(), MediaKind::Video);
        (m.duration_us, m.width, m.height, m.has_audio, m.channels) = (20_000_000, 1920, 1080, true, 2);
        m.fps = Rational::new(24, 1);
        let a = p.add_media(m);
        let mut s = MediaItem::stub("/media/music.wav".into(), MediaKind::Audio);
        (s.duration_us, s.has_audio, s.channels) = (60_000_000, true, 2);
        let b = p.add_media(s);
        let mut i = MediaItem::stub("/media/logo.png".into(), MediaKind::Image);
        (i.width, i.height) = (400, 300);
        let i = p.add_media(i);
        let fps = p.timeline().fps;
        let us = |f: i64| fps.frames_to_us(f);
        let put = |p: &mut Project, m: Id, range: (i64, i64), v: usize, a: usize, at: i64| {
            let clips = p.make_clips(m, Some((us(range.0), us(range.1))), 48);
            p.timeline_mut().source_edit(clips, crate::edit::SourceEdit::Overwrite, Some(v), Some(a), at).unwrap().0
        };
        let first = put(&mut p, a, (48, 148), 0, 0, 0);
        let second = put(&mut p, a, (200, 300), 0, 0, 100);
        put(&mut p, a, (10, 60), 0, 0, 240);
        put(&mut p, i, (0, 48), 1, 0, 30);
        put(&mut p, b, (24, 264), 0, 1, 12);
        let t = p.timeline_mut();
        t.set_transition(second[0], Edge::Start, TransitionKind::CrossDissolve, 24).unwrap();
        t.set_speed(&second, 1.5, false, false).unwrap();
        let c = t.clip_mut(first[0]).unwrap();
        c.params.set(ParamId::PosX, 0, 96.0);
        c.params.set(ParamId::ZoomX, 0, 0.5);
        c.params.set(ParamId::ZoomY, 0, 0.5);
        c.params.set(ParamId::Opacity, 0, 80.0);
        c.effects.push(Effect::new(EffectKind::Glow));
        t.clip_mut(first[1]).unwrap().params.set(ParamId::Volume, 0, -6.0);
        t.clip_mut(first[1]).unwrap().audio_fx.push(AudioFx::new(AudioFxKind::Compressor));
        let title = Title { text: "Hello & <you>".into(), ..Title::caption() };
        t.overwrite(vec![(TrackRef::video(1), Clip::new(ClipKind::Title(title), "Title", 120, 50))]).unwrap();
        t.toggle_marker(60, [240, 190, 70]);
        t.markers[0].name = "Here".into();
        t.check().unwrap();
        p
    }

    /// Start, length and source of every clip, track by track.
    fn shape(t: &Timeline, kind: TrackKind, media: bool) -> Vec<Vec<(i64, i64, i64)>> {
        t.tracks(kind)
            .iter()
            .map(|t| t.clips.iter().filter(|c| !media || c.media_id().is_some()).map(|c| (c.start, c.duration, c.source_in_us / 1000)).collect())
            .collect()
    }

    fn known(p: &Project) -> HashMap<PathBuf, MediaItem> {
        p.media.iter().map(|m| (m.path.clone(), (**m).clone())).collect()
    }

    /// Writes the sample for a look with other programs.
    #[test]
    #[ignore]
    fn save_samples() {
        let p = sample();
        for f in Format::WRITTEN {
            std::fs::write(format!("/tmp/sample.{}", f.extension()), write(f, &p, p.timeline())).unwrap();
        }
    }

    #[test]
    fn otio_brings_everything_back() {
        let p = sample();
        let text = write(Format::Otio, &p, p.timeline());
        assert!(text.contains("file:///media/A%20clip%20%C3%BC.mov"));
        let mut q = Project::new("new");
        let r = read(Format::Otio, &text, &mut q, &known(&p)).unwrap();
        assert!(r.notes.is_empty(), "{:?}", r.notes);
        let (a, b) = (p.timeline(), q.timeline_by_id(r.timelines[0]).unwrap());
        assert_eq!((b.width, b.height, b.fps), (a.width, a.height, a.fps));
        for k in [TrackKind::Video, TrackKind::Audio] {
            assert_eq!(shape(a, k, false), shape(b, k, false));
        }
        let (x, y) = (&a.video[0].clips, &b.video[0].clips);
        assert_eq!((&x[0].params, &x[0].effects, x[1].speed, x[1].transition_in), (&y[0].params, &y[0].effects, y[1].speed, y[1].transition_in));
        assert_eq!(a.audio[0].clips[0].audio_fx, b.audio[0].clips[0].audio_fx);
        assert_eq!(a.video[1].clips[1].kind, b.video[1].clips[1].kind);
        assert_eq!(b.markers[0].name, "Here");
        assert!(y[0].link != 0 && y[0].link == b.audio[0].clips[0].link);
    }

    #[test]
    fn otio_of_others_is_understood() {
        // As written by OpenTimelineIO itself, at another rate, with a nested stack.
        let text = r#"{"OTIO_SCHEMA":"Timeline.1","name":"Other","global_start_time":null,"metadata":{},"tracks":{"OTIO_SCHEMA":"Stack.1","name":"tracks",
        "source_range":null,"effects":[],"markers":[],"enabled":true,"metadata":{},"children":[{"OTIO_SCHEMA":"Track.1","name":"V1","kind":"Video","source_range":null,
        "effects":[],"markers":[],"enabled":true,"metadata":{},"children":[
        {"OTIO_SCHEMA":"Gap.1","name":"","source_range":{"OTIO_SCHEMA":"TimeRange.1","start_time":{"OTIO_SCHEMA":"RationalTime.1","rate":25.0,"value":0.0},"duration":{"OTIO_SCHEMA":"RationalTime.1","rate":25.0,"value":25.0}},"effects":[],"markers":[],"enabled":true,"metadata":{}},
        {"OTIO_SCHEMA":"Clip.1","name":"one","source_range":{"OTIO_SCHEMA":"TimeRange.1","start_time":{"OTIO_SCHEMA":"RationalTime.1","rate":25.0,"value":100.0},"duration":{"OTIO_SCHEMA":"RationalTime.1","rate":25.0,"value":50.0}},"effects":[],"markers":[],"enabled":true,"metadata":{},
         "media_reference":{"OTIO_SCHEMA":"ExternalReference.1","target_url":"/x/one.mov","available_range":{"OTIO_SCHEMA":"TimeRange.1","start_time":{"OTIO_SCHEMA":"RationalTime.1","rate":25.0,"value":75.0},"duration":{"OTIO_SCHEMA":"RationalTime.1","rate":25.0,"value":500.0}},"metadata":{}}},
        {"OTIO_SCHEMA":"Stack.1","name":"inner","source_range":null,"effects":[],"markers":[],"enabled":true,"metadata":{},"children":[
          {"OTIO_SCHEMA":"Clip.1","name":"two","source_range":{"OTIO_SCHEMA":"TimeRange.1","start_time":{"OTIO_SCHEMA":"RationalTime.1","rate":25.0,"value":0.0},"duration":{"OTIO_SCHEMA":"RationalTime.1","rate":25.0,"value":30.0}},"effects":[],"markers":[],"enabled":true,"metadata":{},
         "media_reference":{"OTIO_SCHEMA":"MissingReference.1","metadata":{}}}]}
        ]}]}}"#;
        let mut p = Project::new("p");
        let r = read(Format::Otio, text, &mut p, &HashMap::new()).unwrap();
        let t = p.timeline_by_id(r.timelines[0]).unwrap();
        assert_eq!(t.fps, Rational::new(25, 1));
        let c = &t.video[0].clips;
        // The media starts at 3 s, so 100 frames in are one second into the file.
        assert_eq!((c[0].start, c[0].duration, c[0].source_in_us), (25, 50, 1_000_000));
        assert_eq!((c[1].start, c[1].duration, c[1].nested_id().is_some()), (75, 30, true));
        assert_eq!(p.media.iter().map(|m| m.path.to_string_lossy().into_owned()).collect::<Vec<_>>(), ["/x/one.mov", "two"]);
    }

    #[test]
    fn fcpxml_keeps_the_cut_and_the_basics() {
        let p = sample();
        let text = write(Format::FcpXml, &p, p.timeline());
        let doc = roxmltree::Document::parse_with_options(&text, roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() }).unwrap();
        assert_eq!(doc.root_element().tag_name().name(), "fcpxml");
        let mut q = Project::new("new");
        let r = read(Format::FcpXml, &text, &mut q, &known(&p)).unwrap();
        let (a, b) = (p.timeline(), q.timeline_by_id(r.timelines[0]).unwrap());
        assert_eq!((b.width, b.fps, b.start_timecode), (a.width, a.fps, a.start_timecode));
        assert_eq!(shape(a, TrackKind::Video, false), shape(b, TrackKind::Video, false));
        assert_eq!(shape(a, TrackKind::Audio, false), shape(b, TrackKind::Audio, false));
        let (x, y) = (&a.video[0].clips, &b.video[0].clips);
        for id in [ParamId::PosX, ParamId::ZoomX, ParamId::Opacity] {
            assert!((x[0].params.at(id, 0) - y[0].params.at(id, 0)).abs() < 0.01, "{id:?}");
        }
        assert!((y[1].speed - 1.5).abs() < 1e-3);
        assert_eq!(y[1].transition_in.map(|t| (t.kind, t.duration)), x[1].transition_in.map(|t| (t.kind, t.duration)));
        assert!((b.audio[0].clips[0].params.at(ParamId::Volume, 0) + 6.0).abs() < 0.01);
        assert!(matches!(&b.video[1].clips[1].kind, ClipKind::Title(t) if t.text == "Hello & <you>"));
        assert_eq!((b.markers[0].frame, b.markers[0].name.as_str()), (60, "Here"));
    }

    #[test]
    fn edl_keeps_one_picture_track_and_its_sound() {
        let p = sample();
        let text = write(Format::Edl, &p, p.timeline());
        assert!(text.starts_with("TITLE: Timeline 1") && text.contains("FROM CLIP NAME: A clip ü.mov"), "{text}");
        let mut q = Project::new("new");
        let r = read(Format::Edl, &text, &mut q, &known(&p)).unwrap();
        let (a, b) = (p.timeline(), q.timeline_by_id(r.timelines[0]).unwrap());
        assert_eq!(shape(a, TrackKind::Video, true)[0], shape(b, TrackKind::Video, true)[0]);
        assert_eq!(shape(a, TrackKind::Audio, true)[0], shape(b, TrackKind::Audio, true)[0]);
        assert_eq!(b.video[0].clips[1].transition_in.map(|t| t.duration), Some(24));
        assert!((b.video[0].clips[1].speed - 1.5).abs() < 0.01);
    }

    #[test]
    fn addresses_and_rates() {
        assert_eq!(from_url("file:///a%20b/%E0%A4%95.mov"), PathBuf::from("/a b/क.mov"));
        assert_eq!(from_url("file://localhost/C:/x.mov"), PathBuf::from("C:/x.mov"));
        assert_eq!(from_url(&to_url(Path::new("/x/50% #1?.mov"))), PathBuf::from("/x/50% #1?.mov"));
        assert_eq!((rate(23.976), rate(29.97), rate(60.0)), (Rational::new(24000, 1001), Rational::new(30000, 1001), Rational::new(60, 1)));
        for (f, junk) in [(Format::Otio, "{}"), (Format::FcpXml, "<x/>"), (Format::Edl, "hello"), (Format::Kinoklip, "[1]")] {
            assert!(read(f, junk, &mut Project::new("x"), &HashMap::new()).is_err(), "{f:?}");
        }
    }
}
