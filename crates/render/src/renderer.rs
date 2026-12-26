// SPDX-License-Identifier: GPL-3.0-or-later
//! From a timeline to a picture.

use crate::engine::{Engine, Output, Pending, Pic};
use crate::flow;
use crate::grade::Program;
use crate::image::*;
use crate::text::{At, Sprite, TextEngine};
use std::sync::Arc;
use yc_core::eval::{track_layer, Layer, Shot};
use yc_core::*;
use yc_media::FramePool;

/// Shown for media that cannot be read.
const OFFLINE: Px = [0.43, 0.07, 0.09, 1.0];
/// Timelines inside timelines, at most.
const DEEPEST: usize = 8;

pub struct Renderer {
    pub(crate) frames: FramePool,
    pub(crate) text: Option<TextEngine>,
    pub(crate) engine: Arc<Engine>,
    depth: usize,
}

/// Where and how large a timeline is rendered.
#[derive(Clone, Copy)]
pub(crate) struct Scene<'a> {
    pub p: &'a Project,
    pub t: &'a Timeline,
    pub w: usize,
    pub h: usize,
}

impl Scene<'_> {
    /// Canvas pixels per timeline pixel.
    pub fn scale(&self) -> f64 {
        self.w as f64 / self.t.width.max(1) as f64
    }
}

/// A clip's picture before its transform.
#[derive(Clone)]
pub(crate) struct Source {
    pub pic: Pic,
    /// Size on the canvas of the whole picture.
    pub size: (f64, f64),
    /// Where on the whole picture `pic` begins, in canvas pixels, when it is only a part.
    pub part: Option<(i64, i64)>,
}

impl Placement {
    /// Puts another move in front of this one: turned, scaled, then shifted.
    fn after(&self, zoom: f64, degrees: f64, shift: (f64, f64)) -> Self {
        let (s, c) = self.degrees.to_radians().sin_cos();
        let (x, y) = ((shift.0 - self.anchor.0) * self.zoom.0, (shift.1 - self.anchor.1) * self.zoom.1);
        Self {
            centre: (
                self.centre.0 + self.anchor.0 + x * c - y * s,
                self.centre.1 + self.anchor.1 + x * s + y * c,
            ),
            anchor: (0.0, 0.0),
            zoom: (self.zoom.0 * zoom, self.zoom.1 * zoom),
            degrees: self.degrees + degrees,
            ..*self
        }
    }

    /// The place of a part of the picture, `w` x `h` at `x`, `y` from its corner.
    fn part(&self, x: i64, y: i64, w: usize, h: usize) -> Self {
        let mut c = (x as f64 + w as f64 / 2.0 - self.size.0 / 2.0, y as f64 + h as f64 / 2.0 - self.size.1 / 2.0);
        if self.flip.0 {
            c.0 = -c.0;
        }
        if self.flip.1 {
            c.1 = -c.1;
        }
        Self {
            size: (w as f64, h as f64),
            centre: (self.centre.0 + c.0, self.centre.1 + c.1),
            anchor: (self.anchor.0 - c.0, self.anchor.1 - c.1),
            ..*self
        }
    }
}

/// Effects that draw outside the picture they are put on; they work on the canvas.
fn reaches_out(k: EffectKind) -> bool {
    matches!(k, EffectKind::DropShadow | EffectKind::Outline)
}

impl Renderer {
    /// `memory` bounds the decoded frames that are kept.
    pub fn new(memory: usize, engine: Arc<Engine>) -> Self {
        Self { frames: FramePool::new(8, memory), text: None, engine, depth: 0 }
    }

    /// Never shows proxies, as an export has to.
    pub fn originals_only(mut self) -> Self {
        self.frames.proxies = false;
        self
    }

    pub fn forget_media(&mut self) {
        self.frames.forget_all();
    }

    pub fn engine(&self) -> &Arc<Engine> {
        &self.engine
    }

    pub(crate) fn sprite(&mut self, t: &Title, w: usize, h: usize, scale: f32, at: At) -> Sprite {
        self.text.get_or_insert_default().title(t, w, h, scale, at)
    }

    /// The timeline's finished picture at a frame, on black.
    pub fn render(&mut self, p: &Project, t: &Timeline, frame: i64, w: usize, h: usize) -> Picture {
        let data = self.start(p, t, frame, w, h);
        Picture { w, h, data: self.engine.end(data) }
    }

