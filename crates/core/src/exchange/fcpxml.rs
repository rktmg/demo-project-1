// SPDX-License-Identifier: GPL-3.0-or-later
//! Final Cut Pro XML. The lowest picture track is the storyline; everything else hangs on the
//! clip under which it begins, with a lane for each track.

use super::*;
use crate::{Anim, Interp, Key, ParamId};
use roxmltree::{Document, Node};
use std::fmt::Write;

/// An exact time in seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Time(i128, i128);

fn gcd(a: i128, b: i128) -> i128 {
    if b == 0 { a.abs().max(1) } else { gcd(b, a % b) }
}

impl Time {
    fn new(n: i128, d: i128) -> Self {
        let g = gcd(n, d);
        Self(n / g, d / g)
    }
    fn frames(f: i64, fps: Rational) -> Self {
        Self::new(f as i128 * fps.den as i128, fps.num as i128)
    }
    fn us(us: i64) -> Self {
        Self::new(us as i128, 1_000_000)
    }
    fn plus(self, o: Self) -> Self {
        Self::new(self.0 * o.1 + o.0 * self.1, self.1 * o.1)
    }
    fn minus(self, o: Self) -> Self {
        self.plus(Self(-o.0, o.1))
    }
    fn to_frames(self, fps: Rational) -> i64 {
        let (n, d) = (self.0 * fps.num as i128, self.1 * fps.den as i128);
        ((2 * n + d).div_euclid(2 * d)) as i64
    }
    fn to_us(self) -> i64 {
        ((2 * self.0 * 1_000_000 + self.1).div_euclid(2 * self.1)) as i64
    }
    fn seconds(self) -> f64 {
        self.0 as f64 / self.1 as f64
    }
    fn parse(t: &str) -> Option<Self> {
        let t = t.trim().trim_end_matches('s');
        if let Some((n, d)) = t.split_once('/') {
            let d: i128 = d.trim().parse().ok()?;
            return (d > 0).then_some(Self::new(n.trim().parse().ok()?, d.max(1)));
        }
        if let Ok(n) = t.parse::<i128>() {
            return Some(Self(n, 1));
        }
        t.parse::<f64>().ok().filter(|v| v.is_finite()).map(|v| Self::new((v * 1e9).round() as i128, 1_000_000_000))
    }
}

impl std::fmt::Display for Time {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        if self.1 == 1 { write!(f, "{}s", self.0) } else { write!(f, "{}/{}s", self.0, self.1) }
    }
}

fn esc(t: &str) -> String {
    t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

const DISSOLVE: &str = "FxPlug:4731E73A-8DAC-4113-9A30-AE85B1761265";
const TITLE: &str = ".../Titles.localized/Bumper:Opener.localized/Basic Title.localized/Basic Title.moti";
const SOLID: &str = ".../Generators.localized/Solids.localized/Custom.localized/Custom.motn";
/// Where the local time of things without media begins.
const HOUR: Time = Time(3600, 1);

struct Writer<'a> {
    p: &'a Project,
    resources: String,
    formats: Vec<(Rational, u32, u32)>,
    assets: Vec<Id>,
    nested: Vec<Id>,
    styles: usize,
}

pub fn write(p: &Project, t: &Timeline) -> String {
    let mut w = Writer { p, resources: String::new(), formats: Vec::new(), assets: Vec::new(), nested: Vec::new(), styles: 0 };
    let _ = writeln!(w.resources, "    <effect id=\"dissolve\" name=\"Cross Dissolve\" uid=\"{DISSOLVE}\"/>");
    let _ = writeln!(w.resources, "    <effect id=\"title\" name=\"Basic Title\" uid=\"{TITLE}\"/>");
    let _ = writeln!(w.resources, "    <effect id=\"solid\" name=\"Custom\" uid=\"{SOLID}\"/>");
    let sequence = w.sequence(t, 5);
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE fcpxml>\n<fcpxml version=\"1.10\">\n  <resources>\n{}  </resources>\n  \
         <library>\n    <event name=\"{}\">\n      <project name=\"{}\">\n{sequence}      </project>\n    </event>\n  </library>\n</fcpxml>\n",
        w.resources,
        esc(&p.name),
        esc(&t.name),
    )
}

