// SPDX-License-Identifier: GPL-3.0-or-later
//! The node graphs of the Compositing page: works out what a node gives at a frame, be it a
//! picture, a mask or a scene in space.
//!
//! Every picture in a graph has the size of the clip's own. Masks are pictures too, with their
//! level in all four channels. Results are kept between frames under a key made of everything
//! they depend on, so what does not change is made once.

use crate::effects::{self, hash, noise};
use crate::engine::{Engine, Pic};
use crate::grade::{self, Program};
use crate::image::*;
use crate::renderer::{Renderer, Scene};
use crate::space::{self, Frame3, How, Light, Look, Mesh, World};
use crate::text::At;
use rayon::prelude::*;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::Arc;
use yc_core::comp::{Comp, CompNode, NodeKind, Port, Stroke, StrokeKind};
use yc_core::expr::Formula;
use yc_core::*;

/// Names a formula of the Custom Tool may use.
pub const NAMES: &[&str] =
    &["r1", "g1", "b1", "a1", "r2", "g2", "b2", "a2", "x", "y", "w", "h", "n1", "n2", "n3", "n4", "time", "frame"];
/// Those that can be asked for at another place.
pub const PLACES: &[&str] = &["r1", "g1", "b1", "a1", "r2", "g2", "b2", "a2"];

#[derive(Clone)]
enum Made {
    Pic(Pic),
    World(Arc<World>),
}

/// Results that may be of use again.
pub(crate) struct Kept {
    all: HashMap<u64, (Made, usize, u64)>,
    held: usize,
    clock: u64,
    most: usize,
}

impl Kept {
    /// `most` is the memory it may take.
    pub fn new(most: usize) -> Self {
        Self { all: HashMap::new(), held: 0, clock: 0, most }
    }

    fn get(&mut self, key: u64) -> Option<Made> {
        self.clock += 1;
        let hit = self.all.get_mut(&key)?;
        hit.2 = self.clock;
        Some(hit.0.clone())
    }

    fn put(&mut self, key: u64, made: &Made) {
        let size = match made {
            Made::Pic(p) => p.size().0 * p.size().1 * 16,
            Made::World(w) => w.meshes.iter().map(|m| m.triangles.len() * 96 + 256).sum::<usize>() + 256,
        };
        self.clock += 1;
        self.held += size;
        if let Some(old) = self.all.insert(key, (made.clone(), size, self.clock)) {
            self.held -= old.1;
        }
        while self.held > self.most && self.all.len() > 1 {
            let oldest = *self.all.iter().min_by_key(|e| e.1 .2).unwrap().0;
            self.held -= self.all.remove(&oldest).unwrap().1;
        }
    }

    pub fn clear(&mut self) {
        *self = Self::new(self.most);
    }
}

/// One evaluation of a graph.
struct Graph<'a> {
    s: Scene<'a>,
    clip: &'a Clip,
    comp: &'a Comp,
    now: i64,
    /// The clip's picture at `now`.
    input: Option<Pic>,
    w: usize,
    h: usize,
    memo: HashMap<(Id, i64), Made>,
    keys: HashMap<(Id, i64), Option<u64>>,
    whole: Option<u64>,
}

impl Graph<'_> {
    /// Stands for everything in the graph, for results that look at more than one moment.
    fn whole(&mut self) -> u64 {
        let comp = self.comp;
        *self.whole.get_or_insert_with(|| {
            let mut h = DefaultHasher::new();
            serde_json::to_string(comp).unwrap_or_default().hash(&mut h);
            h.finish()
        })
    }
}

/// An own copy to work on.
fn own(e: &Engine, p: &Pic) -> Image {
    (*e.cpu(p)).clone()
}

fn json(h: &mut impl Hasher, v: &impl serde::Serialize) {
    serde_json::to_string(v).unwrap_or_default().hash(h);
}

/// Effects whose picture depends on the time and not only on their values.
fn moves(k: EffectKind) -> bool {
    use EffectKind::*;
    matches!(k, FilmGrain | Vhs | Glitch | FilmDamage | Wave | Ripple | CameraShake | Echo | FrameBlend | Stutter | Strobe | OldTv)
}

/// How a node is looked at.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Looking {
    /// Of scenes.
    pub orbit: space::Orbit,
    /// Only the alpha, as grey.
    pub alpha: bool,
}

/// The size of the picture as numbers.
struct Look2 {
    w: f32,
    h: f32,
    /// Pixels per pixel of a 1080-line picture.
    px: f32,
}

impl Renderer {
    /// What a clip's graph makes of its picture.
    pub(crate) fn comp(&mut self, s: &Scene, clip: &Clip, c: &Comp, local: i64, input: Option<Pic>) -> Pic {
        let mut g = self.graph(s, clip, c, local, input);
        match c.output().and_then(|o| o.inputs[0]) {
            Some(id) => self.node_pic(&mut g, id, local),
            None => self.engine.solid(g.w, g.h, [0.0; 4]),
        }
    }