    /// Begins a picture for the screen; `Engine::end` gives its bytes.
    pub fn start(&mut self, p: &Project, t: &Timeline, frame: i64, w: usize, h: usize) -> Pending {
        if let Some(done) = self.plain(&Scene { p, t, w, h }, frame) {
            return Pending::Ready(done);
        }
        let pic = self.finished(p, t, frame, w, h, true);
        self.engine.begin(&pic, Output::Eight)
    }

    /// The same in full depth. Without `burn` no subtitles are drawn.
    pub fn finished(&mut self, p: &Project, t: &Timeline, frame: i64, w: usize, h: usize, burn: bool) -> Pic {
        let s = Scene { p, t, w, h };
        let base = self.engine.solid(w, h, [0.0, 0.0, 0.0, 1.0]);
        self.whole(&s, frame, base, burn)
    }

    /// All layers with their alpha, for files that keep it.
    pub fn with_alpha(&mut self, p: &Project, t: &Timeline, frame: i64, w: usize, h: usize, burn: bool) -> Pic {
        let s = Scene { p, t, w, h };
        let base = self.engine.solid(w, h, [0.0; 4]);
        self.whole(&s, frame, base, burn)
    }

    fn whole(&mut self, s: &Scene, frame: i64, base: Pic, burn: bool) -> Pic {
        let mut pic = self.layers(s, frame, None, base);
        if let Some(g) = Program::of(&s.t.grade, frame, s.w, s.h) {
            pic = self.engine.grade(pic, &g);
        }
        if burn {
            pic = self.captions(s, frame, pic);
        }
        if s.t.blanking > 0.0 {
            pic = self.engine.blanking(pic, s.t.blanking);
        }
        pic
    }

    /// The quick way for the most common case: one untouched picture that fills the frame.
    fn plain(&mut self, s: &Scene, frame: i64) -> Option<Vec<u8>> {
        let t = s.t;
        if t.blanking > 0.0 || !t.grade.is_neutral() || self.has_captions(t, frame) {
            return None;
        }
        let top = t.video.iter().rev().filter(|t| t.enabled).find_map(|t| track_layer(t, frame))?;
        let Layer::Clip(shot) = top else { return None };
        let c = &shot.clip;
        let ClipKind::Media { media } = c.kind else { return None };
        let item = s.p.media_item(media)?;
        let clean = !item.alpha
            && item.space == 0
            && c.blend == BlendMode::Normal
            && c.fade_at(shot.local as f64 + 0.5) >= 1.0
            && c.params.iter().all(|(id, _)| !matches!(id.info().group, ParamGroup::Transform | ParamGroup::Crop | ParamGroup::Composite))
            && !c.flip_h
            && !c.flip_v
            && c.effects.iter().all(|e| !e.enabled)
            && !c.is_graded()
            && c.comp.is_none()
            && c.stabilize.is_none()
            && c.zoom_move.is_none()
            && c.between == Between::Nearest;
        // Within half a pixel the picture has the frame's shape.
        let fits = (item.width as f64 * s.h as f64 / item.height.max(1) as f64 - s.w as f64).abs() < 0.5;
        if !clean || !fits || s.w > item.width as usize {
            return None;
        }
        let f = self.frames.get(item, c.source_us(shot.local, t.fps), s.w, s.h)?;
        if (f.w, f.h) != (s.w, s.h) {
            return None;
        }
        Some(if f.deep { f.data.chunks_exact(2).map(|b| b[1]).collect() } else { f.data.clone() })
    }

    fn has_captions(&self, t: &Timeline, frame: i64) -> bool {
        t.subtitle.iter().any(|t| t.enabled && t.clip_at(frame).is_some())
    }

    fn captions(&mut self, s: &Scene, frame: i64, mut pic: Pic) -> Pic {
        for t in s.t.subtitle.iter().filter(|t| t.enabled) {
            let Some(c) = t.clip_at(frame).filter(|c| c.enabled) else { continue };
            let ClipKind::Caption(text) = &c.kind else { continue };
            let look = t.style.as_deref().cloned().unwrap_or_else(Title::caption);
            let title = Title { text: text.clone(), ..look };
            let at = At { frame: frame - c.start, length: c.duration };
            let sprite = self.sprite(&title, s.w, s.h, s.scale() as f32, at);
            let place = Placement::full(s.w, s.h).part(sprite.x, sprite.y, sprite.img.w, sprite.img.h);
            pic = self.engine.draw(pic, &Pic::Cpu(sprite.img), &place, 1.0, BlendMode::Normal);
        }
        pic
    }