impl Writer<'_> {
    fn format(&mut self, fps: Rational, w: u32, h: u32) -> String {
        let i = self.formats.iter().position(|f| *f == (fps, w, h)).unwrap_or_else(|| {
            self.formats.push((fps, w, h));
            let i = self.formats.len();
            let _ = writeln!(
                self.resources,
                "    <format id=\"f{i}\" name=\"FFVideoFormatRateUndefined\" frameDuration=\"{}\" width=\"{w}\" height=\"{h}\" colorSpace=\"1-1-1 (Rec. 709)\"/>",
                Time::frames(1, fps)
            );
            i - 1
        });
        format!("f{}", i + 1)
    }

    /// Time of the first frame of a media file.
    fn first(m: &MediaItem) -> Time {
        Time::frames(m.start_timecode, m.fps)
    }

    fn asset(&mut self, m: &MediaItem) -> String {
        if !self.assets.contains(&m.id) {
            self.assets.push(m.id);
            let format = if m.has_video() { format!(" format=\"{}\" hasVideo=\"1\" videoSources=\"1\"", self.format(m.fps, m.width.max(16), m.height.max(16))) } else { String::new() };
            let sound = if m.has_audio { format!(" hasAudio=\"1\" audioSources=\"1\" audioChannels=\"{}\" audioRate=\"48000\"", m.channels.max(1)) } else { String::new() };
            let len = if m.kind == MediaKind::Image { Time(0, 1) } else { Time::us(m.duration_us) };
            let _ = writeln!(
                self.resources,
                "    <asset id=\"a{}\" name=\"{}\" start=\"{}\" duration=\"{len}\"{format}{sound}>\n      <media-rep kind=\"original-media\" src=\"{}\"/>\n    </asset>",
                m.id,
                esc(&m.name),
                Self::first(m),
                to_url(&m.path)
            );
        }
        format!("a{}", m.id)
    }

    fn sequence(&mut self, t: &Timeline, deep: usize) -> String {
        let fps = t.fps;
        let format = self.format(fps, t.width, t.height);
        let pad = "  ".repeat(deep - 1);
        let kind = if t.drop_frame { "DF" } else { "NDF" };
        let mut out = format!(
            "{pad}<sequence format=\"{format}\" duration=\"{}\" tcStart=\"{}\" tcFormat=\"{kind}\" audioLayout=\"stereo\" audioRate=\"48k\">\n{pad}  <spine>\n",
            Time::frames(t.duration(), fps),
            Time::frames(t.start_timecode, fps),
        );
        // Sound of the lowest sound track that belongs to a clip of the storyline goes with it.
        let main: Vec<Arc<Clip>> = t.video.first().map(|t| t.clips.clone()).unwrap_or_default();
        let with = |c: &Clip| t.audio.first().and_then(|a| {
            a.clips.iter().find(|x| x.link != 0 && x.link == c.link && (x.start, x.duration, x.source_in_us, x.kind.clone()) == (c.start, c.duration, c.source_in_us, c.kind.clone())).cloned()
        });
        // Everything else, by lane.
        let mut others: Vec<(i32, Arc<Clip>, bool)> = Vec::new();
        for (i, x) in t.video.iter().enumerate().skip(1) {
            others.extend(x.clips.iter().map(|c| (i as i32, c.clone(), false)));
        }
        for (i, x) in t.audio.iter().enumerate() {
            let own = |c: &Arc<Clip>| i == 0 && main.iter().any(|m| with(m).is_some_and(|w| w.id == c.id));
            others.extend(x.clips.iter().filter(|c| !own(c)).map(|c| (-(i as i32) - 1, c.clone(), true)));
        }
        let mut done = vec![false; others.len()];
        let end = t.duration();
        let mut at = 0;
        let zero = Time(0, 1);
        let mut hang = |w: &mut Self, from: i64, to: i64, base: Time| {
            let mut s = String::new();
            for (k, (lane, c, sound)) in others.iter().enumerate() {
                if !done[k] && c.start >= from && c.start < to {
                    done[k] = true;
                    let offset = base.plus(Time::frames(c.start - from, fps));
                    s += &w.clip(t, c, *sound, None, &format!(" lane=\"{lane}\""), offset, "", deep + 2);
                }
            }
            s
        };
        let marks = |from: i64, to: i64, base: Time| -> String {
            t.markers
                .iter()
                .filter(|m| m.frame >= from && m.frame < to)
                .map(|m| {
                    let note = if m.note.is_empty() { String::new() } else { format!(" note=\"{}\"", esc(&m.note)) };
                    let start = base.plus(Time::frames(m.frame - from, fps));
                    format!("{pad}      <marker start=\"{start}\" duration=\"{}\" value=\"{}\"{note}/>\n", Time::frames(1, fps), esc(&m.name))
                })
                .collect()
        };
        for (i, c) in main.iter().enumerate() {
            if c.start > at {
                let inner = hang(self, at, c.start, HOUR) + &marks(at, c.start, HOUR);
                out += &gap(&pad, Time::frames(at, fps), Time::frames(c.start - at, fps), &inner);
            }
            if let Some(tr) = c.transition_in {
                let before = if i > 0 && main[i - 1].end() == c.start { tr.before_cut() } else { 0 };
                out += &transition(&pad, Time::frames(c.start - before, fps), Time::frames(tr.duration, fps));
            }
            let base = self.local(c, fps);
            let inner = hang(self, c.start, c.end(), base) + &marks(c.start, c.end(), base);
            let sound = with(c);
            out += &self.clip(t, c, false, sound.as_deref(), "", Time::frames(c.start, fps), &inner, deep + 1);
            if let Some(tr) = c.transition_out {
                out += &transition(&pad, Time::frames(c.end() - tr.duration, fps), Time::frames(tr.duration, fps));
            }
            at = c.end();
        }
        if at < end || main.is_empty() {
            let inner = hang(self, at, i64::MAX, HOUR) + &marks(at, i64::MAX, HOUR);
            out += &gap(&pad, Time::frames(at, fps), Time::frames((end - at).max(1), fps), &inner);
        }
        let _ = zero;
        out + &format!("{pad}  </spine>\n{pad}</sequence>\n")
    }

    /// Local time at which a clip begins.
    fn local(&self, c: &Clip, fps: Rational) -> Time {
        if c.speed != 1.0 || c.reverse || c.ramp().is_some() {
            return Time(0, 1);
        }
        let from = Time::frames(fps.us_to_frames_round(c.source_in_us), fps);
        match c.media_id().and_then(|m| self.p.media_item(m)) {
            Some(m) if m.kind != MediaKind::Image => Self::first(m).plus(from),
            _ if c.nested_id().is_some() => from,
            _ => HOUR,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn clip(&mut self, t: &Timeline, c: &Clip, sound: bool, with: Option<&Clip>, lane: &str, offset: Time, inner: &str, deep: usize) -> String {
        let fps = t.fps;
        let pad = "  ".repeat(deep);
        let start = self.local(c, fps);
        let on = if c.enabled { "" } else { " enabled=\"0\"" };
        let times = format!("offset=\"{offset}\" name=\"{}\" start=\"{start}\" duration=\"{}\"{on}", esc(&c.name), Time::frames(c.duration, fps));
        let p = self.p;
        let (tag, head, first) = match &c.kind {
            ClipKind::Media { media } => {
                let Some(m) = p.media_item(*media) else { return String::new() };
                let id = self.asset(m);
                if m.kind == MediaKind::Image {
                    ("video", format!("ref=\"{id}\""), String::new())
                } else {
                    let enable = match (sound, with.is_some(), m.has_audio && m.has_video()) {
                        (true, _, true) => " srcEnable=\"audio\"",
                        (false, false, true) => " srcEnable=\"video\"",
                        _ => "",
                    };
                    let role = if sound || with.is_some() { " audioRole=\"dialogue\"" } else { "" };
                    ("asset-clip", format!("ref=\"{id}\"{enable}{role}"), String::new())
                }
            }
            ClipKind::Nested { timeline } => {
                let Some(n) = p.timeline_by_id(*timeline) else { return String::new() };
                if !self.nested.contains(timeline) {
                    self.nested.push(*timeline);
                    let inside = self.sequence(n, 4);
                    let _ = write!(self.resources, "    <media id=\"m{}\" name=\"{}\">\n{inside}    </media>\n", n.id, esc(&n.name));
                }
                let enable = if sound { " srcEnable=\"audio\"" } else if with.is_none() { " srcEnable=\"video\"" } else { "" };
                ("ref-clip", format!("ref=\"m{timeline}\"{enable}"), String::new())
            }
            ClipKind::Title(x) => {
                self.styles += 1;
                let id = self.styles;
                let color = |c: [u8; 4]| c.map(|v| format!("{:.4}", v as f32 / 255.0)).join(" ");
                let align = ["left", "center", "right"][x.align as usize];
                let bold = if x.bold { " bold=\"1\"" } else { "" };
                let italic = if x.italic { " italic=\"1\"" } else { "" };
                let font = if x.font.is_empty() { "Helvetica" } else { &x.font };
                let edge = if x.outline > 0.0 { format!(" strokeColor=\"{}\" strokeWidth=\"{}\"", color(x.outline_color), x.outline) } else { String::new() };
                let place = [(x.x - 0.5) * t.width as f32, (0.5 - x.y) * t.height as f32];
                let body = format!(
                    "{pad}  <param name=\"Position\" key=\"9999/999166631/999166633/1/100/101\" value=\"{:.2} {:.2}\"/>\n\
                     {pad}  <text><text-style ref=\"ts{id}\">{}</text-style></text>\n\
                     {pad}  <text-style-def id=\"ts{id}\"><text-style font=\"{}\" fontSize=\"{}\" fontColor=\"{}\" alignment=\"{align}\"{bold}{italic}{edge}/></text-style-def>\n",
                    place[0], place[1], esc(&x.text), esc(font), x.size, color(x.color)
                );
                ("title", "ref=\"title\"".into(), body)
            }
            ClipKind::Solid(s) => {
                let s = s.map(|v| format!("{:.4}", v as f32 / 255.0)).join(" ");
                ("video", "ref=\"solid\"".into(), format!("{pad}  <param name=\"Color\" key=\"9999/1/2\" value=\"{s}\"/>\n"))
            }
            // Nothing in the other program stands for these; a gap keeps the time.
            _ if lane.is_empty() => return gap(&"  ".repeat(deep - 2), offset, Time::frames(c.duration, fps), inner),
            _ => return String::new(),
        };
        let mut s = format!("{pad}<{tag} {head}{lane} {times}>\n{first}");
        self.speed(&mut s, &pad, c, fps);
        if !sound {
            adjust(&mut s, &pad, t, c);
        }
        if let Some(a) = with.or(sound.then_some(c)) {
            volume(&mut s, &pad, a, start, fps);
        }
        s += inner;
        s + &format!("{pad}</{tag}>\n")
    }

    fn speed(&self, s: &mut String, pad: &str, c: &Clip, fps: Rational) {
        if c.speed == 1.0 && !c.reverse && c.ramp().is_none() {
            return;
        }
        let first = c.media_id().and_then(|m| self.p.media_item(m)).map_or(Time(0, 1), |m| Self::first(m));
        let mut at: Vec<i64> = vec![0, c.duration];
        if let Some(r) = c.ramp() {
            let step = fps.timecode_base() / 4;
            at.extend((1..).map(|i| i * step.max(1)).take_while(|f| *f < c.duration));
            at.extend(r.keys.iter().map(|k| k.frame).filter(|f| (0..c.duration).contains(f)));
            at.sort_unstable();
            at.dedup();
        }
        let _ = writeln!(s, "{pad}  <timeMap>");
        for f in at {
            let x = if c.reverse { c.duration - f } else { f };
            let value = first.plus(Time::us(c.source_in_us + c.span_us(x, fps)));
            let _ = writeln!(s, "{pad}    <timept time=\"{}\" value=\"{value}\" interp=\"linear\"/>", Time::frames(f, fps));
        }
        let _ = writeln!(s, "{pad}  </timeMap>");
    }
}

fn gap(pad: &str, offset: Time, duration: Time, inner: &str) -> String {
    format!("{pad}    <gap name=\"Gap\" offset=\"{offset}\" start=\"{HOUR}\" duration=\"{duration}\">\n{inner}{pad}    </gap>\n")
}

fn transition(pad: &str, offset: Time, duration: Time) -> String {
    format!("{pad}    <transition name=\"Cross Dissolve\" offset=\"{offset}\" duration=\"{duration}\">\n{pad}      <filter-video ref=\"dissolve\" name=\"Cross Dissolve\"/>\n{pad}    </transition>\n")
}

/// Crop, transform and opacity. Lengths are percent of the picture's height, upwards.
fn adjust(s: &mut String, pad: &str, t: &Timeline, c: &Clip) {
    use ParamId::*;
    let v = |id| c.params.at(id, 0);
    let h = t.height as f64;
    if [CropL, CropR, CropT, CropB].iter().any(|i| v(*i) != 0.0) {
        let k = t.width as f64 / h;
        let _ = writeln!(
            s,
            "{pad}  <adjust-crop mode=\"trim\"><trim-rect left=\"{:.4}\" top=\"{:.4}\" right=\"{:.4}\" bottom=\"{:.4}\"/></adjust-crop>",
            v(CropL) * k, v(CropT), v(CropR) * k, v(CropB)
        );
    }
    let place = [PosX, PosY, ZoomX, ZoomY, Rotation, AnchorX, AnchorY];
    if place.iter().any(|i| c.params.anim(*i).is_some()) {
        let at = |f: i64| {
            let v = |id| c.params.at(id, f);
            (
                format!("{:.4} {:.4}", v(PosX) / h * 100.0, -v(PosY) / h * 100.0),
                format!("{:.5} {:.5}", v(ZoomX), v(ZoomY)),
                format!("{:.4}", -v(Rotation)),
            )
        };
        let (x, z, r) = at(0);
        let anchor = if v(AnchorX) != 0.0 || v(AnchorY) != 0.0 { format!(" anchor=\"{:.4} {:.4}\"", v(AnchorX) / h * 100.0, -v(AnchorY) / h * 100.0) } else { String::new() };
        let _ = write!(s, "{pad}  <adjust-transform position=\"{x}\" scale=\"{z}\" rotation=\"{r}\"{anchor}");
        let mut keys: Vec<i64> = place.iter().filter_map(|i| c.params.anim(*i)).flat_map(|a| a.keys.iter().map(|k| k.frame)).collect();
        keys.sort_unstable();
        keys.dedup();
        if keys.is_empty() {
            s.push_str("/>\n");
        } else {
            s.push_str(">\n");
            for (name, pick) in [("position", 0), ("scale", 1), ("rotation", 2)] {
                let _ = write!(s, "{pad}    <param name=\"{name}\"><keyframeAnimation>");
                for f in &keys {
                    let a = at(*f);
                    let _ = write!(s, "<keyframe time=\"{}\" value=\"{}\"/>", Time::frames(*f, t.fps), [&a.0, &a.1, &a.2][pick]);
                }
                s.push_str("</keyframeAnimation></param>\n");
            }
            let _ = writeln!(s, "{pad}  </adjust-transform>");
        }
    }
    if let Some(a) = c.params.anim(Opacity) {
        let _ = write!(s, "{pad}  <adjust-blend amount=\"{:.4}\"", a.at(0) / 100.0);
        animation(s, a, "amount", |v| format!("{:.4}", v / 100.0), Time(0, 1), t.fps, "adjust-blend");
    }
}

fn animation(s: &mut String, a: &Anim, name: &str, f: impl Fn(f64) -> String, base: Time, fps: Rational, tag: &str) {
    if a.keys.is_empty() {
        s.push_str("/>\n");
        return;
    }
    let _ = write!(s, "><param name=\"{name}\"><keyframeAnimation>");
    for k in &a.keys {
        let _ = write!(s, "<keyframe time=\"{}\" value=\"{}\"/>", base.plus(Time::frames(k.frame, fps)), f(k.value));
    }
    let _ = writeln!(s, "</keyframeAnimation></param></{tag}>");
}

fn volume(s: &mut String, pad: &str, c: &Clip, base: Time, fps: Rational) {
    if let Some(a) = c.params.anim(ParamId::Volume) {
        let _ = write!(s, "{pad}  <adjust-volume amount=\"{:.2}dB\"", a.at(0));
        animation(s, a, "amount", |v| format!("{v:.2}dB"), base, fps, "adjust-volume");
    }
    if let Some(a) = c.params.anim(ParamId::Pan) {
        let _ = writeln!(s, "{pad}  <adjust-panner mode=\"1\" amount=\"{:.1}\"/>", a.at(0) * 100.0);
    }
}

// ---- reading ------------------------------------------------------------------------------

struct Asset {
    path: PathBuf,
    name: String,
    start: Time,
    duration: Time,
    video: bool,
    audio: bool,
    channels: u32,
    format: Option<(Rational, u32, u32)>,
}

struct Reader<'a, 'i> {
    formats: HashMap<&'a str, (Rational, u32, u32)>,
    assets: HashMap<&'a str, Asset>,
    names: HashMap<&'a str, &'a str>,
    media: HashMap<&'a str, Node<'a, 'i>>,
    made: HashMap<&'a str, Id>,
}

/// Something found in a storyline, at its place on the timeline.
struct Found {
    lane: i32,
    clip: Clip,
    sound: bool,
}

struct Joint {
    lane: i32,
    at: i64,
    duration: i64,
}

fn time(n: &Node, name: &str) -> Option<Time> {
    n.attribute(name).and_then(Time::parse)
}

fn child<'a, 'i>(n: &Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    n.children().find(|c| c.has_tag_name(name))
}

pub fn read(text: &str, d: &mut Desk) -> Result<(), String> {
    let doc = Document::parse_with_options(text, roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() })
        .map_err(|e| format!("Not a Final Cut Pro XML file: {e}"))?;
    let root = doc.root_element();
    if !root.has_tag_name("fcpxml") {
        return Err("Not a Final Cut Pro XML file".into());
    }
    let mut r = Reader { formats: HashMap::new(), assets: HashMap::new(), names: HashMap::new(), media: HashMap::new(), made: HashMap::new() };
    let resources = child(&root, "resources");
    for n in resources.iter().flat_map(|r| r.children()).filter(|n| n.is_element()) {
        let Some(id) = n.attribute("id") else { continue };
        r.names.insert(id, n.attribute("name").unwrap_or(""));
        let number = |k: &str| n.attribute(k).and_then(|v| v.parse::<u32>().ok()).unwrap_or(0);
        match n.tag_name().name() {
            "format" => {
                let fps = time(&n, "frameDuration").filter(|t| t.0 > 0).map(|t| Rational::new(t.1 as i64, t.0 as i64));
                let known = fps.or_else(|| rate_in(n.attribute("name").unwrap_or("")));
                r.formats.insert(id, (known.map_or(Rational::new(24, 1), |f| rate(f.as_f64())), number("width"), number("height")));
            }
            "asset" => {
                let src = n.attribute("src").or_else(|| child(&n, "media-rep").and_then(|m| m.attribute("src"))).unwrap_or("");
                let on = |k: &str| n.attribute(k) == Some("1");
                let a = Asset {
                    path: from_url(src),
                    name: n.attribute("name").unwrap_or("").to_string(),
                    start: time(&n, "start").unwrap_or(Time(0, 1)),
                    duration: time(&n, "duration").unwrap_or(Time(0, 1)),
                    video: on("hasVideo"),
                    audio: on("hasAudio"),
                    channels: number("audioChannels"),
                    format: n.attribute("format").and_then(|f| r.formats.get(f)).copied(),
                };
                r.assets.insert(id, a);
            }
            "media" => drop(r.media.insert(id, n)),
            _ => {}
        }
    }
    for s in root.descendants().filter(|n| n.has_tag_name("sequence") && !n.ancestors().any(|a| a.has_tag_name("resources"))) {
        let name = s.parent().and_then(|p| p.attribute("name")).unwrap_or("Imported").to_string();
        let id = r.sequence(d, &s, &name, TimelineKind::Normal, 0);
        d.out.timelines.push(id);
    }
    Ok(())
}