    fn graph<'a>(&self, s: &Scene<'a>, clip: &'a Clip, comp: &'a Comp, now: i64, input: Option<Pic>) -> Graph<'a> {
        let (w, h) = input.as_ref().map_or((s.w, s.h), |p| p.size());
        Graph { s: *s, clip, comp, now, input, w, h, memo: HashMap::new(), keys: HashMap::new(), whole: None }
    }

    /// A graph set up as for the picture of a clip, for viewers and trackers.
    fn opened<'a>(&mut self, p: &'a Project, t: &'a Timeline, clip: &'a Clip, comp: &'a Comp, local: i64, h: usize) -> Graph<'a> {
        let w = (t.width as usize * h / t.height.max(1) as usize).max(1);
        let s = Scene { p, t, w, h };
        let input = self.source(&s, clip, local, true).map(|s| s.pic);
        self.graph(&s, clip, comp, local, input)
    }

    /// What one node gives, for the viewers. Masks come as they are; `None` for scenes and
    /// nodes that give nothing.
    pub fn node_image(&mut self, p: &Project, t: &Timeline, clip: &Clip, local: i64, node: Id, h: usize) -> Option<Arc<Image>> {
        let comp = clip.comp.as_deref()?;
        let mut g = self.opened(p, t, clip, comp, local, h);
        let n = comp.node(node)?;
        let id = if n.kind == NodeKind::MediaOut { n.inputs[0]? } else { node };
        if !matches!(comp.node(id)?.kind.output(), Port::Image | Port::Mask) {
            return None;
        }
        let pic = self.node_pic(&mut g, id, local);
        Some(self.engine.cpu(&pic))
    }

    /// A node's result as it is shown on the Compositing page: pictures on a checkerboard, masks
    /// in grey, scenes from a camera of their own above a net on the ground.
    #[allow(clippy::too_many_arguments)]
    pub fn node_view(&mut self, p: &Project, t: &Timeline, clip: &Clip, local: i64, node: Id, h: usize, how: &Looking) -> Option<Picture> {
        let kind = clip.comp.as_deref()?.node(node)?.kind;
        if kind.output() == Port::Scene {
            let mut world = (*self.node_world(p, t, clip, local, node, h)?).clone();
            world.camera = Some((how.orbit.camera(), space::Orbit::ANGLE));
            world.meshes.push(space::ground());
            let w = (t.width as usize * h / t.height.max(1) as usize).max(1);
            let back = How { fine: 2, background: [0.085, 0.088, 0.1, 1.0], wires: false, fog: 0.0 };
            return Some(space::render(&world, w, h, &back).to_picture());
        }
        let mut i = (*self.node_image(p, t, clip, local, node, h)?).clone();
        let grey = how.alpha || kind.output() == Port::Mask;
        i.map(|x, y, p| {
            if grey {
                return [p[3], p[3], p[3], 1.0];
            }
            let c = if (x / 12 + y / 12) % 2 == 0 { 0.16 } else { 0.21 };
            over([c, c, c, 1.0], p, BlendMode::Normal)
        });
        Some(i.to_picture())
    }

    /// The scene a node of the 3D group gives, for the viewers.
    pub fn node_world(&mut self, p: &Project, t: &Timeline, clip: &Clip, local: i64, node: Id, h: usize) -> Option<Arc<World>> {
        let comp = clip.comp.as_deref()?;
        let mut g = self.opened(p, t, clip, comp, local, h);
        self.node_scene(&mut g, node, local)
    }

    fn node_pic(&mut self, g: &mut Graph, id: Id, frame: i64) -> Pic {
        match self.made(g, id, frame) {
            Some(Made::Pic(p)) => p,
            _ => self.engine.solid(g.w, g.h, [0.0; 4]),
        }
    }

    fn node_scene(&mut self, g: &mut Graph, id: Id, frame: i64) -> Option<Arc<World>> {
        match self.made(g, id, frame)? {
            Made::World(w) => Some(w),
            _ => None,
        }
    }

    /// What is wired to an input.
    fn wire(&mut self, g: &mut Graph, n: &CompNode, input: usize, frame: i64) -> Option<Pic> {
        let id = n.inputs.get(input).copied().flatten()?;
        match self.made(g, id, frame)? {
            Made::Pic(p) => Some(p),
            _ => None,
        }
    }

    fn made(&mut self, g: &mut Graph, id: Id, frame: i64) -> Option<Made> {
        if let Some(m) = g.memo.get(&(id, frame)) {
            return Some(m.clone());
        }
        let n = g.comp.node(id)?;
        let key = self.key(g, id, frame);
        let old = key.and_then(|k| self.kept.get(k));
        let made = match old {
            Some(m) => m,
            None => {
                let m = match n.kind.output() {
                    Port::None => return None,
                    Port::Scene => Made::World(Arc::new(self.scene(g, n, frame))),
                    _ => {
                        let p = self.picture(g, n, frame);
                        // Whatever a node does, the next one gets the size it counts on.
                        Made::Pic(if p.size() == (g.w, g.h) { p } else { own(&self.engine, &p).resized(g.w, g.h).into() })
                    }
                };
                if let Some(k) = key.filter(|_| n.kind != NodeKind::MediaIn) {
                    self.kept.put(k, &m);
                }
                m
            }
        };
        g.memo.insert((id, frame), made.clone());
        Some(made)
    }

    /// Stands for everything the result of a node depends on; `None` when that is not known.
    fn key(&mut self, g: &mut Graph, id: Id, frame: i64) -> Option<u64> {
        if let Some(k) = g.keys.get(&(id, frame)) {
            return *k;
        }
        let key = self.find_key(g, id, frame);
        g.keys.insert((id, frame), key);
        key
    }

    fn find_key(&mut self, g: &mut Graph, id: Id, frame: i64) -> Option<u64> {
        let n = g.comp.node(id)?;
        let mut h = DefaultHasher::new();
        (g.w, g.h, g.s.t.height, n.enabled).hash(&mut h);
        std::mem::discriminant(&n.kind).hash(&mut h);
        if let NodeKind::Fx(k) = n.kind {
            k.hash(&mut h);
        }
        let mut from = frame;
        match n.kind {
            NodeKind::MediaIn => {
                self.source_key(g, frame + n.at(0, frame).round() as i64, &mut h)?;
                return Some(h.finish());
            }
            NodeKind::TimeShift | NodeKind::TimeStretch if n.enabled => from = other_time(n, frame),
            _ => (0..n.kind.params().len()).for_each(|i| n.at(i, frame).to_bits().hash(&mut h)),
        }
        let fps = g.s.t.fps;
        (fps.num, fps.den).hash(&mut h);
        if let Some(t) = &n.title {
            json(&mut h, t);
            if t.motion != TitleMotion::None {
                (frame, g.clip.duration).hash(&mut h);
            }
        }
        if let Some(p) = &n.path {
            for p in p.at(frame) {
                [p.x, p.y, p.before.0, p.before.1, p.after.0, p.after.1].map(f32::to_bits).hash(&mut h);
            }
        }
        if let Some(c) = &n.curves {
            json(&mut h, c);
        }
        if let Some(m) = n.media {
            let i = g.s.p.media_item(m)?;
            (&i.path, i.space).hash(&mut h);
        }
        for s in n.strokes.iter().filter(|s| shows(s, frame)) {
            for p in &s.points {
                (p.0.to_bits(), p.1.to_bits()).hash(&mut h);
            }
            [s.size, s.soft, s.offset.0, s.offset.1].map(f32::to_bits).hash(&mut h);
            (s.color.map(f32::to_bits), s.kind as u8).hash(&mut h);
        }
        let many = match n.kind {
            NodeKind::Fx(k) => moves(k),
            NodeKind::Transform => n.get("Motion Blur", frame) > 0.5,
            NodeKind::Particles | NodeKind::MatchMove => true,
            NodeKind::Clouds | NodeKind::Clip | NodeKind::Expression => {
                frame.hash(&mut h);
                false
            }
            _ => false,
        };
        if many {
            (frame, g.whole()).hash(&mut h);
        }
        for i in &n.inputs {
            match i {
                Some(i) => self.key(g, *i, from)?.hash(&mut h),
                None => 0u64.hash(&mut h),
            }
        }
        Some(h.finish())
    }

    /// The clip's own picture at a frame of it.
    fn source_key(&self, g: &Graph, local: i64, h: &mut impl Hasher) -> Option<()> {
        let c = g.clip;
        match &c.kind {
            ClipKind::Media { media } => {
                let i = g.s.p.media_item(*media)?;
                (&i.path, i.space, c.source_us(local, g.s.t.fps), c.between as u8).hash(h);
            }
            ClipKind::Title(_) | ClipKind::Solid(_) | ClipKind::Generator(_) => {
                json(h, &c.kind);
                (local, c.duration).hash(h);
            }
            // What lies below or inside may change without this clip knowing.
            _ => return None,
        }
        Some(())
    }

    // ---- pictures and masks ---------------------------------------------------------------

    fn picture(&mut self, g: &mut Graph, n: &CompNode, frame: i64) -> Pic {
        let e = self.engine.clone();
        let (w, h) = (g.w, g.h);
        let clear = || e.solid(w, h, [0.0; 4]);
        if !n.enabled {
            // Through, by the first input that carries a picture.
            return self.wire(g, n, 0, frame).unwrap_or_else(clear);
        }
        let l = Look2 { w: w as f32, h: h as f32, px: h as f32 / 1080.0 };
        let v = |i: usize| n.at(i, frame);
        let f = |i: usize| n.at(i, frame) as f32;
        let on = |i: usize| n.at(i, frame) > 0.5;
        let fps = g.s.t.fps.as_f64();
        match n.kind {
            NodeKind::MediaIn => {
                let at = frame + v(0).round() as i64;
                if at == g.now || g.clip.kind == ClipKind::Adjustment {
                    return g.input.clone().unwrap_or_else(clear);
                }
                let (s, clip) = (g.s, g.clip);
                self.source(&s, clip, at, true).map_or_else(clear, |s| s.pic)
            }
            NodeKind::Clip => self.file(g, n, frame).unwrap_or_else(clear),
            NodeKind::Background => background(&e, n, frame, &l),
            NodeKind::Clouds if !on(10) => {
                let values = n.values[..10].to_vec();
                e.generate(&Generator { kind: GeneratorKind::Clouds, values }, w, h, frame, fps)
            }
            NodeKind::Clouds => {
                let time = frame as f32 / fps.max(1.0) as f32;
                let mut i = effects::cloud_picture(w, h, [f(0), f(1), f(2)], time * f(3), [0.0; 4], [1.0; 4]);
                let (a, b) = ([f(4), f(5), f(6)], [f(7), f(8), f(9)]);
                i.map(|_, _, p| {
                    let k = p[3];
                    [lerp(a[0], b[0], k) * k, lerp(a[1], b[1], k) * k, lerp(a[2], b[2], k) * k, k]
                });
                i.into()
            }
            NodeKind::Text => {
                let Some(title) = n.title.as_deref() else { return clear() };
                let on = v(0);
                let (title, at) = if on < 1.0 {
                    let t = Title { motion: TitleMotion::WriteOn, motion_frames: 1000, ..title.clone() };
                    (t, At { frame: (on.max(0.0) * 1000.0) as i64 - 1, length: 1 << 30 })
                } else {
                    (title.clone(), At { frame, length: g.clip.duration })
                };
                let scale = h as f32 / g.s.t.height.max(1) as f32;
                self.sprite(&title, w, h, scale, at).on_canvas(w, h).into()
            }
            NodeKind::Particles => {
                let sprite = self.wire(g, n, 0, frame).map(|p| e.cpu(&p));
                particles(n, frame, fps, &l, sprite.as_deref()).into()
            }
            NodeKind::Merge => {
                let below = self.wire(g, n, 0, frame).unwrap_or_else(clear);
                let Some(top) = self.wire(g, n, 1, frame) else { return below };
                let done = merge(&e, &below, &top, n, frame, &l);
                self.masked(g, n, 2, frame, below, done)
            }
            NodeKind::Dissolve => {
                let a = self.wire(g, n, 0, frame).unwrap_or_else(clear);
                let b = self.wire(g, n, 1, frame).unwrap_or_else(clear);
                let done = e.lerp(a.clone(), &b, f(0));
                self.masked(g, n, 2, frame, a, done)
            }
            NodeKind::Channels => {
                let a = self.wire(g, n, 0, frame).unwrap_or_else(clear);
                let b = self.wire(g, n, 1, frame).unwrap_or_else(clear);
                let (a, b) = (e.cpu(&a), e.cpu(&b));
                let from: [usize; 4] = std::array::from_fn(|i| v(i).round().clamp(0.0, 9.0) as usize);
                Image::from_fn(w, h, |x, y| {
                    let (p, q) = (a.at(x, y), b.at(x, y));
                    let (c, d) = (straight(p), straight(q));
                    let all = [c[0], c[1], c[2], p[3], d[0], d[1], d[2], q[3], 0.0, 1.0];
                    let k = all[from[3]].clamp(0.0, 1.0);
                    [all[from[0]] * k, all[from[1]] * k, all[from[2]] * k, k]
                })
                .into()
            }
            NodeKind::Matte => {
                let Some(p) = self.wire(g, n, 0, frame) else { return clear() };
                let garbage = self.wire(g, n, 1, frame).map(|m| e.cpu(&m));
                let solid = self.wire(g, n, 2, frame).map(|m| e.cpu(&m));
                matte(own(&e, &p), n, frame, &l, garbage.as_deref(), solid.as_deref()).into()
            }
            NodeKind::Transform => {
                let Some(p) = self.wire(g, n, 0, frame) else { return clear() };
                let done = transform(&e, &p, n, frame, &l);
                self.masked(g, n, 1, frame, p, done)
            }
            NodeKind::Crop => {
                let Some(p) = self.wire(g, n, 0, frame) else { return clear() };
                let (x0, x1) = (f(0) * l.w, l.w - f(1) * l.w);
                let (y0, y1) = (f(2) * l.h, l.h - f(3) * l.h);
                if (x0, y0, x1, y1) == (0.0, 0.0, l.w, l.h) {
                    return p;
                }
                let soft = f(4) * l.h;
                let mut i = own(&e, &p);
                i.map(|x, y, p| {
                    let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
                    let k = |d: f32| if soft > 0.5 { smooth(0.0, soft, d) } else { (d + 0.5).clamp(0.0, 1.0) };
                    // An edge that is not cut stays as it is.
                    let side = |d: f32, cut: bool| if cut { k(d) } else { 1.0 };
                    let k = side(x - x0, x0 > 0.0) * side(x1 - x, x1 < l.w) * side(y - y0, y0 > 0.0) * side(y1 - y, y1 < l.h);
                    p.map(|v| v * k)
                });
                i.into()
            }
            NodeKind::MatchMove => {
                let below = self.wire(g, n, 0, frame).unwrap_or_else(clear);
                let Some(track) = &n.track else { return below };
                let hold = v(0) > 0.5;
                let step = smoothed(track, frame, n.get("Smooth", frame).round() as i64);
                let scale = if n.get("Follow Size", frame) > 0.5 { step.scale.max(1e-3) as f64 } else { 1.0 };
                let angle = if n.get("Follow Angle", frame) > 0.5 { step.angle as f64 } else { 0.0 };
                let k = h as f64;
                let anchor = (track.origin.0 as f64 * k, track.origin.1 as f64 * k);
                let shift = (step.x as f64 * k, step.y as f64 * k);
                let full = Placement::full(w, h);
                if hold {
                    // Moved back by what was found: turned and scaled about where the point is now.
                    let place = Placement {
                        anchor: (anchor.0 + shift.0, anchor.1 + shift.1),
                        centre: (full.centre.0 - shift.0, full.centre.1 - shift.1),
                        zoom: (1.0 / scale, 1.0 / scale),
                        degrees: -angle,
                        ..full
                    };
                    return e.draw(clear(), &below, &place, 1.0, BlendMode::Normal);
                }
                let Some(top) = self.wire(g, n, 1, frame) else { return below };
                let place = Placement {
                    anchor,
                    centre: (full.centre.0 + shift.0, full.centre.1 + shift.1),
                    zoom: (scale, scale),
                    degrees: angle,
                    ..full
                };
                e.draw(below, &top, &place, 1.0, BlendMode::Normal)
            }
            NodeKind::CornerPin => {
                let Some(p) = self.wire(g, n, 0, frame) else { return clear() };
                e.corner_pin(&p, [0, 2, 4, 6].map(|i| (f(i), f(i + 1))))
            }
            NodeKind::TimeShift | NodeKind::TimeStretch => self.wire(g, n, 0, other_time(n, frame)).unwrap_or_else(clear),
            NodeKind::Corrector | NodeKind::Brightness | NodeKind::Curves => {
                let Some(p) = self.wire(g, n, 0, frame) else { return clear() };
                let done = colour(&e, &p, n, frame);
                self.masked(g, n, 1, frame, p, done)
            }
            NodeKind::Premultiply => {
                let Some(p) = self.wire(g, n, 0, frame) else { return clear() };
                let divide = on(0);
                let mut i = own(&e, &p);
                i.map(|_, _, p| {
                    let k = if !divide { p[3] } else if p[3] > 1e-5 { 1.0 / p[3] } else { 0.0 };
                    [p[0] * k, p[1] * k, p[2] * k, p[3]]
                });
                i.into()
            }
            NodeKind::Ellipse | NodeKind::Rectangle => {
                let before = self.wire(g, n, 0, frame);
                plain_shape(&e, n, frame, (w, h), before.as_ref())
            }
            NodeKind::Polygon => {
                let before = self.wire(g, n, 0, frame).map(|m| e.cpu(&m));
                joined(drawn_shape(n, frame, w, h), before.as_deref(), &Joining::of(n, frame, before.is_some())).into()
            }
            NodeKind::Wand => {
                let Some(p) = self.wire(g, n, 0, frame) else { return clear() };
                wand(&e.cpu(&p), n, frame, &l).into()
            }
            NodeKind::LumaMask => {
                let Some(p) = self.wire(g, n, 0, frame) else { return clear() };
                let p = e.cpu(&p);
                let (what, low, high, invert) = (v(0).round() as i64, f(1), f(2), on(3));
                Image::from_fn(w, h, |x, y| {
                    let p = p.at(x, y);
                    let c = straight(p);
                    let k = match what {
                        0 => luma(c) * p[3],
                        1..=3 => c[what as usize - 1] * p[3],
                        4 => p[3],
                        _ => {
                            let (hi, lo) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
                            (hi - lo) / hi.max(1e-4) * p[3]
                        }
                    };
                    let k = ((k - low) / (high - low).max(1e-4)).clamp(0.0, 1.0);
                    [if invert { 1.0 - k } else { k }; 4]
                })
                .into()
            }
            NodeKind::Render3D => {
                let Some(world) = n.inputs[0].and_then(|i| self.node_scene(g, i, frame)) else { return clear() };
                let k = f(4);
                let how = How {
                    fine: 2 + v(0).round().clamp(0.0, 2.0) as usize,
                    background: [f(1) * k, f(2) * k, f(3) * k, k],
                    wires: on(5),
                    fog: f(6),
                };
                space::render(&world, w, h, &how).into()
            }
            NodeKind::Switch => {
                let i = (v(0).round() as usize).clamp(1, 4) - 1;
                self.wire(g, n, i, frame).unwrap_or_else(clear)
            }
            NodeKind::Router => self.wire(g, n, 0, frame).unwrap_or_else(clear),
            NodeKind::Expression => {
                let a = self.wire(g, n, 0, frame).unwrap_or_else(clear);
                let b = self.wire(g, n, 1, frame).unwrap_or_else(clear);
                let text = n.title.as_ref().map_or("", |t| &t.text);
                match formulas(text) {
                    Ok(all) => custom(&e.cpu(&a), &e.cpu(&b), &all, [0, 1, 2, 3].map(f), frame, fps).into(),
                    Err(_) => a,
                }
            }
            NodeKind::Paint => {
                let below = self.wire(g, n, 0, frame).unwrap_or_else(clear);
                let list: Vec<&Stroke> = n.strokes.iter().filter(|s| shows(s, frame)).collect();
                if list.is_empty() {
                    return below;
                }
                let mut i = own(&e, &below);
                list.iter().for_each(|s| stroke(&mut i, s));
                e.lerp(below, &i.into(), f(0))
            }
            NodeKind::Fx(kind) => {
                let Some(p) = self.wire(g, n, 0, frame) else { return clear() };
                let fx = Effect { kind, enabled: true, values: n.values.clone() };
                let done = e.effect(p.clone(), &fx, frame, fps, &mut |d| self.wire(g, n, 0, frame + d));
                self.masked(g, n, 1, frame, p, done)
            }
            _ => clear(),
        }
    }

    /// Keeps a change to where the mask in an input is.
    fn masked(&mut self, g: &mut Graph, n: &CompNode, input: usize, frame: i64, before: Pic, after: Pic) -> Pic {
        match self.wire(g, n, input, frame) {
            Some(m) => self.engine.through(before, &after, &m),
            None => after,
        }
    }

    /// A file of the media pool, fitted into the picture.
    fn file(&mut self, g: &Graph, n: &CompNode, frame: i64) -> Option<Pic> {
        let item = g.s.p.media_item(n.media?)?;
        let v = |i: usize| n.at(i, frame);
        let fps = g.s.t.fps;
        let mut us = ((v(0) + frame as f64 * v(1)) * 1e6 / fps.as_f64()).round() as i64;
        if item.kind == MediaKind::Image {
            us = 0;
        } else {
            let len = item.duration_us.max(1);
            if v(2) > 0.5 {
                us = us.rem_euclid(len);
            } else if !(0..len).contains(&us) {
                return None;
            }
        }
        let (iw, ih) = (item.width.max(1) as f64, item.height.max(1) as f64);
        let fit = (g.w as f64 / iw).min(g.h as f64 / ih);
        let size = (iw * fit, ih * fit);
        let made = fit.min(1.0);
        let (mw, mh) = ((iw * made).round().max(1.0) as usize, (ih * made).round().max(1.0) as usize);
        let mut pic = self.media(item, us, mw, mh, Between::Nearest)?;
        if item.space != 0 {
            pic = self.engine.colour_space(pic, item.space, 0);
        }
        if pic.size() == (g.w, g.h) {
            return Some(pic);
        }
        let clear = self.engine.solid(g.w, g.h, [0.0; 4]);
        Some(self.engine.draw(clear, &pic, &Placement { size, ..Placement::full(g.w, g.h) }, 1.0, BlendMode::Normal))
    }

    // ---- scenes ---------------------------------------------------------------------------

    fn scene(&mut self, g: &mut Graph, n: &CompNode, frame: i64) -> World {
        let mut world = World::default();
        let v = |s: &str| n.get(s, frame) as f32;
        let color = |s: &str, k: f32| {
            let i = n.index_of(s).unwrap_or(0);
            [0, 1, 2].map(|c| n.at(i + c, frame) as f32 * k)
        };
        let place = place_of(n, frame);
        // Scenes that come in.
        if n.kind != NodeKind::Repeat3D {
            for (i, input) in n.kind.inputs().iter().enumerate().filter(|i| i.1 .1 == Port::Scene) {
                debug_assert!(input.1 == Port::Scene);
                if let Some(w) = n.inputs[i].and_then(|i| self.node_scene(g, i, frame)) {
                    world.join((*w).clone());
                }
            }
        }
        if !n.enabled {
            return world;
        }
        match n.kind {
            NodeKind::Shape3D | NodeKind::Picture3D => {
                let e = self.engine.clone();
                let picture = self.wire(g, n, 0, frame).map(|p| e.cpu(&p));
                let plane = n.kind == NodeKind::Picture3D;
                if plane && picture.is_none() {
                    return world;
                }
                let look = Look {
                    color: if picture.is_some() { [1.0; 3] } else { color("Color", 1.0) },
                    opacity: v("Opacity"),
                    shine: if plane { 0.0 } else { v("Shine") },
                    sharp: if plane { 1.0 } else { v("Shine Size") },
                    lit: v("Lit") > 0.5,
                    picture,
                };
                let triangles = if plane {
                    space::solid(0, g.w as f32 / g.h as f32, 1.0, 1.0)
                } else {
                    space::solid(v("Shape").round() as usize, v("Width"), v("Height"), v("Depth"))
                };
                world.meshes.push(Mesh { triangles: Arc::new(triangles), look, place });
            }
            NodeKind::Text3D => {
                let Some(t) = &n.title else { return world };
                let glyphs = self.text.get_or_insert_default().outlines(t);
                let parts = space::letters(&glyphs, v("Depth"));
                // One em is a bit less than half the height of the picture at the camera's target.
                let at = Frame3 { axes: place.axes.map(|a| a.map(|v| v * 0.4)), ..place };
                for (triangles, c) in parts.into_iter().zip(["Color", "Side Color"]) {
                    let look = Look {
                        color: color(c, 1.0),
                        opacity: 1.0,
                        shine: v("Shine"),
                        sharp: v("Shine Size"),
                        lit: v("Lit") > 0.5,
                        picture: None,
                    };
                    world.meshes.push(Mesh { triangles: Arc::new(triangles), look, place: at });
                }
            }
            NodeKind::Merge3D => world = world.moved(&place),
            NodeKind::Repeat3D => {
                let Some(w) = n.inputs[0].and_then(|i| self.node_scene(g, i, frame)) else { return world };
                let step = Frame3::new([v("Step X"), v("Step Y"), v("Step Z")], [v("Turn X"), v("Turn Y"), v("Turn Z")], v("Size per Copy"));
                world.lights = w.lights.clone();
                world.camera = w.camera;
                let mut at = Frame3::default();
                for _ in 0..v("Copies").round().max(1.0) as usize {
                    world.meshes.extend(w.meshes.iter().map(|m| Mesh { place: m.place.within(&at), ..m.clone() }));
                    at = step.within(&at);
                }
            }
            NodeKind::Camera3D => world.camera = Some((place, v("Angle of View"))),
            NodeKind::PointLight => world.lights.push(Light::Point {
                at: [v("X"), v("Y"), v("Z")],
                color: color("Color", v("Intensity")),
                fall: v("Fall-off"),
            }),
            NodeKind::SunLight => {
                let f = Frame3::new([0.0; 3], [v("Rotate X"), v("Rotate Y"), 0.0], 1.0);
                world.lights.push(Light::Sun { from: f.axes[2], color: color("Color", v("Intensity")) });
            }
            NodeKind::AmbientLight => world.lights.push(Light::Ambient { color: color("Color", v("Intensity")) }),
            _ => {}
        }
        world
    }
}