    /// Draws the picture tracks onto `canvas`; `only` picks a single track, as an angle does.
    pub(crate) fn layers(&mut self, s: &Scene, frame: i64, only: Option<usize>, mut canvas: Pic) -> Pic {
        let tracks = s.t.video.iter().enumerate().filter(|(i, t)| only.map_or(t.enabled, |o| o == *i));
        let layers: Vec<Layer> = tracks.filter_map(|(_, t)| track_layer(t, frame)).collect();
        // Nothing below a picture that covers the frame can be seen.
        let first = layers.iter().rposition(|l| self.covers(s, l)).unwrap_or(0);
        for layer in &layers[first..] {
            canvas = match layer {
                Layer::Clip(shot) => {
                    let level = shot.clip.fade_at(shot.local as f64 + 0.5) as f32;
                    self.shot(s, shot, level, shot.clip.blend, canvas)
                }
                Layer::Transition { kind, progress, from, to, reverse } => {
                    let t = *progress as f32;
                    let adjusts = |x: &Option<Shot>| x.as_ref().is_some_and(|x| x.clip.kind == ClipKind::Adjustment);
                    if adjusts(from) || adjusts(to) {
                        // Those have no picture to move; they fade.
                        for (x, k) in [(from, 1.0 - t), (to, t)] {
                            if let Some(x) = x {
                                canvas = self.shot(s, x, k, x.clip.blend, canvas);
                            }
                        }
                        canvas
                    } else {
                        let mut side = |x: &Option<Shot>| {
                            let clear = self.engine.solid(s.w, s.h, [0.0; 4]);
                            match x {
                                Some(x) => self.shot(s, x, 1.0, BlendMode::Normal, clear),
                                None => clear,
                            }
                        };
                        let (a, b) = (side(from), side(to));
                        let mixed = if *reverse {
                            self.engine.transition(*kind, 1.0 - t, b, a)
                        } else {
                            self.engine.transition(*kind, t, a, b)
                        };
                        let mode = to.as_ref().or(from.as_ref()).map_or(BlendMode::Normal, |x| x.clip.blend);
                        self.engine.layer(canvas, &mixed, 1.0, mode)
                    }
                }
            };
        }
        canvas
    }

    /// Whether a layer hides everything below it for certain.
    fn covers(&self, s: &Scene, l: &Layer) -> bool {
        let Layer::Clip(shot) = l else { return false };
        let c = &shot.clip;
        let solid = match &c.kind {
            ClipKind::Media { media } => s.p.media_item(*media).is_some_and(|m| {
                !m.alpha && (m.width as f64 * s.h as f64 / m.height.max(1) as f64 - s.w as f64).abs() < 0.5
            }),
            ClipKind::Solid(_) | ClipKind::Generator(_) => true,
            _ => false,
        };
        solid
            && c.blend == BlendMode::Normal
            && c.fade_at(shot.local as f64 + 0.5) >= 1.0
            && c.comp.is_none()
            && c.stabilize.is_none()
            && c.effects.iter().all(|e| !e.enabled)
            && c.params.iter().all(|(id, _)| !matches!(id.info().group, ParamGroup::Transform | ParamGroup::Crop | ParamGroup::Composite))
    }