/// A rate hidden in a name like `FFVideoFormat1080p2398`.
fn rate_in(name: &str) -> Option<Rational> {
    let digits = name.rsplit(['p', 'i']).next()?;
    let v: f64 = digits.parse().ok()?;
    Some(rate(if v > 200.0 { v / 100.0 } else { v }))
}

impl<'a, 'i> Reader<'a, 'i> {
    fn sequence(&mut self, d: &mut Desk, s: &Node<'a, 'i>, name: &str, kind: TimelineKind, depth: usize) -> Id {
        let (fps, w, h) = s.attribute("format").and_then(|f| self.formats.get(f)).copied().unwrap_or((Rational::new(24, 1), 1920, 1080));
        let mut t = d.timeline(name, fps, w, h);
        t.kind = kind;
        t.start_timecode = time(s, "tcStart").map_or(0, |x| x.to_frames(fps));
        t.drop_frame = s.attribute("tcFormat") == Some("DF");
        let (mut found, mut joints, mut marks) = (Vec::new(), Vec::new(), Vec::new());
        if let Some(spine) = child(s, "spine") {
            // The storyline counts from the timecode of the sequence or from zero.
            let first = spine.children().find_map(|c| time(&c, "offset"));
            let zero = time(s, "tcStart").filter(|z| first.is_some_and(|f| f.seconds() >= z.seconds() - 1e-6) && z.0 > 0).unwrap_or(Time(0, 1));
            self.story(d, &t, &spine, Time(0, 1), zero, 0, &mut found, &mut joints, &mut marks, depth);
        }
        self.lay(d, &mut t, found, joints);
        marks.sort_by_key(|m: &Marker| m.frame);
        marks.dedup_by_key(|m| m.frame);
        t.markers = marks;
        d.finish(t)
    }