/// Where a node of the 3D group puts its things, by its own values.
pub fn place_of(n: &CompNode, frame: i64) -> Frame3 {
    let v = |s: &str| n.get(s, frame) as f32;
    let at = [v("X"), v("Y"), v("Z")];
    if n.kind == NodeKind::Camera3D && v("Look at Target") > 0.5 {
        let roll = Frame3::new([0.0; 3], [0.0, 0.0, v("Rotate Z")], 1.0);
        return roll.within(&Frame3::look(at, [v("Target X"), v("Target Y"), v("Target Z")]));
    }
    let size = if n.index_of("Size").is_some() { v("Size") } else { 1.0 };
    Frame3::new(at, [v("Rotate X"), v("Rotate Y"), v("Rotate Z")], size)
}

fn other_time(n: &CompNode, frame: i64) -> i64 {
    match n.kind {
        NodeKind::TimeShift => ((frame as f64 - n.at(1, frame)) * n.at(0, frame)).round() as i64,
        NodeKind::TimeStretch => n.at(0, frame).round() as i64,
        _ => frame,
    }
}

fn shows(s: &Stroke, frame: i64) -> bool {
    s.frames.is_none_or(|(a, b)| (a..=b).contains(&frame))
}

/// The four formulas of a Custom Tool, one per line.
pub fn formulas(text: &str) -> Result<[Formula; 4], (usize, String)> {
    let lines: Vec<&str> = text.lines().collect();
    let one = |i: usize| {
        let t = lines.get(i).map(|l| l.trim()).filter(|l| !l.is_empty()).unwrap_or(PLACES[i]);
        Formula::parse(t, NAMES, PLACES).map_err(|e| (i, e))
    };
    Ok([one(0)?, one(1)?, one(2)?, one(3)?])
}