    /// Puts one clip onto the canvas.
    fn shot(&mut self, s: &Scene, shot: &Shot, level: f32, mode: BlendMode, dst: Pic) -> Pic {
        let (clip, local) = (&*shot.clip, shot.local);
        let v = |id| clip.params.at(id, local);
        let opacity = level * v(ParamId::Opacity) as f32 / 100.0;
        if opacity <= 0.0 {
            return dst;
        }
        let engine = self.engine.clone();
        if clip.kind == ClipKind::Adjustment {
            let full = (s.w as f64, s.h as f64);
            let mut top = Source { pic: dst.clone(), size: full, part: None };
            if let Some(c) = &clip.comp {
                top.pic = self.comp(s, clip, c, local, Some(top.pic));
            }
            let mut pic = top.pic;
            for e in clip.effects.iter().filter(|e| e.enabled) {
                pic = engine.effect(pic, e, local, s.t.fps.as_f64(), &mut |_| None);
            }
            pic = self.graded(clip, local, pic);
            return if mode == BlendMode::Normal { engine.lerp(dst, &pic, opacity) } else { engine.layer(dst, &pic, opacity, mode) };
        }
        let inner = clip.effects.iter().any(|e| e.enabled && !reaches_out(e.kind));
        let outer: Vec<&Effect> = clip.effects.iter().filter(|e| e.enabled && reaches_out(e.kind)).collect();
        let Some(mut src) = self.worked(s, clip, local, clip.effects.len(), inner || clip.is_graded()) else { return dst };
        if clip.is_graded() {
            src.pic = self.graded(clip, local, src.pic);
        }
        let place = self.placement(s, clip, local, src.size);
        let place = match src.part {
            Some((x, y)) => place.part(x, y, src.pic.size().0, src.pic.size().1),
            None => place,
        };
        if outer.is_empty() {
            return engine.draw(dst, &src.pic, &place, opacity, mode);
        }
        let clear = engine.solid(s.w, s.h, [0.0; 4]);
        let mut layer = engine.draw(clear, &src.pic, &place, 1.0, BlendMode::Normal);
        for e in outer {
            layer = engine.effect(layer, e, local, s.t.fps.as_f64(), &mut |_| None);
        }
        engine.layer(dst, &layer, opacity, mode)
    }

    fn graded(&mut self, clip: &Clip, local: i64, pic: Pic) -> Pic {
        let (w, h) = pic.size();
        match Program::of(&clip.grade, local, w, h) {
            Some(g) => self.engine.grade(pic, &g),
            None => pic,
        }
    }

    fn placement(&self, s: &Scene, clip: &Clip, local: i64, size: (f64, f64)) -> Placement {
        let v = |id| clip.params.at(id, local);
        let k = s.scale();
        let mut place = Placement {
            size,
            centre: (s.w as f64 / 2.0 + v(ParamId::PosX) * k, s.h as f64 / 2.0 + v(ParamId::PosY) * k),
            zoom: (v(ParamId::ZoomX), v(ParamId::ZoomY)),
            degrees: v(ParamId::Rotation),
            anchor: (v(ParamId::AnchorX) * k, v(ParamId::AnchorY) * k),
            crop: [ParamId::CropL, ParamId::CropR, ParamId::CropT, ParamId::CropB].map(|c| v(c) / 100.0),
            flip: (clip.flip_h, clip.flip_v),
        };
        if let Some(z) = &clip.zoom_move {
            let t = ((local as f64 + 0.5) / clip.duration.max(1) as f64).clamp(0.0, 1.0);
            let t = z.ease.at(t);
            let at = |i: usize| z.from[i] as f64 + (z.to[i] - z.from[i]) as f64 * t;
            let zoom = 1.0 / at(2).max(0.01);
            place = place.after(zoom, 0.0, ((0.5 - at(0)) * size.0 * zoom, (0.5 - at(1)) * size.1 * zoom));
        }
        if let Some(st) = &clip.stabilize {
            let us = clip.source_us(local, s.t.fps);
            let fps = clip.media_id().and_then(|m| s.p.media_item(m)).map_or(s.t.fps, |m| m.fps);
            let (zoom, degrees, x, y) = flow::steady(st, fps, us, size.0 / size.1.max(1.0));
            place = place.after(zoom, degrees, (x * size.1, y * size.1));
        }
        place
    }

    /// The clip's picture with its node graph and the first `upto` effects. When something has
    /// to work on it, the whole picture is made, not only the part that is drawn.
    fn worked(&mut self, s: &Scene, clip: &Clip, local: i64, upto: usize, whole: bool) -> Option<Source> {
        let effects = || clip.effects[..upto].iter().enumerate().filter(|(_, e)| e.enabled && !reaches_out(e.kind));
        let graph = clip.comp.as_ref().filter(|c| !c.is_neutral());
        let whole = whole || graph.is_some() || effects().next().is_some();
        let mut src = match (&clip.kind, graph) {
            (ClipKind::Composition, Some(_)) => {
                Source { pic: self.engine.solid(1, 1, [0.0; 4]), size: (s.w as f64, s.h as f64), part: None }
            }
            _ => self.source(s, clip, local, whole)?,
        };
        if let Some(c) = graph {
            let input = (clip.kind != ClipKind::Composition).then_some(src.pic);
            src.pic = self.comp(s, clip, c, local, input);
        }
        let engine = self.engine.clone();
        for (i, e) in effects() {
            let fps = s.t.fps.as_f64();
            let mut other = |d: i64| self.worked(s, clip, local + d, i, true).map(|o| o.pic);
            src.pic = engine.effect(src.pic, e, local, fps, &mut other);
        }
        Some(src)
    }