    /// Walks a storyline that begins at `at` of the timeline, where its own clock shows `clock`.
    #[allow(clippy::too_many_arguments)]
    fn story(
        &mut self,
        d: &mut Desk,
        t: &Timeline,
        spine: &Node<'a, 'i>,
        at: Time,
        clock: Time,
        lane: i32,
        found: &mut Vec<Found>,
        joints: &mut Vec<Joint>,
        marks: &mut Vec<Marker>,
        depth: usize,
    ) {
        let mut next = clock;
        for n in spine.children().filter(|n| n.is_element()) {
            let duration = time(&n, "duration").unwrap_or(Time(0, 1));
            if n.has_tag_name("transition") {
                let from = at.plus(time(&n, "offset").unwrap_or(next).minus(clock)).to_frames(t.fps);
                joints.push(Joint { lane, at: from, duration: duration.to_frames(t.fps) });
                continue;
            }
            let offset = time(&n, "offset").unwrap_or(next);
            self.item(d, t, &n, at.plus(offset.minus(clock)), lane, found, joints, marks, depth);
            next = offset.plus(duration);
        }
    }

    /// One element at a place of the timeline, and what hangs on it.
    #[allow(clippy::too_many_arguments)]
    fn item(
        &mut self,
        d: &mut Desk,
        t: &Timeline,
        n: &Node<'a, 'i>,
        at: Time,
        lane: i32,
        found: &mut Vec<Found>,
        joints: &mut Vec<Joint>,
        marks: &mut Vec<Marker>,
        depth: usize,
    ) {
        let fps = t.fps;
        let tag = n.tag_name().name();
        if tag == "audition" {
            if let Some(first) = n.children().find(|c| c.is_element()) {
                self.item(d, t, &first, at, lane, found, joints, marks, depth);
            }
            return;
        }
        let name = n.attribute("name").unwrap_or("").to_string();
        let duration = time(n, "duration").unwrap_or(Time(0, 1));
        let (start, end) = (at.to_frames(fps), at.plus(duration).to_frames(fps));
        let asset = n.attribute("ref").and_then(|r| self.assets.get(r));
        let first = asset.map_or(Time(0, 1), |a| a.start);
        let local = time(n, "start").unwrap_or(first);
        let map = self.time_map(d, n, local, duration, fps);
        let base = |kind: ClipKind, source: Time| {
            let mut c = Clip::new(kind, name.clone(), start, end - start);
            c.enabled = n.attribute("enabled") != Some("0");
            c.source_in_us = source.to_us().max(0);
            if let Some((from, speed, back, ramp)) = &map {
                c.source_in_us = from.minus(first).to_us().max(0);
                (c.speed, c.reverse) = (*speed, *back);
                if let Some(r) = ramp {
                    c.params.modify(ParamId::Speed, |a| *a = r.clone());
                }
            }
            c
        };
        let enable = n.attribute("srcEnable").unwrap_or("all");
        match tag {
            "asset-clip" | "video" | "audio" if asset.is_some() => {
                let a = asset.unwrap();
                let (video, audio) = (a.video && tag != "audio" && enable != "audio", a.audio && tag != "video" && enable != "video");
                let path = if a.path.as_os_str().is_empty() { PathBuf::from(&a.name) } else { a.path.clone() };
                let still = a.video && a.duration.0 == 0;
                let id = d.media(&path, |m| {
                    m.kind = if still { MediaKind::Image } else if a.video { MediaKind::Video } else { MediaKind::Audio };
                    m.name = if a.name.is_empty() { m.name.clone() } else { a.name.clone() };
                    m.duration_us = a.duration.to_us();
                    (m.has_audio, m.channels) = (a.audio, a.channels.max(if a.audio { 2 } else { 0 }));
                    if let Some((f, w, h)) = a.format {
                        (m.fps, m.width, m.height) = (f, w, h);
                    }
                    m.start_timecode = a.start.to_frames(m.fps);
                });
                let kind = ClipKind::Media { media: id };
                if video {
                    let mut c = base(kind.clone(), if still { Time(0, 1) } else { local.minus(first) });
                    adjusted(n, t, &mut c);
                    found.push(Found { lane, clip: c, sound: false });
                }
                if audio {
                    let mut c = base(kind, local.minus(first));
                    sounded(n, &mut c, local, fps);
                    found.push(Found { lane, clip: c, sound: true });
                }
            }
            "title" => {
                let mut x = title(n, t);
                if x.text.is_empty() {
                    x.text = name.clone();
                }
                let mut c = base(ClipKind::Title(x), Time(0, 1));
                adjusted(n, t, &mut c);
                found.push(Found { lane, clip: c, sound: false });
            }
            "video" => {
                // A generator of the other program.
                let color = n.children().find(|c| c.has_tag_name("param") && c.attribute("name") == Some("Color")).and_then(|c| numbers(c.attribute("value")));
                let rgb = color.map_or([0, 0, 0], |c| std::array::from_fn(|i| (c.get(i).copied().unwrap_or(0.0) * 255.0).round() as u8));
                let mut c = base(ClipKind::Solid(rgb), Time(0, 1));
                adjusted(n, t, &mut c);
                found.push(Found { lane, clip: c, sound: false });
            }
            "ref-clip" | "mc-clip" if depth < 8 => {
                if let Some((id, angles)) = n.attribute("ref").and_then(|r| self.nested(d, r, depth)) {
                    let source = |x: &str| {
                        let s = n.children().find(|c| c.has_tag_name("mc-source") && matches!(c.attribute("srcEnable"), None | Some("all")) || c.has_tag_name("mc-source") && c.attribute("srcEnable") == Some(x));
                        s.and_then(|s| s.attribute("angleID")).and_then(|a| angles.iter().position(|b| *b == a))
                    };
                    let multi = tag == "mc-clip";
                    let len = d.p.timeline_by_id(id).map_or(0, |t| t.fps.frames_to_us(t.duration()));
                    for (sound, off, word) in [(false, "audio", "video"), (true, "video", "audio")] {
                        if enable == off {
                            continue;
                        }
                        let mut c = base(ClipKind::Nested { timeline: id }, time(n, "start").unwrap_or(Time(0, 1)));
                        c.source_duration_us = len.max(c.source_in_us + c.span_us(c.duration, fps));
                        c.angle = if multi { Some(source(word).unwrap_or(0)) } else { None };
                        if sound { sounded(n, &mut c, local, fps) } else { adjusted(n, t, &mut c) }
                        found.push(Found { lane, clip: c, sound });
                    }
                }
            }
            "clip" | "sync-clip" => {
                // A container: what lies inside shows for the container's time.
                let inner: Vec<_> = n.children().filter(|c| c.is_element() && c.attribute("lane").is_none() && matches!(c.tag_name().name(), "video" | "audio" | "asset-clip" | "spine")).collect();
                for i in inner {
                    if i.has_tag_name("spine") {
                        let mut list = Vec::new();
                        self.story(d, t, &i, at.minus(local), Time(0, 1), lane, &mut list, joints, marks, depth);
                        found.extend(list.into_iter().filter_map(|f| cut(f, start, end, fps)));
                        continue;
                    }
                    let from = time(&i, "offset").unwrap_or(Time(0, 1));
                    let mut list = Vec::new();
                    self.item(d, t, &i, at.plus(from).minus(local), lane, &mut list, joints, marks, depth);
                    // Sound lies inside the picture of a `clip`.
                    for s in i.children().filter(|c| c.has_tag_name("audio")) {
                        let base = time(&i, "start").unwrap_or(Time(0, 1));
                        let from = at.plus(from).minus(local).plus(time(&s, "offset").unwrap_or(base).minus(base));
                        self.item(d, t, &s, from, lane, &mut list, joints, marks, depth);
                    }
                    for mut f in list.into_iter().filter_map(|f| cut(f, start, end, fps)) {
                        f.clip.name = name.clone();
                        if f.sound { sounded(n, &mut f.clip, local, fps) } else { adjusted(n, t, &mut f.clip) }
                        found.push(f);
                    }
                }
            }
            "gap" => {}
            other => d.note(format!("“{name}” ({other}) is not taken over")),
        }
        // What hangs on this element: offsets count in its local time.
        for c in n.children().filter(|c| c.is_element()) {
            let place = time(&c, "offset").unwrap_or(local);
            match (c.tag_name().name(), c.attribute("lane").and_then(|l| l.parse::<i32>().ok())) {
                ("marker" | "chapter-marker", _) => {
                    let frame = at.plus(time(&c, "start").unwrap_or(local).minus(local)).to_frames(fps);
                    if frame >= 0 {
                        let text = |k: &str| c.attribute(k).unwrap_or("").to_string();
                        marks.push(Marker { frame, name: text("value"), note: text("note"), color: [74, 146, 255] });
                    }
                }
                ("spine", Some(l)) => self.story(d, t, &c, at.plus(place.minus(local)), Time(0, 1), lane + l, found, joints, marks, depth),
                (_, Some(l)) => self.item(d, t, &c, at.plus(place.minus(local)), lane + l, found, joints, marks, depth),
                _ => {}
            }
        }
    }