fn background(e: &Engine, n: &CompNode, frame: i64, l: &Look2) -> Pic {
    let f = |i: usize| n.at(i, frame) as f32;
    let (w, h) = (l.w as usize, l.h as usize);
    let tone = |i: usize| {
        let a = f(i + 3);
        [f(i) * a, f(i + 1) * a, f(i + 2) * a, a]
    };
    let (a, b) = (tone(1), tone(5));
    let kind = f(0).round() as i32;
    if kind == 0 {
        return e.solid(w, h, a);
    }
    if a[3] >= 1.0 && b[3] >= 1.0 {
        // The generator does the same on the graphics card.
        let v = |i: usize| Anim::new(n.at(i, frame));
        let values = vec![Anim::new(kind as f64 - 1.0), v(9), v(1), v(2), v(3), v(5), v(6), v(7), Anim::new(0.0)];
        return e.generate(&Generator { kind: GeneratorKind::Gradient, values }, w, h, frame, 25.0);
    }
    let (s, c) = f(9).to_radians().sin_cos();
    let half = (l.w * c).abs() / 2.0 + (l.h * s).abs() / 2.0;
    Image::from_fn(w, h, |x, y| {
        let (x, y) = (x as f32 + 0.5 - l.w / 2.0, y as f32 + 0.5 - l.h / 2.0);
        let t = if kind > 1 { x.hypot(y) / l.w.hypot(l.h) * 2.0 } else { (x * c + y * s) / half / 2.0 + 0.5 };
        mix_px(a, b, t.clamp(0.0, 1.0))
    })
    .into()
}

fn merge(e: &Engine, below: &Pic, top: &Pic, n: &CompNode, frame: i64, l: &Look2) -> Pic {
    let v = |i: usize| n.at(i, frame);
    let mode = BlendMode::ALL[(v(0).round() as usize).min(BlendMode::ALL.len() - 1)];
    let opacity = v(2) as f32;
    let place = Placement {
        centre: (v(3) * l.w as f64, v(4) * l.h as f64),
        zoom: (v(5), v(5)),
        degrees: v(6),
        ..Placement::full(l.w as usize, l.h as usize)
    };
    let how = v(1).round() as i32;
    if how == 0 {
        return e.draw(below.clone(), top, &place, opacity, mode);
    }
    let clear = e.solid(l.w as usize, l.h as usize, [0.0; 4]);
    let top = e.draw(clear, top, &place, opacity, BlendMode::Normal);
    e.node("operate", &[below, &top], &[how as f32], below.size(), |i| {
        let (mut d, top) = ((*i[0]).clone(), &i[1]);
        let w = d.w;
        d.map(|x, y, d| {
            let s = top.px[y * w + x];
            let (keep_s, keep_d) = match how {
                1 => (d[3], 0.0),
                2 => (1.0 - d[3], 0.0),
                3 => (d[3], 1.0 - s[3]),
                _ => (1.0 - d[3], 1.0 - s[3]),
            };
            std::array::from_fn(|i| s[i] * keep_s + d[i] * keep_d)
        });
        d
    })
}

fn transform(e: &Engine, p: &Pic, n: &CompNode, frame: i64, l: &Look2) -> Pic {
    let get = |name: &str| n.index_of(name).unwrap();
    let on = |name: &str| n.get(name, frame) > 0.5;
    let (w, h) = (l.w as usize, l.h as usize);
    let edges = n.get("Edges", frame).round() as i32;
    let flip = (on("Flip Horizontally"), on("Flip Vertically"));
    // Center x and y, size, aspect, angle, pivot x and y.
    let list = [get("Center"), get("Center") + 1, get("Size"), get("Aspect"), get("Angle"), get("Pivot"), get("Pivot") + 1];
    let at = |f: f64| list.map(|i| n.values.get(i).map_or(0.0, |a| a.at_f(f)));
    let place = |v: [f64; 7]| Placement {
        centre: (v[0] * l.w as f64, v[1] * l.h as f64),
        zoom: (v[2] * v[3], v[2]),
        degrees: v[4],
        anchor: ((v[5] - 0.5) * l.w as f64, (v[6] - 0.5) * l.h as f64),
        flip,
        ..Placement::full(w, h)
    };
    let one = |v: [f64; 7]| -> Pic {
        let q = place(v);
        if edges == 0 {
            return e.draw(e.solid(w, h, [0.0; 4]), p, &q, 1.0, BlendMode::Normal);
        }
        if q.zoom.0 <= 1e-6 || q.zoom.1 <= 1e-6 {
            return e.solid(w, h, [0.0; 4]);
        }
        let beyond = [Beyond::Clear, Beyond::Repeat, Beyond::Mirror, Beyond::Stretch][edges.clamp(0, 3) as usize];
        let (s, c) = q.degrees.to_radians().sin_cos();
        let pivot = (q.centre.0 + q.anchor.0, q.centre.1 + q.anchor.1);
        let back = |x: f32, y: f32| {
            let (x, y) = (x as f64 - pivot.0, y as f64 - pivot.1);
            let mut u = (x * c + y * s) / q.zoom.0 + q.anchor.0;
            let mut v = (-x * s + y * c) / q.zoom.1 + q.anchor.1;
            if flip.0 {
                u = -u;
            }
            if flip.1 {
                v = -v;
            }
            ((u + l.w as f64 / 2.0) as f32, (v + l.h as f64 / 2.0) as f32)
        };
        let src = e.cpu(p);
        // Smaller than half its size: averaged first, or it would flicker.
        let small = q.zoom.0.min(q.zoom.1);
        let level = if small < 0.5 { (1.0 / small).log2().floor().min(6.0) as u32 } else { 0 };
        let k = 1 << level;
        let src = if level > 0 { Arc::new(src.resized((w / k).max(1), (h / k).max(1))) } else { src };
        let (kx, ky) = (src.w as f32 / l.w, src.h as f32 / l.h);
        Image::from_fn(w, h, |x, y| {
            let (u, v) = back(x as f32 + 0.5, y as f32 + 0.5);
            src.sample(u * kx, v * ky, beyond)
        })
        .into()
    };
    let now = at(frame as f64);
    if on("Motion Blur") {
        let open = n.get("Shutter", frame) / 360.0;
        let count = n.get("Samples", frame).round().clamp(2.0, 64.0) as usize;
        let moment = |i: usize| at(frame as f64 + open * ((i as f64 + 0.5) / count as f64 - 0.5));
        if (0..count).any(|i| moment(i) != now) {
            let mut sum = one(moment(0));
            for i in 1..count {
                sum = e.lerp(sum, &one(moment(i)), 1.0 / (i as f32 + 1.0));
            }
            return sum;
        }
    }
    if edges == 0 && now == [0.5, 0.5, 1.0, 1.0, 0.0, now[5], now[6]] && flip == (false, false) {
        return p.clone();
    }
    one(now)
}