    /// The size a picture of `iw` x `ih` is made at, and its size on the canvas.
    fn sizes(s: &Scene, clip: &Clip, iw: f64, ih: f64, enlarge: bool) -> ((usize, usize), (f64, f64)) {
        let fit = (s.w as f64 / iw).min(s.h as f64 / ih);
        // Made at the size it is shown, in steps of two so a zoom keeps its decoder.
        let mut zoom = [ParamId::ZoomX, ParamId::ZoomY]
            .iter()
            .flat_map(|z| {
                let a = clip.params.get(*z);
                a.keys.iter().map(|k| k.value).chain([a.base]).collect::<Vec<_>>()
            })
            .fold(0.0, f64::max);
        if let Some(z) = &clip.zoom_move {
            zoom /= z.from[2].min(z.to[2]).max(0.05) as f64;
        }
        let step = zoom.clamp(0.125, 4.0).log2().ceil().exp2();
        let k = if enlarge { fit * step } else { (fit * step).min(1.0) };
        // A canvas for text or shapes never needs to be larger than twice the frame.
        let k = if enlarge { k.min(fit * 2.0) } else { k };
        (((iw * k).round().max(1.0) as usize, (ih * k).round().max(1.0) as usize), (iw * fit, ih * fit))
    }

    /// The clip's own picture.
    pub(crate) fn source(&mut self, s: &Scene, clip: &Clip, local: i64, whole: bool) -> Option<Source> {
        let full = (s.w as f64, s.h as f64);
        let flat = |e: &Engine, c: Px| {
            // A plain colour needs no pixels unless something draws on it.
            let size = if whole { (s.w, s.h) } else { (2, 2) };
            Some(Source { pic: e.solid(size.0, size.1, c), size: full, part: None })
        };
        match &clip.kind {
            ClipKind::Adjustment | ClipKind::Composition | ClipKind::Caption(_) => None,
            ClipKind::Solid(c) => {
                let c = c.map(|v| v as f32 / 255.0);
                flat(&self.engine, [c[0], c[1], c[2], 1.0])
            }
            ClipKind::Title(title) => {
                let at = At { frame: local, length: clip.duration };
                let sprite = self.sprite(title, s.w, s.h, s.scale() as f32, at);
                Some(if whole {
                    Source { pic: sprite.on_canvas(s.w, s.h).into(), size: full, part: None }
                } else {
                    Source { pic: Pic::Cpu(sprite.img), size: full, part: Some((sprite.x, sprite.y)) }
                })
            }
            ClipKind::Generator(g) => {
                let mut pic = self.engine.generate(g, s.w, s.h, local, s.t.fps.as_f64());
                if g.kind == GeneratorKind::Countdown {
                    let left = g.at(0, local) - (local as f64 / s.t.fps.as_f64()).floor();
                    let b = [4, 5, 6].map(|i| (g.at(i, local) * 255.0) as u8);
                    let t = Title {
                        text: format!("{}", left.max(0.0)),
                        size: s.t.height as f32 * 0.52,
                        bold: true,
                        color: [b[0], b[1], b[2], 255],
                        ..Title::default()
                    };
                    let digit = self.sprite(&t, s.w, s.h, s.scale() as f32, At { frame: 0, length: 1 });
                    let place = Placement::full(s.w, s.h).part(digit.x, digit.y, digit.img.w, digit.img.h);
                    pic = self.engine.draw(pic, &Pic::Cpu(digit.img), &place, 1.0, BlendMode::Normal);
                }
                Some(Source { pic, size: full, part: None })
            }
            ClipKind::Nested { timeline } => {
                let t = s.p.timeline_by_id(*timeline)?;
                if self.depth >= DEEPEST {
                    return flat(&self.engine, OFFLINE);
                }
                let ((w, h), size) = Self::sizes(s, clip, t.width.max(1) as f64, t.height.max(1) as f64, true);
                let frame = t.fps.us_to_frames(clip.source_us(local, s.t.fps) + 50);
                let inner = Scene { p: s.p, t, w, h };
                self.depth += 1;
                let clear = self.engine.solid(w, h, [0.0; 4]);
                let only = clip.angle.filter(|_| t.kind == TimelineKind::Multicam);
                let mut pic = self.layers(&inner, frame, only, clear);
                if let Some(g) = Program::of(&t.grade, frame, w, h) {
                    pic = self.engine.grade(pic, &g);
                }
                self.depth -= 1;
                Some(Source { pic, size, part: None })
            }
            ClipKind::Media { media } => {
                let Some(item) = s.p.media_item(*media) else { return flat(&self.engine, OFFLINE) };
                let ((w, h), size) = Self::sizes(s, clip, item.width.max(1) as f64, item.height.max(1) as f64, false);
                let us = clip.source_us(local, s.t.fps);
                let Some(mut pic) = self.media(item, us, w, h, clip.between) else {
                    return Some(Source { pic: self.engine.solid(w, h, OFFLINE), size, part: None });
                };
                if item.space != 0 {
                    pic = self.engine.colour_space(pic, item.space, 0);
                }
                Some(Source { pic, size, part: None })
            }
        }
    }