    /// Source time at the start, speed, direction and curve of a `timeMap`.
    #[allow(clippy::type_complexity)]
    fn time_map(&self, d: &mut Desk, n: &Node, local: Time, duration: Time, fps: Rational) -> Option<(Time, f64, bool, Option<Anim>)> {
        let map = child(n, "timeMap")?;
        let mut pts: Vec<(f64, f64)> = map.children().filter(|c| c.has_tag_name("timept")).filter_map(|c| Some((time(&c, "time")?.seconds(), time(&c, "value")?.seconds()))).collect();
        pts.sort_by(|a, b| a.0.total_cmp(&b.0));
        pts.dedup_by(|a, b| (a.0 - b.0).abs() < 1e-9);
        if pts.len() < 2 {
            return None;
        }
        let at = |x: f64| {
            let i = pts.partition_point(|p| p.0 <= x).clamp(1, pts.len() - 1);
            let ((x0, y0), (x1, y1)) = (pts[i - 1], pts[i]);
            y0 + (y1 - y0) * (x - x0) / (x1 - x0)
        };
        let (a, b) = (local.seconds(), local.plus(duration).seconds());
        let (from, to) = (at(a), at(b));
        let mean = (to - from) / (b - a).max(1e-9);
        let exact = |v: f64| Time::new((v * 1e6).round() as i128, 1_000_000);
        let slopes: Vec<(f64, f64)> = pts.windows(2).filter(|w| w[1].0 > a && w[0].0 < b).map(|w| (w[0].0, (w[1].1 - w[0].1) / (w[1].0 - w[0].0))).collect();
        let even = slopes.iter().all(|s| (s.1 - mean).abs() < 0.002 * mean.abs().max(0.01));
        if even || mean < 0.0 || slopes.iter().any(|s| s.1 <= 0.04) {
            if !even {
                d.note("A speed change with stops or turns is taken over at its mean speed");
            }
            let speed = mean.abs().clamp(0.01, 100.0);
            return Some((exact(if mean < 0.0 { to } else { from }), (speed * 1e5).round() / 1e5, mean < 0.0, None));
        }
        let mut curve = Anim::new(100.0);
        for (x, v) in slopes {
            let frame = ((x - a).max(0.0) * fps.as_f64()).round() as i64;
            curve.keys.retain(|k| k.frame != frame);
            curve.keys.push(Key { frame, value: (v * 100.0).clamp(5.0, 1000.0), interp: Interp::Hold });
        }
        Some((exact(from), 1.0, false, Some(curve)))
    }