fn colour(e: &Engine, p: &Pic, n: &CompNode, frame: i64) -> Pic {
    let f = |i: usize| n.at(i, frame) as f32;
    let (w, h) = p.size();
    if n.kind == NodeKind::Curves {
        let node = GradeNode { curves: n.curves.as_deref().cloned().unwrap_or_default(), ..GradeNode::new(1) };
        let grade = Grade { nodes: vec![node] };
        return match Program::of(&grade, frame, w, h) {
            Some(g) => {
                let done = e.grade(p.clone(), &g);
                e.lerp(p.clone(), &done, f(0))
            }
            None => p.clone(),
        };
    }
    if n.kind == NodeKind::Brightness {
        let (light, contrast, gamma, alpha) = (f(0), f(1), 1.0 / f(2).max(0.01), f(3));
        return e.node("light", &[p], &[light, contrast, gamma, alpha], (w, h), |i| {
            let mut i = (*i[0]).clone();
            i.map(|_, _, p| {
                let c = straight(p).map(|v| ((v - 0.5) * contrast + 0.5 + light).max(0.0).powf(gamma));
                let a = p[3] * alpha;
                [c[0] * a, c[1] * a, c[2] * a, a]
            });
            i
        });
    }
    let (gain, lift, gamma, contrast, sat) = (f(0), f(1), 1.0 / f(2).max(0.01), f(3), f(4));
    let (s, c) = f(5).to_radians().sin_cos();
    let (tint, much) = ([f(6), f(7), f(8)], f(9));
    // Turned about the grey line, keeping the luma of a colour.
    let k = 1.0 / 3f32;
    let r = k.sqrt() * s;
    let turn = [
        [c + (1.0 - c) * k, (1.0 - c) * k - r, (1.0 - c) * k + r],
        [(1.0 - c) * k + r, c + (1.0 - c) * k, (1.0 - c) * k - r],
        [(1.0 - c) * k - r, (1.0 - c) * k + r, c + (1.0 - c) * k],
    ];
    let tint = tint.map(|t| lerp(1.0, t, much));
    let mut params = vec![gain, lift, gamma, contrast, sat];
    params.extend(turn.iter().flatten().chain(&tint));
    e.node("correct", &[p], &params, (w, h), |i| {
        let mut i = (*i[0]).clone();
        i.map_color(|c| {
            let mut c = c.map(|v| {
                let v = (v * gain + lift * (1.0 - v)).max(0.0);
                (v.powf(gamma) - 0.5) * contrast + 0.5
            });
            c = std::array::from_fn(|i| turn[i][0] * c[0] + turn[i][1] * c[1] + turn[i][2] * c[2]);
            let y = luma(c);
            std::array::from_fn(|i| (y + (c[i] - y) * sat) * tint[i])
        });
        i
    })
}

fn matte(mut i: Image, n: &CompNode, frame: i64, l: &Look2, garbage: Option<&Image>, solid: Option<&Image>) -> Image {
    let f = |i: usize| n.at(i, frame) as f32;
    let (low, high, gamma) = (f(0), f(1), 1.0 / f(4).max(0.01));
    let (invert, show) = (f(5) > 0.5, f(6) > 0.5);
    let w = i.w;
    let mut a = Image::from_fn(i.w, i.h, |x, y| {
        let a = ((i.at(x, y)[3] - low) / (high - low).max(1e-4)).clamp(0.0, 1.0).powf(gamma);
        [if invert { 1.0 - a } else { a }; 4]
    });
    effects::spread_alpha(&mut a, f(2) * l.px);
    let soft = f(3) * l.px;
    if soft > 0.05 {
        let mut b = Image::from_fn(a.w, a.h, |x, y| [a.at(x, y)[3]; 4]);
        blur(&mut b, soft as f64 / 2.0);
        a = b;
    }
    i.map(|x, y, p| {
        let at = y * w + x;
        let mut k = a.px[at][3];
        if let Some(g) = garbage {
            k *= 1.0 - g.px[at][3].clamp(0.0, 1.0);
        }
        if let Some(s) = solid {
            k = k.max(s.px[at][3].min(1.0));
        }
        if show {
            return [k, k, k, 1.0];
        }
        let c = straight(p);
        [c[0] * k, c[1] * k, c[2] * k, k]
    });
    i
}

/// How a mask meets the one that comes in.
struct Joining {
    level: f32,
    invert: bool,
    /// 0 add, 1 subtract, 2 intersect, 3 replace, -1 there is none.
    how: i32,
}

impl Joining {
    fn of(n: &CompNode, frame: i64, before: bool) -> Self {
        Self {
            level: n.get("Level", frame) as f32,
            invert: n.get("Invert", frame) > 0.5,
            how: if before { n.get("Combine", frame).round() as i32 } else { -1 },
        }
    }
}

/// A mask drawn with points.
fn drawn_shape(n: &CompNode, frame: i64, w: usize, h: usize) -> Image {
    let f = |s: &str| n.get(s, frame) as f32;
    let (wf, hf) = (w as f32, h as f32);
    let centre = (f("Center") * wf, n.at(1, frame) as f32 * hf);
    let (s, c) = f("Angle").to_radians().sin_cos();
    let size = f("Size");
    let points = n.path.as_ref().map(|p| p.at(frame)).unwrap_or_default();
    let line: Vec<_> = AnimPath::outline(&points, hf * size.max(0.05))
        .into_iter()
        .map(|(x, y)| {
            let (x, y) = (x * size * hf, y * size * hf);
            (centre.0 + x * c - y * s, centre.1 + x * s + y * c)
        })
        .collect();
    let mut i = grade::fill(&line, w, h);
    effects::spread_alpha(&mut i, f("Border") * hf);
    i.map(|_, _, p| [p[3]; 4]);
    let soft = f("Soft Edge") * hf;
    if soft > 0.1 {
        blur(&mut i, soft as f64 / 3.0);
    }
    i
}

/// An ellipse or a rectangle, joined to the mask before it.
fn plain_shape(e: &Engine, n: &CompNode, frame: i64, (w, h): (usize, usize), before: Option<&Pic>) -> Pic {
    let f = |s: &str| n.get(s, frame) as f32;
    let (wf, hf) = (w as f32, h as f32);
    let centre = (f("Center") * wf, n.at(1, frame) as f32 * hf);
    let soft = f("Soft Edge") * hf;
    let (s, c) = f("Angle").to_radians().sin_cos();
    let half = ((f("Width") * hf / 2.0).max(1e-3), (f("Height") * hf / 2.0).max(1e-3));
    let ellipse = n.kind == NodeKind::Ellipse;
    let round = if ellipse { 0.0 } else { f("Corner Radius") * half.0.min(half.1) };
    let j = Joining::of(n, frame, before.is_some());
    let params = [centre.0, centre.1, half.0, half.1, s, c, soft, round, j.level, j.invert as u8 as f32, j.how as f32, ellipse as u8 as f32];
    let inputs: Vec<&Pic> = before.into_iter().collect();
    e.node("shape", &inputs, &params, (w, h), |i| {
        let own = Image::from_fn(w, h, |x, y| {
            let (dx, dy) = (x as f32 + 0.5 - centre.0, y as f32 + 0.5 - centre.1);
            let (u, v) = (dx * c + dy * s, -dx * s + dy * c);
            let d = if ellipse {
                let k0 = (u / half.0).hypot(v / half.1);
                let k1 = (u / (half.0 * half.0)).hypot(v / (half.1 * half.1));
                if k1 < 1e-9 { -half.0.min(half.1) } else { k0 * (k0 - 1.0) / k1 }
            } else {
                let (qx, qy) = (u.abs() - half.0 + round, v.abs() - half.1 + round);
                qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - round
            };
            [if soft > 1.0 { smooth(0.0, 1.0, 0.5 - d / soft) } else { (0.5 - d).clamp(0.0, 1.0) }; 4]
        });
        joined(own, i.first().map(|b| &**b), &j)
    })
}

fn joined(mut own: Image, before: Option<&Image>, j: &Joining) -> Image {
    let w = own.w;
    own.map(|x, y, p| {
        let k = if j.invert { 1.0 - p[3] } else { p[3] } * j.level;
        let Some(b) = before else { return [k; 4] };
        let b = b.px[y * w + x][3].clamp(0.0, 1.0);
        [match j.how {
            0 => b + k - b * k,
            1 => b * (1.0 - k),
            2 => b * k,
            _ => k,
        }; 4]
    });
    own
}

fn wand(p: &Image, n: &CompNode, frame: i64, l: &Look2) -> Image {
    let f = |i: usize| n.at(i, frame) as f32;
    let at = ((f(0) * l.w) as i64, (f(1) * l.h) as i64);
    if !(0..p.w as i64).contains(&at.0) || !(0..p.h as i64).contains(&at.1) {
        return Image::new(p.w, p.h, [0.0; 4]);
    }
    let mut want = [0.0f32; 3];
    for y in -1..=1 {
        for x in -1..=1 {
            let c = straight(p.near(at.0 + x, at.1 + y));
            (0..3).for_each(|i| want[i] += c[i] / 9.0);
        }
    }
    let (range, soft) = (f(2), f(3));
    let mut out = Image::from_fn(p.w, p.h, |x, y| {
        let c = straight(p.at(x, y));
        let d = (0..3).map(|i| (c[i] - want[i]).abs()).fold(0.0, f32::max);
        let k = if soft > 1e-4 { 1.0 - smooth(range, range + soft, d) } else { (d <= range) as u8 as f32 };
        [k; 4]
    });
    if f(4) > 0.5 {
        // Only what hangs together with the picked place.
        let mut found = vec![false; p.w * p.h];
        let mut todo = vec![(at.0 as usize, at.1 as usize)];
        while let Some((x, y)) = todo.pop() {
            let row = y * p.w;
            if found[row + x] || out.px[row + x][3] <= 0.0 {
                continue;
            }
            let (mut a, mut b) = (x, x);
            while a > 0 && !found[row + a - 1] && out.px[row + a - 1][3] > 0.0 {
                a -= 1;
            }
            while b + 1 < p.w && !found[row + b + 1] && out.px[row + b + 1][3] > 0.0 {
                b += 1;
            }
            found[row + a..=row + b].fill(true);
            for ny in [y.wrapping_sub(1), y + 1].into_iter().filter(|y| *y < p.h) {
                let row = ny * p.w;
                let mut open = false;
                for x in a..=b {
                    let free = !found[row + x] && out.px[row + x][3] > 0.0;
                    if free && !open {
                        todo.push((x, ny));
                    }
                    open = free;
                }
            }
        }
        let w = p.w;
        out.map(|x, y, p| if found[y * w + x] { p } else { [0.0; 4] });
    }
    let edge = f(5) * l.h;
    if edge > 0.1 {
        blur(&mut out, edge as f64 / 3.0);
    }
    if f(6) > 0.5 {
        out.map(|_, _, p| p.map(|v| 1.0 - v));
    }
    out
}

fn custom(a: &Image, b: &Image, all: &[Formula; 4], n: [f32; 4], frame: i64, fps: f64) -> Image {
    let (wf, hf) = (a.w as f32, a.h as f32);
    let time = (frame as f64 / fps.max(1.0)) as f32;
    let pixel = |c: u8, x: f32, y: f32| {
        let p = if c < 4 { a } else { b }.sample(x * wf, y * hf, Beyond::Clear);
        let c = c as usize % 4;
        if c == 3 { p[3] } else { straight(p)[c] }
    };
    Image::from_fn(a.w, a.h, |x, y| {
        let (p, q) = (a.at(x, y), b.at(x, y));
        let (c, d) = (straight(p), straight(q));
        let v = [
            c[0], c[1], c[2], p[3], d[0], d[1], d[2], q[3],
            (x as f32 + 0.5) / wf, (y as f32 + 0.5) / hf, wf, hf, n[0], n[1], n[2], n[3], time, frame as f32,
        ];
        let o: [f32; 4] = std::array::from_fn(|i| all[i].run(&v, &pixel));
        let k = o[3].clamp(0.0, 1.0);
        [o[0] * k, o[1] * k, o[2] * k, k]
    })
}