    /// A frame of a file; between two frames as `between` says.
    pub(crate) fn media(&mut self, item: &MediaItem, us: i64, w: usize, h: usize, between: Between) -> Option<Pic> {
        let f = self.frames.get(item, us, w, h)?;
        let pic = self.engine.frame(&f);
        if between == Between::Nearest || item.kind == MediaKind::Image {
            return Some(pic);
        }
        let at = us as f64 * item.fps.as_f64() / 1e6;
        let whole = (at + 0.002).floor();
        let part = at - whole;
        if !(0.02..0.98).contains(&part) {
            return Some(pic);
        }
        let next = item.fps.frames_to_us(whole as i64 + 1);
        let Some(g) = self.frames.get(item, next, w, h).filter(|g| (g.w, g.h) == (f.w, f.h)) else { return Some(pic) };
        let other = self.engine.frame(&g);
        Some(match between {
            Between::Flow => flow::between(&self.engine.cpu(&pic), &self.engine.cpu(&other), part as f32).into(),
            _ => self.engine.lerp(pic, &other, part as f32),
        })
    }

    /// The picture a clip's grade or effect works on, for eyedroppers and trackers.
    pub fn ungraded(&mut self, p: &Project, t: &Timeline, clip: &Clip, local: i64, h: usize) -> Option<Arc<Image>> {
        let w = (t.width as usize * h / t.height.max(1) as usize).max(1);
        let src = self.worked(&Scene { p, t, w, h }, clip, local, clip.effects.len(), true)?;
        Some(self.engine.cpu(&src.pic))
    }

    /// The key a grade node makes, as a grey picture.
    pub fn node_key(&mut self, p: &Project, t: &Timeline, clip: &Clip, local: i64, node: usize, h: usize) -> Option<Picture> {
        let img = self.ungraded(p, t, clip, local, h)?;
        let n = clip.grade.nodes.get(node)?;
        // What the nodes before it make of the picture.
        let mut before = clip.grade.clone();
        let stage = clip.grade.stages().into_iter().find(|s| s.contains(&node))?;
        before.nodes.truncate(stage[0]);
        let mut i = (*img).clone();
        if let Some(g) = Program::of(&before, local, i.w, i.h) {
            crate::grade::apply(&mut i, &g);
        }
        let node = crate::grade::Node::of(n, local, i.w, i.h);
        let mut key = if node.has_key() { node.key(&i) } else { Image::new(i.w, i.h, [1.0; 4]) };
        key.map(|_, _, p| [p[3], p[3], p[3], 1.0]);
        Some(key.to_picture())
    }

    pub(crate) fn comp(&mut self, _s: &Scene, _clip: &Clip, _c: &Comp, _local: i64, input: Option<Pic>) -> Pic {
        input.unwrap_or_else(|| self.engine.solid(1, 1, [0.0; 4]))
    }
}