    /// The timeline of a compound or multicam resource, and the ids of its angles.
    fn nested(&mut self, d: &mut Desk, id: &'a str, depth: usize) -> Option<(Id, Vec<&'a str>)> {
        let n = *self.media.get(id)?;
        let name = n.attribute("name").unwrap_or("Compound Clip").to_string();
        if let Some(s) = child(&n, "sequence") {
            let t = match self.made.get(id) {
                Some(t) => *t,
                None => self.sequence(d, &s, &name, TimelineKind::Compound, depth + 1),
            };
            self.made.insert(id, t);
            return Some((t, Vec::new()));
        }
        let m = child(&n, "multicam")?;
        let angles: Vec<_> = m.children().filter(|c| c.has_tag_name("mc-angle")).collect();
        let ids = angles.iter().map(|a| a.attribute("angleID").unwrap_or("")).collect();
        if let Some(t) = self.made.get(id) {
            return Some((*t, ids));
        }
        let (fps, w, h) = m.attribute("format").and_then(|f| self.formats.get(f)).copied().unwrap_or((Rational::new(24, 1), 1920, 1080));
        let mut t = d.timeline(&name, fps, w, h);
        t.kind = TimelineKind::Multicam;
        let zero = time(&m, "tcStart").unwrap_or(Time(0, 1));
        for a in angles {
            let (mut found, mut joints, mut marks) = (Vec::new(), Vec::new(), Vec::new());
            let first = a.children().find_map(|c| time(&c, "offset"));
            let clock = if first.is_some_and(|f| f.seconds() >= zero.seconds() - 1e-6) { zero } else { Time(0, 1) };
            self.story(d, &t, &a, Time(0, 1), clock, 0, &mut found, &mut joints, &mut marks, depth + 1);
            for (kind, sound) in [(TrackKind::Video, false), (TrackKind::Audio, true)] {
                let r = t.add_track(kind, None);
                t.track_mut(r).unwrap().name = a.attribute("name").unwrap_or("").to_string();
                let clips = found.iter().filter(|f| f.sound == sound && f.lane == 0).map(|f| f.clip.clone()).collect();
                d.put(&mut t, r, clips);
            }
        }
        let made = d.finish(t);
        self.made.insert(id, made);
        Some((made, ids))
    }