/// Draws one brush stroke.
fn stroke(img: &mut Image, s: &Stroke) {
    let (wf, hf) = (img.w as f32, img.h as f32);
    let points: Vec<(f32, f32)> = s.points.iter().map(|p| (p.0 * hf + wf / 2.0, p.1 * hf + hf / 2.0)).collect();
    if points.is_empty() {
        return;
    }
    let r = (s.size * hf / 2.0).max(0.5);
    // From full to nothing between these distances.
    let (inner, outer) = (r * (1.0 - s.soft.clamp(0.0, 1.0)) - 0.5, r + 0.5);
    let pairs: Vec<_> = if points.len() == 1 { vec![(points[0], points[0])] } else { points.windows(2).map(|p| (p[0], p[1])).collect() };
    let from = (s.kind == StrokeKind::Clone).then(|| img.clone());
    let off = (s.offset.0 * hf, s.offset.1 * hf);
    let w = img.w;
    img.px.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        let y = y as f32 + 0.5;
        let near: Vec<_> = pairs.iter().filter(|(a, b)| a.1.min(b.1) - outer <= y && a.1.max(b.1) + outer >= y).collect();
        if near.is_empty() {
            return;
        }
        let x0 = near.iter().map(|(a, b)| a.0.min(b.0)).fold(f32::MAX, f32::min) - outer;
        let x1 = near.iter().map(|(a, b)| a.0.max(b.0)).fold(f32::MIN, f32::max) + outer;
        let (x0, x1) = (x0.max(0.0) as usize, (x1.max(0.0).ceil() as usize).min(w));
        for (x, p) in row.iter_mut().enumerate().take(x1).skip(x0) {
            let px = x as f32 + 0.5;
            let mut d = f32::MAX;
            for (a, b) in &near {
                let (vx, vy) = (b.0 - a.0, b.1 - a.1);
                let len = vx * vx + vy * vy;
                let t = if len > 0.0 { (((px - a.0) * vx + (y - a.1) * vy) / len).clamp(0.0, 1.0) } else { 0.0 };
                d = d.min((px - a.0 - vx * t).powi(2) + (y - a.1 - vy * t).powi(2));
            }
            let k = 1.0 - smooth(inner, outer, d.sqrt());
            if k <= 0.0 {
                continue;
            }
            let k = k * s.color[3];
            *p = match s.kind {
                StrokeKind::Paint => over(*p, [s.color[0] * k, s.color[1] * k, s.color[2] * k, k], BlendMode::Normal),
                StrokeKind::Erase => p.map(|v| v * (1.0 - k)),
                StrokeKind::Clone => mix_px(*p, from.as_ref().unwrap().sample(px + off.0, y + off.1, Beyond::Clear), k),
            };
        }
    });
}

/// A track with its small shakes evened out.
fn smoothed(m: &yc_core::path::Motion, frame: i64, by: i64) -> yc_core::path::Step {
    if by <= 0 {
        return m.at(frame);
    }
    let mut sum = yc_core::path::Step { x: 0.0, y: 0.0, scale: 0.0, angle: 0.0 };
    let mut total = 0.0;
    for d in -by * 2..=by * 2 {
        let k = (-(d as f32 / by as f32).powi(2)).exp();
        let s = m.at(frame + d);
        (sum.x, sum.y) = (sum.x + s.x * k, sum.y + s.y * k);
        (sum.scale, sum.angle) = (sum.scale + s.scale * k, sum.angle + s.angle * k);
        total += k;
    }
    yc_core::path::Step { x: sum.x / total, y: sum.y / total, scale: sum.scale / total, angle: sum.angle / total }
}

/// One particle at a moment.
struct Dot {
    x: f32,
    y: f32,
    half: f32,
    sin_cos: (f32, f32),
    color: Px,
}