    /// Lanes become tracks; a clip that would lie over another goes one further.
    fn lay(&mut self, d: &mut Desk, t: &mut Timeline, mut found: Vec<Found>, joints: Vec<Joint>) {
        found.sort_by_key(|f| (f.lane.abs(), f.clip.start));
        let low = found.iter().filter(|f| !f.sound).map(|f| f.lane).min().unwrap_or(0).min(0);
        let mut lanes: HashMap<(i32, bool), usize> = HashMap::new();
        for f in found {
            let kind = if f.sound { TrackKind::Audio } else { TrackKind::Video };
            let mut index = if f.sound {
                if f.lane < 0 { (-f.lane - 1) as usize } else { f.lane as usize }
            } else {
                (f.lane - low) as usize
            };
            if f.clip.duration < 1 {
                continue;
            }
            while t.track(TrackRef { kind, index }).is_some_and(|x| !x.is_empty_in(f.clip.start, f.clip.end())) {
                index += 1;
            }
            lanes.entry((f.lane, f.sound)).or_insert(index);
            d.put(t, TrackRef { kind, index }, vec![f.clip]);
        }
        for j in joints {
            for (sound, kind) in [(false, TrackKind::Video), (true, TrackKind::Audio)] {
                let Some(index) = lanes.get(&(j.lane, sound)) else { continue };
                let r = TrackRef { kind, index: *index };
                let clips = &t.track(r).unwrap().clips;
                // The cut under the transition, or the end of a clip it begins or ends with.
                let edges = clips.iter().flat_map(|c| [c.start, c.end()]);
                let Some(cut) = edges.filter(|e| (j.at..=j.at + j.duration).contains(e)).min_by_key(|e| (2 * e - 2 * j.at - j.duration).abs()) else { continue };
                if sound && clips.iter().all(|c| c.start != cut || c.link == 0) && clips.iter().all(|c| c.end() != cut) {
                    continue;
                }
                join(t, r, cut, TransitionKind::CrossDissolve, cut - j.at, j.at + j.duration - cut);
            }
        }
    }
}

/// Keeps the part of a clip that lies in a range.
fn cut(mut f: Found, a: i64, b: i64, fps: Rational) -> Option<Found> {
    let c = &mut f.clip;
    let (head, tail) = ((a - c.start).max(0), (c.end() - b).max(0));
    if c.duration - head - tail < 1 {
        return None;
    }
    c.source_in_us += c.span_us(if c.reverse { tail } else { head }, fps);
    c.start += head;
    c.duration -= head + tail;
    Some(f)
}

fn numbers(t: Option<&str>) -> Option<Vec<f64>> {
    let v: Vec<f64> = t?.split_whitespace().filter_map(|x| x.trim_end_matches("dB").parse().ok()).collect();
    (!v.is_empty()).then_some(v)
}

/// Keys of a `param`: clip-local frame and numbers.
fn keyed(n: &Node, name: &str, base: Time, fps: Rational) -> Vec<(i64, Vec<f64>)> {
    let p = n.children().find(|c| c.has_tag_name("param") && c.attribute("name") == Some(name));
    let keys = p.iter().flat_map(|p| p.descendants()).filter(|c| c.has_tag_name("keyframe"));
    keys.filter_map(|k| Some((time(&k, "time")?.minus(base).to_frames(fps), numbers(k.attribute("value"))?))).collect()
}

fn set(c: &mut Clip, id: ParamId, plain: Option<f64>, keys: &[(i64, f64)]) {
    if let Some(v) = plain.filter(|v| v.is_finite()) {
        c.params.modify(id, |a| *a = Anim::new(v));
    }
    if keys.len() > 1 {
        c.params.modify(id, |a| keys.iter().for_each(|(f, v)| a.set_key(*f, *v)));
    }
}

fn adjusted(n: &Node, t: &Timeline, c: &mut Clip) {
    use ParamId::*;
    let (h, fps) = (t.height as f64, t.fps);
    let zero = Time(0, 1);
    if let Some(a) = child(n, "adjust-transform") {
        let get = |k: &str| numbers(a.attribute(k));
        let list = |k: &str, i: usize, f: &dyn Fn(f64) -> f64| -> Vec<(i64, f64)> { keyed(&a, k, zero, fps).into_iter().filter_map(|(x, v)| Some((x, f(*v.get(i)?)))).collect() };
        let part = |v: &Option<Vec<f64>>, i: usize| v.as_ref().and_then(|v| v.get(i).copied());
        let (pos, scale, rot, anchor) = (get("position"), get("scale"), get("rotation"), get("anchor"));
        let px = |v: f64| v * h / 100.0;
        set(c, PosX, part(&pos, 0).filter(|v| *v != 0.0).map(px), &list("position", 0, &px));
        set(c, PosY, part(&pos, 1).filter(|v| *v != 0.0).map(|v| -px(v)), &list("position", 1, &|v| -px(v)));
        set(c, ZoomX, part(&scale, 0).filter(|v| *v != 1.0), &list("scale", 0, &|v| v));
        set(c, ZoomY, part(&scale, 1).filter(|v| *v != 1.0), &list("scale", 1, &|v| v));
        set(c, Rotation, part(&rot, 0).filter(|v| *v != 0.0).map(|v| -v), &list("rotation", 0, &|v| -v));
        set(c, AnchorX, part(&anchor, 0).filter(|v| *v != 0.0).map(px), &[]);
        set(c, AnchorY, part(&anchor, 1).filter(|v| *v != 0.0).map(|v| -px(v)), &[]);
    }
    if let Some(r) = child(n, "adjust-crop").and_then(|a| child(&a, "trim-rect").or_else(|| child(&a, "crop-rect"))) {
        let k = h / t.width as f64;
        for (name, id, k) in [("left", CropL, k), ("right", CropR, k), ("top", CropT, 1.0), ("bottom", CropB, 1.0)] {
            let v = r.attribute(name).and_then(|v| v.parse::<f64>().ok()).filter(|v| *v > 0.0);
            set(c, id, v.map(|v| (v * k).min(100.0)), &[]);
        }
    }
    if let Some(a) = child(n, "adjust-blend") {
        let keys: Vec<_> = keyed(&a, "amount", zero, fps).into_iter().map(|(f, v)| (f, v[0] * 100.0)).collect();
        set(c, Opacity, a.attribute("amount").and_then(|v| v.parse::<f64>().ok()).filter(|v| *v != 1.0).map(|v| v * 100.0), &keys);
    }
}

fn sounded(n: &Node, c: &mut Clip, base: Time, fps: Rational) {
    if let Some(a) = child(n, "adjust-volume") {
        let keys: Vec<_> = keyed(&a, "amount", base, fps).into_iter().map(|(f, v)| (f, v[0].clamp(-96.0, 24.0))).collect();
        let v = numbers(a.attribute("amount")).map(|v| v[0].clamp(-96.0, 24.0)).filter(|v| *v != 0.0);
        set(c, ParamId::Volume, v, &keys);
    }
    if let Some(v) = child(n, "adjust-panner").and_then(|a| numbers(a.attribute("amount"))) {
        set(c, ParamId::Pan, Some((v[0] / 100.0).clamp(-1.0, 1.0)), &[]);
    }
}

fn title(n: &Node, t: &Timeline) -> Title {
    let mut x = Title::presets().into_iter().next().map(|p| p.1).unwrap_or_else(Title::caption);
    let texts = n.children().filter(|c| c.has_tag_name("text"));
    let lines: Vec<String> = texts.map(|c| c.descendants().filter(|d| d.is_text()).filter_map(|d| d.text()).collect::<String>().trim().to_string()).collect();
    x.text = lines.into_iter().filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n");
    if let Some(s) = child(n, "text-style-def").and_then(|d| child(&d, "text-style")) {
        let number = |k: &str| s.attribute(k).and_then(|v| v.parse::<f32>().ok());
        let color = |k: &str| numbers(s.attribute(k)).filter(|v| v.len() >= 3).map(|v| std::array::from_fn(|i| (v.get(i).copied().unwrap_or(1.0).clamp(0.0, 1.0) * 255.0).round() as u8));
        x.font = s.attribute("font").filter(|f| *f != "Helvetica").unwrap_or("").to_string();
        x.size = number("fontSize").unwrap_or(x.size).clamp(4.0, 2000.0);
        x.color = color("fontColor").unwrap_or(x.color);
        x.bold = s.attribute("bold") == Some("1") || s.attribute("fontFace").is_some_and(|f| f.contains("Bold"));
        x.italic = s.attribute("italic") == Some("1") || s.attribute("fontFace").is_some_and(|f| f.contains("Italic"));
        x.align = match s.attribute("alignment") {
            Some("left") => Align::Left,
            Some("right") => Align::Right,
            _ => Align::Center,
        };
        if let Some(w) = number("strokeWidth") {
            x.outline = w.abs();
            x.outline_color = color("strokeColor").unwrap_or(x.outline_color);
        }
    }
    let place = n.children().find(|c| c.has_tag_name("param") && c.attribute("name") == Some("Position"));
    if let Some(v) = place.and_then(|p| numbers(p.attribute("value"))).filter(|v| v.len() >= 2) {
        x.x = (0.5 + v[0] as f32 / t.width as f32).clamp(-1.0, 2.0);
        x.y = (0.5 - v[1] as f32 / t.height as f32).clamp(-1.0, 2.0);
    }
    x
}