/// Particles are born at the same moments and fly the same way however a frame is reached: each
/// one's place follows from its birth alone.
fn particles(n: &CompNode, frame: i64, fps: f64, l: &Look2, sprite: Option<&Image>) -> Image {
    let at = |s: &str| n.index_of(s).unwrap();
    let list = [
        "Per Second", "Lifetime", "Emitter", "Emitter Width", "Emitter Height", "Direction", "Spread", "Speed", "Speed Variation", "Gravity",
        "Turbulence", "Drag", "Size", "Size at End", "Spin", "Color", "End Color", "Fade In", "Fade Out",
    ]
    .map(at);
    let [rate, life, emitter, wide, high, dir, spread, speed, vary, gravity, turb, drag, size, grow, spin, color, last, fade_in, fade_out] = list;
    let seed = n.get("Seed", frame).round() as i64 * 7919;
    let shape = n.get("Shape", frame).round() as i32;
    let add = n.get("Blend", frame) < 0.5;
    let longest = {
        let a = &n.values[life];
        a.keys.iter().map(|k| k.value).chain([a.base]).fold(0.0, f64::max)
    };
    let first = frame - (longest * fps).ceil() as i64;
    // How many were born before a frame.
    let steady = !n.values[rate].is_animated();
    let mut born = if steady {
        n.at(rate, 0) / fps * first.max(0) as f64
    } else {
        (0..first.max(0)).map(|f| n.at(rate, f) / fps).sum()
    };
    let mut dots = Vec::new();
    for b in first.max(0)..=frame {
        let next = born + n.at(rate, b) / fps;
        let (from, to) = (born.floor() as i64, next.floor() as i64);
        born = next;
        let v = |i: usize| n.at(i, b) as f32;
        for k in from..to {
            let r = |c: i64| hash(k, c, seed);
            // Born somewhere within the frame.
            let age = ((frame - b) as f64 / fps) as f32 + r(0) / fps as f32;
            let part = age / v(life).max(0.01);
            if part >= 1.0 {
                continue;
            }
            let turn = (v(dir) + v(spread) * (r(1) - 0.5)).to_radians();
            let fast = v(speed) * (1.0 + v(vary) * (r(2) * 2.0 - 1.0));
            let (vx, vy, g, d) = (fast * turn.cos(), fast * turn.sin(), v(gravity), v(drag));
            // Way under gravity and drag, in picture heights.
            let (mut x, mut y) = if d < 1e-3 {
                (vx * age, vy * age + g * age * age / 2.0)
            } else {
                let k = (1.0 - (-d * age).exp()) / d;
                (vx * k, (vy - g / d) * k + g / d * age)
            };
            if v(turb) > 0.0 {
                let z = k as f32 * 0.37 + seed as f32 * 0.01;
                let much = v(turb) * age.min(2.0) * 0.7;
                x += (noise(age * 1.3, z, 3.7) - 0.5) * much;
                y += (noise(z, age * 1.3, 9.1) - 0.5) * much;
            }
            let (a, z) = (v(fade_in), v(fade_out));
            let mut alpha = 1.0f32;
            if a > 0.0 {
                alpha = alpha.min(part / a);
            }
            if z > 0.0 {
                alpha = alpha.min((1.0 - part) / z);
            }
            let c: [f32; 3] = std::array::from_fn(|i| lerp(v(color + i), v(last + i), part));
            let spin = (v(spin) * age + if v(spin) != 0.0 { r(5) * 360.0 } else { 0.0 }).to_radians();
            // A streak points the way it flies.
            let spin = if shape == 4 { (vy * (-d * age).exp() + g * age).atan2(vx * (-d * age).exp()) } else { spin };
            dots.push(Dot {
                x: v(emitter) * l.w + (x + (r(3) - 0.5) * v(wide)) * l.h,
                y: v(emitter + 1) * l.h + (y + (r(4) - 0.5) * v(high)) * l.h,
                half: v(size) * l.px / 2.0 * lerp(1.0, v(grow), part),
                sin_cos: spin.sin_cos(),
                color: [c[0], c[1], c[2], alpha.clamp(0.0, 1.0)],
            });
        }
    }
    let (w, h) = (l.w as usize, l.h as usize);
    let mut img = Image::new(w, h, [0.0; 4]);
    let aspect = sprite.map_or(1.0, |s| s.w as f32 / s.h as f32);
    const BAND: usize = 24;
    img.px.par_chunks_mut(w * BAND).enumerate().for_each(|(i, rows)| {
        let (y0, y1) = ((i * BAND) as f32, (i * BAND + rows.len() / w) as f32);
        for d in &dots {
            let reach = d.half.max(0.5) * if shape == 5 { aspect.max(1.0) * 1.42 } else if shape == 4 { 3.0 } else { 1.42 } + 1.0;
            if d.half <= 0.0 || d.color[3] <= 0.0 || d.y + reach < y0 || d.y - reach > y1 || d.x + reach < 0.0 || d.x - reach > l.w {
                continue;
            }
            for y in ((d.y - reach).max(y0) as usize)..((d.y + reach).ceil().clamp(y0, y1) as usize) {
                for x in ((d.x - reach).max(0.0) as usize)..((d.x + reach).ceil().clamp(0.0, l.w) as usize) {
                    let (dx, dy) = (x as f32 + 0.5 - d.x, y as f32 + 0.5 - d.y);
                    let (u, v) = (dx * d.sin_cos.1 + dy * d.sin_cos.0, -dx * d.sin_cos.0 + dy * d.sin_cos.1);
                    let r = u.hypot(v);
                    let edge = |inside: f32| (inside + 0.5).clamp(0.0, 1.0);
                    let mut c = d.color;
                    let k = match shape {
                        0 => (1.0 - r / d.half.max(0.7)).max(0.0).powi(2) * 1.3,
                        1 => edge(d.half - r),
                        2 => edge(d.half - u.abs().max(v.abs())),
                        3 => {
                            // Five points.
                            let a = v.atan2(u).rem_euclid(std::f32::consts::TAU / 5.0) - std::f32::consts::PI / 5.0;
                            let k = a.abs() / (std::f32::consts::PI / 5.0);
                            edge(d.half * lerp(0.42, 1.0, k * k) - r)
                        }
                        4 => (1.0 - v.abs() / (d.half * 0.35).max(0.7)).max(0.0) * (1.0 - u.abs() / (d.half * 2.5).max(0.7)).max(0.0),
                        _ => {
                            let Some(s) = sprite else { continue };
                            let q = s.sample((u / d.half / aspect / 2.0 + 0.5) * s.w as f32, (v / d.half / 2.0 + 0.5) * s.h as f32, Beyond::Clear);
                            let t = straight(q);
                            c = [c[0] * t[0], c[1] * t[1], c[2] * t[2], c[3]];
                            q[3]
                        }
                    };
                    let k = k.min(1.0) * c[3];
                    if k <= 0.0 {
                        continue;
                    }
                    let p = &mut rows[(y - i * BAND) * w + x];
                    let s = [c[0] * k, c[1] * k, c[2] * k, k];
                    *p = if add { [p[0] + s[0], p[1] + s[1], p[2] + s[2], p[3] + s[3] * (1.0 - p[3])] } else { over(*p, s, BlendMode::Normal) };
                }
            }
        }
    });
    img
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: usize = 160;
    const H: usize = 90;

    /// A clip with a graph on a small timeline.
    struct Bench {
        p: Project,
        r: Renderer,
    }

    impl Bench {
        fn new() -> Self {
            let mut p = Project::new("p");
            let t = &mut p.timelines[0];
            (t.width, t.height) = (W as u32, H as u32);
            Self { p, r: Renderer::new(1 << 24, Arc::new(Engine::processor())) }
        }

        fn run(&mut self, kind: ClipKind, c: &Comp, frame: i64) -> Image {
            let clip = Clip { comp: Some(Arc::new(c.clone())), ..Clip::new(kind, "c", 0, 100) };
            let t = self.p.timelines[0].clone();
            let s = Scene { p: &self.p, t: &t, w: W, h: H };
            let input = self.r.source(&s, &clip, frame, true).map(|s| s.pic);
            let pic = self.r.comp(&s, &clip, c, frame, input);
            (*self.r.engine.cpu(&pic)).clone()
        }

        /// A graph on a plain grey clip.
        fn grey(&mut self, c: &Comp, frame: i64) -> Image {
            self.run(ClipKind::Solid([128, 128, 128]), c, frame)
        }
    }

    fn set(c: &mut Comp, id: Id, label: &str, v: f64) {
        let n = c.node_mut(id).unwrap();
        let i = n.index_of(label).unwrap_or_else(|| panic!("{label}"));
        n.values[i].base = v;
    }

    fn close(a: Px, b: Px) {
        assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 0.01), "{a:?} {b:?}");
    }

    #[test]
    fn a_neutral_graph_changes_nothing() {
        let mut b = Bench::new();
        let i = b.grey(&Comp::for_clip(true), 3);
        close(i.at(80, 45), [0.502, 0.502, 0.502, 1.0]);
        // Without anything at the output there is nothing.
        let mut c = Comp::for_clip(true);
        let out = c.output().unwrap().id;
        c.node_mut(out).unwrap().inputs[0] = None;
        assert_eq!(b.grey(&c, 0).at(3, 3), [0.0; 4]);
    }

    #[test]
    fn merges_place_mask_and_join() {
        let mut b = Bench::new();
        let mut c = Comp::for_clip(true);
        let first = c.nodes[0].id;
        let red = c.add_after(first, NodeKind::Background);
        set(&mut c, red, "Color", 1.0);
        let m = c.output().unwrap().inputs[0].unwrap();
        set(&mut c, m, "Size", 0.5);
        set(&mut c, m, "Center", 0.25);
        let i = b.grey(&c, 0);
        close(i.at(40, 45), [1.0, 0.0, 0.0, 1.0]);
        close(i.at(120, 45), [0.502, 0.502, 0.502, 1.0]);
        // Half as opaque, only in a circle.
        set(&mut c, m, "Opacity", 0.5);
        let round = c.add(NodeKind::Ellipse, 0.0, 0.0);
        set(&mut c, round, "Center", 0.25);
        set(&mut c, round, "Width", 0.2);
        set(&mut c, round, "Height", 0.2);
        c.connect(round, m, 2).unwrap();
        let i = b.grey(&c, 0);
        close(i.at(40, 45), [0.75, 0.25, 0.25, 1.0]);
        close(i.at(56, 45), [0.502, 0.502, 0.502, 1.0]);
        // Held out by the picture below, nothing is left of the red.
        c.node_mut(m).unwrap().inputs[2] = None;
        set(&mut c, m, "Operator", 2.0);
        assert!(b.grey(&c, 0).at(40, 45)[3] < 0.001);
        set(&mut c, m, "Operator", 3.0);
        close(b.grey(&c, 0).at(40, 45), [0.75, 0.25, 0.25, 1.0]);
    }

    #[test]
    fn masks_combine_in_a_chain() {
        let mut b = Bench::new();
        let mut c = Comp::for_clip(true);
        let first = c.nodes[0].id;
        let fx = c.add_after(first, NodeKind::Fx(EffectKind::Invert));
        let a = c.add(NodeKind::Rectangle, 0.0, 0.0);
        set(&mut c, a, "Width", 4.0);
        set(&mut c, a, "Height", 4.0);
        let e = c.add(NodeKind::Ellipse, 0.0, 0.0);
        set(&mut c, e, "Combine", 1.0);
        c.connect(a, e, 0).unwrap();
        c.connect(e, fx, 1).unwrap();
        let bright = c.add(NodeKind::Brightness, 0.0, 0.0);
        assert!(c.insert_into(bright, fx, 0));
        set(&mut c, bright, "Brightness", 0.3);
        let i = b.grey(&c, 0);
        // Inverted everywhere but in the hole.
        close(i.at(2, 2), [0.198, 0.198, 0.198, 1.0]);
        close(i.at(80, 45), [0.802, 0.802, 0.802, 1.0]);
        // A disabled node lets the picture through.
        c.node_mut(fx).unwrap().enabled = false;
        close(b.grey(&c, 0).at(2, 2), [0.802, 0.802, 0.802, 1.0]);
    }

    #[test]
    fn transforms_turn_about_their_pivot_and_blur_in_motion() {
        let mut b = Bench::new();
        let mut c = Comp::for_clip(true);
        let first = c.nodes[0].id;
        let t = c.add_after(first, NodeKind::Transform);
        set(&mut c, t, "Size", 0.5);
        set(&mut c, t, "Pivot", 0.0);
        let py = c.node(t).unwrap().index_of("Pivot").unwrap() + 1;
        c.node_mut(t).unwrap().values[py].base = 0.0;
        let i = b.grey(&c, 0);
        assert!(i.at(10, 10)[3] > 0.99 && i.at(78, 43)[3] > 0.99 && i.at(84, 40)[3] < 0.01 && i.at(40, 48)[3] < 0.01);
        // Repeated, it fills everything.
        set(&mut c, t, "Edges", 1.0);
        assert!(b.grey(&c, 0).px.iter().all(|p| p[3] > 0.99));
        set(&mut c, t, "Edges", 0.0);
        // Moving fast, its edge gets soft.
        set(&mut c, t, "Motion Blur", 1.0);
        set(&mut c, t, "Shutter", 360.0);
        let n = c.node_mut(t).unwrap();
        (n.values[0].keys) = vec![Key { frame: 0, value: 0.5, interp: Interp::Linear }, Key { frame: 10, value: 1.5, interp: Interp::Linear }];
        let i = b.grey(&c, 5);
        let soft = (0..W).filter(|x| (0.1..0.9).contains(&i.at(*x, 20)[3])).count();
        assert!(soft > 8, "{soft}");
    }

    #[test]
    fn nodes_can_look_at_other_times() {
        let mut b = Bench::new();
        let mut c = Comp::for_clip(true);
        let first = c.nodes[0].id;
        let fade = c.add_after(first, NodeKind::Brightness);
        let i = c.node(fade).unwrap().index_of("Alpha").unwrap();
        c.node_mut(fade).unwrap().values[i].keys =
            vec![Key { frame: 0, value: 0.0, interp: Interp::Linear }, Key { frame: 100, value: 1.0, interp: Interp::Linear }];
        assert!((b.grey(&c, 50).at(1, 1)[3] - 0.5).abs() < 0.01);
        let t = c.add_after(fade, NodeKind::TimeShift);
        set(&mut c, t, "Delay", 10.0);
        set(&mut c, t, "Speed", 0.5);
        assert!((b.grey(&c, 50).at(1, 1)[3] - 0.2).abs() < 0.01);
        // Changing a key elsewhere is seen, although results are kept.
        c.node_mut(fade).unwrap().values[i].keys[1].value = 0.5;
        assert!((b.grey(&c, 50).at(1, 1)[3] - 0.1).abs() < 0.01);
    }

    #[test]
    fn formulas_paint_and_channels() {
        let mut b = Bench::new();
        let mut c = Comp::for_clip(true);
        let first = c.nodes[0].id;
        let e = c.add_after(first, NodeKind::Expression);
        c.node_mut(e).unwrap().title.as_mut().unwrap().text = "x\nr1 * n1\ny > 0.5 ? 1 : 0\n1".into();
        set(&mut c, e, "n1", 2.0);
        let i = b.grey(&c, 0);
        close(i.at(80, 10), [0.503, 1.004, 0.0, 1.0]);
        close(i.at(0, 80), [0.003, 1.004, 1.0, 1.0]);
        assert_eq!(formulas("x\ny +").unwrap_err().0, 1);
        // The Channels node takes green for red, and the paint covers a line.
        let ch = c.add_after(e, NodeKind::Channels);
        set(&mut c, ch, "Red", 1.0);
        set(&mut c, ch, "Green", 8.0);
        close(b.grey(&c, 0).at(80, 10), [1.004, 0.0, 0.0, 1.0]);
        let p = c.add_after(ch, NodeKind::Paint);
        c.node_mut(p).unwrap().strokes.push(Stroke {
            points: vec![(-0.5, 0.0), (0.5, 0.0)],
            size: 0.2,
            soft: 0.0,
            color: [0.0, 1.0, 0.0, 1.0],
            kind: StrokeKind::Paint,
            offset: (0.0, 0.0),
            frames: Some((0, 5)),
        });
        close(b.grey(&c, 0).at(80, 45), [0.0, 1.0, 0.0, 1.0]);
        close(b.grey(&c, 0).at(80, 60), [1.004, 0.0, 1.0, 1.0]);
        close(b.grey(&c, 6).at(80, 45), [1.004, 0.0, 1.0, 1.0]);
    }

    #[test]
    fn particles_do_not_depend_on_the_way_there() {
        let mut a = Bench::new();
        let mut c = Comp { nodes: Vec::new(), next_id: 1 };
        let p = c.add(NodeKind::Particles, 0.0, 0.0);
        let out = c.add(NodeKind::MediaOut, 100.0, 0.0);
        c.connect(p, out, 0).unwrap();
        set(&mut c, p, "Size", 60.0);
        let far = a.grey(&c, 60);
        let mut b = Bench::new();
        for f in 40..60 {
            b.grey(&c, f);
        }
        assert_eq!(b.grey(&c, 60), far);
        let light: f32 = far.px.iter().map(|p| p[0]).sum();
        assert!(light > 50.0, "{light}");
        // They rise from the emitter.
        let high = |rows: std::ops::Range<usize>| far.px[rows.start * W..rows.end * W].iter().map(|p| p[3]).sum::<f32>();
        assert!(high(20..68) > high(75..90) * 2.0);
        assert!(a.grey(&c, 0).px.iter().filter(|p| p[3] > 0.5).count() < 200);
    }

    #[test]
    fn wands_and_mattes_cut_out() {
        let mut b = Bench::new();
        let mut c = Comp::for_clip(false);
        // Two white squares on black; the wand takes the one it is put on.
        let bg = c.nodes[0].id;
        for x in [0.25, 0.75] {
            let paint = c.add_after(c.output().unwrap().inputs[0].unwrap(), NodeKind::Brightness);
            set(&mut c, paint, "Brightness", 1.0);
            let r = c.add(NodeKind::Rectangle, 0.0, 0.0);
            set(&mut c, r, "Center", x);
            set(&mut c, r, "Width", 0.4);
            c.connect(r, paint, 1).unwrap();
        }
        let last = c.output().unwrap().inputs[0].unwrap();
        let w = c.add(NodeKind::Wand, 0.0, 0.0);
        set(&mut c, w, "Pick At", 0.25);
        let m = c.add_after(last, NodeKind::Merge);
        c.connect(last, w, 0).unwrap();
        c.connect(bg, m, 0).unwrap();
        c.connect(last, m, 1).unwrap();
        c.connect(w, m, 2).unwrap();
        let i = b.grey(&c, 0);
        assert!(i.at(40, 45)[0] > 0.95 && i.at(120, 45)[0] < 0.05, "{:?} {:?}", i.at(40, 45), i.at(120, 45));
        set(&mut c, w, "Connected Only", 0.0);
        assert!(b.grey(&c, 0).at(120, 45)[0] > 0.95);
        // The matte of a mask can be inverted and shown.
        let matte = c.add_after(m, NodeKind::Matte);
        c.connect(w, matte, 1).unwrap();
        set(&mut c, matte, "Show Matte", 1.0);
        let i = b.grey(&c, 0);
        assert!(i.at(40, 45)[0] < 0.05 && i.at(80, 45)[0] > 0.95);
    }

    #[test]
    fn scenes_reach_the_picture() {
        let mut b = Bench::new();
        let mut c = Comp::for_clip(true);
        let first = c.nodes[0].id;
        let plane = c.add(NodeKind::Picture3D, 0.0, 0.0);
        c.connect(first, plane, 0).unwrap();
        let join = c.add(NodeKind::Merge3D, 0.0, 0.0);
        c.connect(plane, join, 0).unwrap();
        let cam = c.add(NodeKind::Camera3D, 0.0, 0.0);
        set(&mut c, cam, "Z", 1.0);
        set(&mut c, cam, "Angle of View", 90.0);
        c.connect(cam, join, 1).unwrap();
        let r = c.add(NodeKind::Render3D, 0.0, 0.0);
        c.connect(join, r, 0).unwrap();
        c.connect(r, c.output().unwrap().id, 0).unwrap();
        let i = b.grey(&c, 0);
        // One high at a distance of one with 90 degrees: half of the picture.
        close(i.at(80, 45), [0.502, 0.502, 0.502, 1.0]);
        close(i.at(42, 24), [0.502, 0.502, 0.502, 1.0]);
        assert!(i.at(36, 45)[3] < 0.01 && i.at(80, 20)[3] < 0.01);
        // Letters and copies.
        let t = c.add(NodeKind::Text3D, 0.0, 0.0);
        c.node_mut(t).unwrap().title.as_mut().unwrap().text = "I".into();
        set(&mut c, t, "Lit", 0.0);
        let rep = c.add(NodeKind::Repeat3D, 0.0, 0.0);
        set(&mut c, rep, "Copies", 3.0);
        set(&mut c, rep, "Step X", 0.5);
        c.connect(t, rep, 0).unwrap();
        c.connect(rep, join, 0).unwrap();
        let i = b.grey(&c, 0);
        let ink = |x: usize| i.at(x, 45)[3] > 0.5;
        let runs = (1..W).filter(|x| ink(*x) && !ink(*x - 1)).count();
        assert_eq!(runs, 3);
        let world = {
            let clip = Clip { comp: Some(Arc::new(c.clone())), ..Clip::new(ClipKind::Solid([0; 3]), "c", 0, 100) };
            let t = b.p.timelines[0].clone();
            b.r.node_world(&b.p, &t, &clip, 0, join, 90).unwrap()
        };
        assert!(world.camera.is_some() && world.meshes.len() == 6);
    }

    #[test]
    fn tracks_carry_the_foreground() {
        use yc_core::path::{Motion, Step};
        let mut b = Bench::new();
        let mut c = Comp::for_clip(true);
        let first = c.nodes[0].id;
        let dot = c.add(NodeKind::Background, 0.0, 0.0);
        set(&mut c, dot, "Color", 1.0);
        let cut = c.add_after(dot, NodeKind::Crop);
        for (l, v) in [("Left", 0.45), ("Right", 0.45), ("Top", 0.4), ("Bottom", 0.4)] {
            set(&mut c, cut, l, v);
        }
        let t = c.add_after(first, NodeKind::MatchMove);
        c.connect(cut, t, 1).unwrap();
        c.node_mut(t).unwrap().track = Some(Arc::new(Motion {
            first: 0,
            steps: vec![Step::default(), Step { x: 0.5, y: 0.0, scale: 1.0, angle: 0.0 }],
            origin: (0.0, 0.0),
        }));
        close(b.grey(&c, 0).at(80, 45), [1.0, 0.0, 0.0, 1.0]);
        close(b.grey(&c, 1).at(125, 45), [1.0, 0.0, 0.0, 1.0]);
        close(b.grey(&c, 1).at(80, 45), [0.502, 0.502, 0.502, 1.0]);
        // Held still, the background goes the other way.
        set(&mut c, t, "Operation", 1.0);
        let i = b.grey(&c, 1);
        assert!(i.at(150, 45)[3] < 0.01 && i.at(100, 45)[3] > 0.99);
    }

    #[test]
    fn the_graphics_card_builds_the_same_picture() {
        let Ok(g) = crate::gpu::Gpu::new(true, false) else {
            eprintln!("NOT TESTED: no graphics card");
            return;
        };
        let (mut a, mut b) = (Bench::new(), Bench::new());
        b.r.engine = Arc::new(Engine::with(g));
        let mut check = |what: &str, c: &Comp| {
            for f in [0, 9] {
                let (x, y) = (a.grey(c, f), b.grey(c, f));
                let off: f32 = x.px.iter().flatten().zip(y.px.iter().flatten()).map(|(a, b)| (a - b).abs()).sum::<f32>() / x.px.len() as f32 / 4.0;
                assert!(off < 0.0015, "{what} at {f}: {off}");
            }
        };
        // A picture with something in it, limited by two masks.
        let mut base = Comp::for_clip(true);
        let first = base.nodes[0].id;
        let noise = base.add(NodeKind::Clouds, 0.0, 0.0);
        set(&mut base, noise, "Alpha from Noise", 1.0);
        let merge = base.add_after(first, NodeKind::Merge);
        base.connect(noise, merge, 1).unwrap();
        for op in 0..5 {
            set(&mut base, merge, "Operator", op as f64);
            check(&format!("operator {op}"), &base);
        }
        set(&mut base, merge, "Operator", 0.0);
        for (k, sets) in [
            (NodeKind::Corrector, vec![("Gain", 1.3), ("Lift", 0.1), ("Gamma", 0.8), ("Contrast", 1.2), ("Saturation", 1.5), ("Hue", 70.0), ("Tint", 0.4), ("Tint Strength", 0.5)]),
            (NodeKind::Brightness, vec![("Brightness", 0.1), ("Contrast", 1.4), ("Gamma", 1.7), ("Alpha", 0.6)]),
            (NodeKind::Fx(EffectKind::GaussianBlur), vec![("Radius", 40.0)]),
            (NodeKind::Transform, vec![("Size", 0.7), ("Angle", 20.0)]),
        ] {
            let mut c = base.clone();
            let n = c.add_after(merge, k);
            sets.iter().for_each(|(l, v)| set(&mut c, n, l, *v));
            check(&format!("{k:?}"), &c);
            let one = c.add_after(n, NodeKind::Ellipse);
            set(&mut c, one, "Soft Edge", 0.3);
            set(&mut c, one, "Angle", 30.0);
            check(&format!("{k:?} in an ellipse"), &c);
            let two = c.add(NodeKind::Rectangle, 0.0, 0.0);
            c.connect(two, one, 0).unwrap();
            for (l, v) in [("Corner Radius", 0.5), ("Level", 0.8), ("Invert", 1.0)] {
                set(&mut c, two, l, v);
            }
            for how in 0..4 {
                set(&mut c, one, "Combine", how as f64);
                check(&format!("{k:?} joined {how}"), &c);
            }
        }
    }

    #[test]
    fn every_kind_makes_a_picture_or_a_scene() {
        let mut b = Bench::new();
        for k in NodeKind::OWN.iter().copied().chain(EffectKind::ALL.iter().map(|e| NodeKind::Fx(*e))) {
            let mut c = Comp::for_clip(true);
            let first = c.nodes[0].id;
            let n = c.add_after(first, k);
            if k.output() == Port::Scene {
                let r = c.add(NodeKind::Render3D, 0.0, 0.0);
                c.connect(n, r, 0).unwrap();
                c.connect(r, c.output().unwrap().id, 0).unwrap();
            }
            for f in [0, 7] {
                let i = b.grey(&c, f);
                assert!((i.w, i.h) == (W, H) && i.px.iter().flatten().all(|v| v.is_finite()), "{k:?}");
            }
        }
    }
}
