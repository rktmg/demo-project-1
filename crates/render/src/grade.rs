// SPDX-License-Identifier: GPL-3.0-or-later
//! Grades, prepared for one frame. What a node does to a colour: tone tables per channel (the
//! wheels, contrast, tones, temperature), a matrix for hue and saturation, colour boost, the
//! curves, the hue curves, then a look-up table. Its key says where.

use crate::effects::hsv;
use crate::image::*;
use crate::lut::{self, Cube};
use std::sync::Arc;
use yc_core::path::AnimPath;
use yc_core::{BlendMode, Combine, Grade, GradeNode, HueCurve, Join, ParamId, Qualifier, Show, WindowShape, WindowValue};

const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];
/// The tone tables cover -0.5 to 1.5; beyond that they go on in a straight line.
pub const TONE: usize = 2048;
pub const CURVE: usize = 1024;

/// Hue in turns, saturation and luma as the qualifier and the hue curves see them. Very dark
/// colours count as less saturated, or noise in the shadows would be full of colour.
pub fn key_parts(c: [f32; 3]) -> (f32, f32, f32) {
    let (h, _, max) = hsv(c);
    let min = c[0].min(c[1]).min(c[2]);
    (h, ((max - min) / max.max(0.12)).clamp(0.0, 1.0), luma(c))
}

/// A window at one frame. Lengths are picture heights from the picture's middle.
#[derive(Clone, Debug)]
pub struct Shape {
    pub kind: WindowShape,
    pub centre: (f32, f32),
    pub half: (f32, f32),
    pub sin_cos: (f32, f32),
    pub scale: f32,
    pub soft: f32,
    pub opacity: f32,
    pub round: f32,
    pub invert: bool,
    pub combine: Combine,
    /// Corners of a path window, in place.
    pub outline: Vec<(f32, f32)>,
}

impl Shape {
    /// Signed distance to the outline, positive outside; path windows are drawn elsewhere.
    pub fn distance(&self, x: f32, y: f32) -> f32 {
        let (dx, dy) = (x - self.centre.0, y - self.centre.1);
        let (s, c) = self.sin_cos;
        let (u, v) = ((dx * c + dy * s) / self.scale, (-dx * s + dy * c) / self.scale);
        let (a, b) = (self.half.0.max(1e-4), self.half.1.max(1e-4));
        let d = match self.kind {
            WindowShape::Ellipse => {
                let k0 = (u / a).hypot(v / b);
                let k1 = (u / (a * a)).hypot(v / (b * b));
                if k1 < 1e-6 { -a.min(b) } else { k0 * (k0 - 1.0) / k1 }
            }
            WindowShape::Gradient => v,
            _ => {
                let r = self.round * a.min(b);
                let (qx, qy) = (u.abs() - a + r, v.abs() - b + r);
                qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
            }
        };
        d * self.scale
    }

    pub fn level(&self, d: f32) -> f32 {
        // A gradient is as soft as it is high.
        let soft = if self.kind == WindowShape::Gradient { self.half.1 * 2.0 * self.scale } else { self.soft };
        let k = smooth(0.0, 1.0, (0.5 - d / soft.max(1e-4)).clamp(0.0, 1.0));
        (if self.invert { 1.0 - k } else { k }) * self.opacity
    }
}

/// Joins a window to the ones before it.
pub fn join_window(combine: Combine, first: bool, all: f32, k: f32) -> f32 {
    match combine {
        Combine::Add if first => k,
        Combine::Add => all.max(k),
        Combine::Subtract => (if first { 1.0 } else { all }) * (1.0 - k),
        Combine::Intersect => (if first { 1.0 } else { all }).min(k),
    }
}

/// One node at one frame and picture size.
pub struct Node {
    pub join: Join,
    pub blend: BlendMode,
    /// Whether the colour part does anything.
    pub colour: bool,
    pub tone: Vec<[f32; 4]>,
    pub matrix: [[f32; 3]; 3],
    pub boost: f32,
    /// The curves; the fourth value holds the sat-vs-sat curve.
    pub curves: Vec<[f32; 4]>,
    /// By hue: shift, saturation and light; the fourth value is the saturation by luma.
    pub hue: Vec<[f32; 4]>,
    pub has_hue: bool,
    pub lut: Option<(Arc<Cube>, f32)>,
    pub qualifier: Option<Qualifier>,
    pub shapes: Vec<Shape>,
    pub gain: f32,
    pub outside: bool,
    pub show: Option<Show>,
    /// Sigma of the blur, amount of sharpening, amount of midtone detail.
    pub soften: f32,
    pub crisp: f32,
    pub detail: f32,
}

/// A whole grade, group after group.
pub struct Program {
    pub stages: Vec<Vec<Node>>,
}

impl Program {
    /// `None` when the grade changes nothing.
    pub fn of(g: &Grade, frame: i64, w: usize, h: usize) -> Option<Self> {
        if g.is_neutral() {
            return None;
        }
        let stages = g
            .stages()
            .into_iter()
            .map(|s| s.into_iter().map(|i| &g.nodes[i]).filter(|n| n.show.is_some() || n.enabled && !n.is_neutral()))
            .map(|s| s.map(|n| Node::of(n, frame, w, h)).collect::<Vec<_>>())
            .filter(|s| !s.is_empty())
            .collect();
        Some(Self { stages })
    }

    /// Works on a picture on the processor.
    pub fn apply(&self, img: &mut Image) {
        apply(img, self);
    }

    /// The colour changes alone, without keys and blurs, for baking into a table.
    pub fn colour(&self, c: [f32; 3]) -> [f32; 3] {
        self.stages.iter().fold(c, |c, stage| {
            let mut sum = c;
            for n in stage {
                let o = n.colour(c);
                sum = match n.join {
                    Join::Layer => blend(n.blend, sum, o),
                    _ => std::array::from_fn(|i| sum[i] + o[i] - c[i]),
                };
            }
            sum
        })
    }
}

fn look(t: &[[f32; 4]], ch: usize, at: f32) -> f32 {
    let i = (at.max(0.0) as usize).min(t.len() - 2);
    lerp(t[i][ch], t[i + 1][ch], at - i as f32)
}

impl Node {
    pub fn of(n: &GradeNode, frame: i64, w: usize, h: usize) -> Self {
        let v = |id: ParamId| n.params.at(id, frame) as f32;
        let any = |p: &dyn Fn(ParamId) -> bool| n.params.iter().any(|(id, _)| p(id));
        use ParamId::*;
        let lift = [LiftR, LiftG, LiftB].map(|i| v(i) + v(LiftY));
        let gamma = [GammaR, GammaG, GammaB].map(|i| (-2.0 * (v(i) + v(GammaY))).exp2());
        let gain = [GainR, GainG, GainB].map(|i| v(i) * v(GainY));
        let offset = [OffsetR, OffsetG, OffsetB].map(|i| v(i) + v(OffsetY));
        let low = [ShadowR, ShadowG, ShadowB].map(|i| v(i) + v(ShadowY));
        let mid = [MidR, MidG, MidB].map(|i| v(i) + v(MidY));
        let high = [HighR, HighG, HighB].map(|i| v(i) + v(HighY));
        let (lo, hi) = (v(LowRange).min(v(HighRange)), v(HighRange).max(v(LowRange)));
        let (contrast, pivot) = (v(Contrast), v(Pivot));
        let (shadows, highlights) = (v(Shadows) / 100.0, v(Highlights) / 100.0);
        let (warm, tint) = (v(Temperature) / 100.0, v(Tint) / 100.0);
        // Warmer means more red and less blue at the same luma; tint works green to magenta.
        let mut white = [1.0 + 0.3 * warm + 0.1 * tint, 1.0 - 0.2 * tint, 1.0 - 0.3 * warm + 0.1 * tint];
        let y: f32 = (0..3).map(|c| white[c] * LUMA[c]).sum();
        white.iter_mut().for_each(|w| *w /= y);
        let tone = (0..=TONE)
            .map(|i| {
                let from = i as f32 / TONE as f32 * 2.0 - 0.5;
                let mut o = [0.0; 4];
                for c in 0..3 {
                    let mut x = (from + offset[c]) * gain[c];
                    x += lift[c] * (1.0 - x);
                    if gamma[c] != 1.0 && x > 0.0 {
                        x = x.powf(gamma[c]);
                    }
                    let (a, b) = (1.0 - smooth(lo - 0.2, lo + 0.2, x), smooth(hi - 0.2, hi + 0.2, x));
                    x += low[c] * a + high[c] * b + mid[c] * (1.0 - a - b).max(0.0);
                    x = (x - pivot) * contrast + pivot;
                    if (0.0..=1.0).contains(&x) {
                        let r = 1.0 - x;
                        x += 0.9 * (shadows * x * r * r + highlights * x * x * r);
                    }
                    o[c] = x * white[c];
                }
                o
            })
            .collect();
        let (sat, hue) = (v(Saturation), v(Hue));
        // A turn about the grey axis, then a blend with luma.
        let (s, c) = hue.to_radians().sin_cos();
        let (k, s) = ((1.0 - c) / 3.0, s / 3f32.sqrt());
        let turn = [[c + k, k - s, k + s], [k + s, c + k, k - s], [k - s, k + s, c + k]];
        let mut matrix = [[0.0; 3]; 3];
        for i in 0..3 {
            for j in 0..3 {
                let luma: f32 = (0..3).map(|n| LUMA[n] * turn[n][j]).sum();
                matrix[i][j] = luma + (turn[i][j] - luma) * sat;
            }
        }
        let curves = (0..=CURVE)
            .map(|i| {
                let x = i as f32 / CURVE as f32;
                let y = n.curves[0].eval(x);
                let s = n.hue[HueCurve::SatVsSat as usize].eval(x) * 2.0;
                [n.curves[1].eval(y), n.curves[2].eval(y), n.curves[3].eval(y), s]
            })
            .collect();
        let hue = (0..=CURVE)
            .map(|i| {
                let x = i as f32 / CURVE as f32;
                let r = |c: HueCurve| n.hue[c as usize].eval_round(x);
                [
                    r(HueCurve::HueVsHue) - 0.5,
                    r(HueCurve::HueVsSat) * 2.0,
                    (r(HueCurve::HueVsLum) - 0.5) * 4.0,
                    n.hue[HueCurve::LumVsSat as usize].eval(x) * 2.0,
                ]
            })
            .collect();
        let px = h as f32 / 1080.0;
        let aspect = w as f32 / h.max(1) as f32;
        let detail = |id| matches!(id, Soften | Crisp | MidDetail | KeyGain);
        let has_hue = !n.hue.iter().all(|c| c.is_flat());
        let lut = n.lut.as_ref().filter(|l| l.mix > 0.0).and_then(|l| Some((lut::load(&l.path).ok()?, l.mix)));
        Self {
            join: n.join,
            blend: n.blend,
            colour: any(&|p| !detail(p)) || has_hue || lut.is_some() || !n.curves.iter().all(|c| c.is_identity()),
            tone,
            matrix,
            boost: v(Boost) / 100.0,
            curves,
            hue,
            has_hue,
            lut,
            qualifier: n.qualifier.clone().filter(|q| q.enabled),
            shapes: n.windows.iter().filter(|w| w.enabled).map(|w| shape(w, frame, aspect, h as f32)).collect(),
            gain: v(KeyGain),
            outside: n.outside,
            show: n.show,
            soften: v(Soften) * 0.4 * px,
            crisp: v(Crisp) / 40.0,
            detail: v(MidDetail) / 100.0,
        }
    }

    pub fn has_key(&self) -> bool {
        self.qualifier.is_some() || !self.shapes.is_empty()
    }

    pub fn colour(&self, c: [f32; 3]) -> [f32; 3] {
        let n = TONE as f32 / 2.0;
        let t: [f32; 3] = std::array::from_fn(|i| look(&self.tone, i, (c[i] + 0.5) * n));
        let m = &self.matrix;
        let mut c = [0, 1, 2].map(|i| m[i][0] * t[0] + m[i][1] * t[1] + m[i][2] * t[2]);
        if self.boost != 0.0 {
            let (_, s, y) = key_parts(c);
            let k = 1.0 + self.boost * (1.0 - s);
            c = c.map(|v| y + (v - y) * k);
        }
        c = [0, 1, 2].map(|i| {
            let x = c[i].clamp(0.0, 1.0);
            look(&self.curves, i, x * CURVE as f32) + c[i] - x
        });
        if self.has_hue {
            let (h, s, y) = key_parts(c);
            let at = |i: usize, x: f32| look(&self.hue, i, x.clamp(0.0, 1.0) * CURVE as f32);
            let (shift, by_hue, light) = (at(0, h), at(1, h), at(2, h));
            let coloured = (s / 0.08).min(1.0);
            let sat = lerp(1.0, by_hue, coloured) * at(3, y) * look(&self.curves, 3, s * CURVE as f32);
            let (sin, cos) = (shift * std::f32::consts::TAU).sin_cos();
            let (k, sin) = ((1.0 - cos) / 3.0, sin / 3f32.sqrt());
            let d = c.map(|v| v - y);
            let turned = [
                (cos + k) * d[0] + (k - sin) * d[1] + (k + sin) * d[2],
                (k + sin) * d[0] + (cos + k) * d[1] + (k - sin) * d[2],
                (k - sin) * d[0] + (k + sin) * d[1] + (cos + k) * d[2],
            ];
            let grey = luma(turned);
            let gain = (light * coloured * (s * 1.5).min(1.0)).exp2();
            c = turned.map(|v| (y + (v - grey) * sat) * gain);
        }
        if let Some((cube, mix)) = &self.lut {
            let o = cube.apply(c);
            c = std::array::from_fn(|i| lerp(c[i], o[i], *mix));
        }
        c
    }

    /// Path windows drawn as a mask per window, in the alpha; other windows get no picture.
    pub fn draw_paths(&self, w: usize, h: usize) -> Vec<Option<Image>> {
        self.shapes
            .iter()
            .map(|s| {
                (s.kind == WindowShape::Path).then(|| {
                    let points: Vec<_> = s
                        .outline
                        .iter()
                        .map(|p| (p.0 * h as f32 + w as f32 / 2.0, p.1 * h as f32 + h as f32 / 2.0))
                        .collect();
                    let mut m = fill(&points, w, h);
                    blur(&mut m, (s.soft * h as f32 * 0.35) as f64);
                    m
                })
            })
            .collect()
    }

    /// The key of the node, in all four channels: how much of its work each pixel gets.
    pub fn key(&self, src: &Image) -> Image {
        let paths = self.draw_paths(src.w, src.h);
        let (w, h) = (src.w, src.h);
        let windows = |x: usize, y: usize| {
            let (u, v) = ((x as f32 + 0.5 - w as f32 / 2.0) / h as f32, (y as f32 + 0.5) / h as f32 - 0.5);
            let mut all = 1.0;
            for (i, s) in self.shapes.iter().enumerate() {
                let k = match &paths[i] {
                    Some(m) => {
                        let k = m.at(x, y)[3];
                        (if s.invert { 1.0 - k } else { k }) * s.opacity
                    }
                    None => s.level(s.distance(u, v)),
                };
                all = join_window(s.combine, i == 0, all, k);
            }
            all
        };
        let mut key = match &self.qualifier {
            Some(q) => {
                let mut k = Image::from_fn(w, h, |x, y| {
                    let (h, s, l) = key_parts(straight(src.at(x, y)));
                    [q.key(h, s, l); 4]
                });
                blur(&mut k, (q.blur * h as f32 / 1080.0 / 2.0) as f64);
                if q.invert {
                    k.map(|_, _, p| p.map(|v| 1.0 - v));
                }
                k.map(|x, y, p| p.map(|v| v * windows(x, y)));
                k
            }
            None => Image::from_fn(w, h, |x, y| [windows(x, y); 4]),
        };
        if self.outside {
            key.map(|_, _, p| p.map(|v| 1.0 - v));
        }
        key
    }
}

fn shape(win: &yc_core::Window, frame: i64, aspect: f32, height: f32) -> Shape {
    let v = |i: WindowValue| win.at(i, frame) as f32;
    let step = win.track.as_ref().map(|t| t.at(frame)).unwrap_or_default();
    let place = |x: f32, y: f32| win.track.as_ref().map_or((x, y), |t| t.carry((x, y), frame));
    let centre = ((v(WindowValue::X) - 0.5) * aspect, v(WindowValue::Y) - 0.5);
    let angle = (v(WindowValue::Angle) + step.angle).to_radians();
    let half = (v(WindowValue::Width) / 2.0, v(WindowValue::Height) / 2.0);
    let outline = if win.shape == WindowShape::Path {
        let (s, c) = (v(WindowValue::Angle)).to_radians().sin_cos();
        AnimPath::outline(&win.path.at(frame), height)
            .into_iter()
            .map(|(x, y)| {
                // Width and height scale a drawn form; 1 leaves it as it was drawn.
                let (x, y) = (x * half.0 * 2.0, y * half.1 * 2.0);
                place(centre.0 + x * c - y * s, centre.1 + x * s + y * c)
            })
            .collect()
    } else {
        Vec::new()
    };
    Shape {
        kind: win.shape,
        centre: place(centre.0, centre.1),
        half,
        sin_cos: angle.sin_cos(),
        scale: step.scale.max(1e-3),
        soft: v(WindowValue::Softness) * step.scale,
        opacity: v(WindowValue::Opacity),
        round: v(WindowValue::Round),
        invert: win.invert,
        combine: win.combine,
        outline,
    }
}

/// Accepts the pixels a window covers at a frame, without its track; for trackers.
pub fn window_area(win: &yc_core::Window, frame: i64, w: usize, h: usize) -> Box<dyn Fn(f32, f32) -> bool + Send + Sync> {
    let plain = yc_core::Window { track: None, ..win.clone() };
    let s = shape(&plain, frame, w as f32 / h as f32, h as f32);
    if s.kind == WindowShape::Path {
        let at = |v: f32, n: usize| v * h as f32 + n as f32 / 2.0;
        let points: Vec<_> = s.outline.iter().map(|p| (at(p.0, w), at(p.1, h))).collect();
        let mask = fill(&points, w, h);
        return Box::new(move |x, y| mask.near(x as i64, y as i64)[3] > 0.5);
    }
    let (wf, hf) = (w as f32, h as f32);
    Box::new(move |x, y| s.distance((x + 0.5 - wf / 2.0) / hf, (y + 0.5) / hf - 0.5) <= 0.0)
}

/// Fills a closed outline (even-odd rule) with smooth edges. The value goes in all channels.
pub fn fill(points: &[(f32, f32)], w: usize, h: usize) -> Image {
    const LINES: usize = 5;
    if points.len() < 3 {
        return Image::new(w, h, [0.0; 4]);
    }
    let edges: Vec<_> = (0..points.len()).map(|i| (points[i], points[(i + 1) % points.len()])).collect();
    let mut px = vec![[0.0f32; 4]; w * h];
    use rayon::prelude::*;
    px.par_chunks_mut(w.max(1)).enumerate().for_each(|(y, row)| {
        let mut cover = vec![0.0f32; w];
        let mut cuts: Vec<f32> = Vec::new();
        for l in 0..LINES {
            let at = y as f32 + (l as f32 + 0.5) / LINES as f32;
            cuts.clear();
            for ((x0, y0), (x1, y1)) in &edges {
                if (*y0 <= at) != (*y1 <= at) {
                    cuts.push(x0 + (at - y0) / (y1 - y0) * (x1 - x0));
                }
            }
            cuts.sort_unstable_by(f32::total_cmp);
            for c in cuts.chunks_exact(2) {
                let (a, b) = (c[0].clamp(0.0, w as f32), c[1].clamp(0.0, w as f32));
                let (i, j) = (a as usize, (b.ceil() as usize).min(w));
                for (x, o) in cover[i.min(w)..j].iter_mut().enumerate() {
                    let x = (i + x) as f32;
                    *o += ((x + 1.0).min(b) - x.max(a)).max(0.0) / LINES as f32;
                }
            }
        }
        row.iter_mut().zip(&cover).for_each(|(p, c)| *p = [c.min(1.0); 4]);
    });
    Image { w, h, px }
}

/// Applies a grade on the processor.
pub fn apply(img: &mut Image, program: &Program) {
    for stage in &program.stages {
        if let Some(n) = stage.iter().find(|n| n.show.is_some()) {
            let key = if n.has_key() { n.key(img) } else { Image::new(img.w, img.h, [1.0; 4]) };
            let w = img.w;
            img.map(|x, y, p| shown(p, key.px[y * w + x][3], n.show == Some(Show::Key)));
            return;
        }
        let input = (stage.len() > 1).then(|| img.clone());
        for (i, n) in stage.iter().enumerate() {
            let src = input.as_ref().filter(|_| i > 0).unwrap_or(img);
            let key = n.has_key().then(|| n.key(src));
            let out = work(src, n);
            let w = img.w;
            let base = input.as_ref();
            let layered = i > 0;
            img.map(|x, y, p| {
                let at = y * w + x;
                let k = key.as_ref().map_or(1.0, |k| k.px[at][3]) * n.gain;
                let o = out.px[at];
                combine(n, layered, p, base.map_or(p, |b| b.px[at]), o, k)
            });
        }
    }
}

/// What the viewer shows of a selection.
fn shown(p: Px, k: f32, key: bool) -> Px {
    if key {
        return [k, k, k, 1.0];
    }
    let grey = (luma([p[0], p[1], p[2]]) * 0.5 + 0.25 * p[3]).min(1.0);
    [lerp(grey, p[0], k), lerp(grey, p[1], k), lerp(grey, p[2], k), p[3]]
}

/// Puts a node's result `o` into the picture so far `p`; `base` is what the node was given.
pub fn combine(n: &Node, layered: bool, p: Px, base: Px, o: Px, k: f32) -> Px {
    if !layered {
        return [lerp(p[0], o[0], k), lerp(p[1], o[1], k), lerp(p[2], o[2], k), p[3]];
    }
    if n.join == Join::Layer {
        let (b, s) = (straight(p), straight(o));
        let m = if n.blend == BlendMode::Normal { s } else { blend(n.blend, b, s) };
        return [lerp(b[0], m[0], k) * p[3], lerp(b[1], m[1], k) * p[3], lerp(b[2], m[2], k) * p[3], p[3]];
    }
    let add = |i: usize| p[i] + (o[i] - base[i]) * k;
    [add(0), add(1), add(2), p[3]]
}

/// The node's work on the whole picture, without its key.
fn work(src: &Image, n: &Node) -> Image {
    let mut out = src.clone();
    let w = src.w;
    if n.detail != 0.0 {
        let mut soft = src.clone();
        blur(&mut soft, src.h as f64 * 0.012);
        out.map(|x, y, p| detail(p, soft.px[y * w + x], n.detail));
    }
    if n.crisp > 0.0 {
        let mut soft = out.clone();
        blur(&mut soft, src.h as f64 / 900.0);
        out.map(|x, y, p| {
            let s = soft.px[y * w + x];
            [p[0] + (p[0] - s[0]) * n.crisp, p[1] + (p[1] - s[1]) * n.crisp, p[2] + (p[2] - s[2]) * n.crisp, p[3]]
        });
    }
    if n.soften > 0.0 {
        blur(&mut out, n.soften as f64);
    }
    if n.colour {
        out.map_color(|c| n.colour(c));
    }
    out
}

/// Local contrast of the middle tones.
pub fn detail(p: Px, soft: Px, k: f32) -> Px {
    let (a, b) = (luma([p[0], p[1], p[2]]), luma([soft[0], soft[1], soft[2]]));
    let mid = (4.0 * b * (1.0 - b)).clamp(0.0, 1.0);
    let d = (a - b).clamp(-0.25, 0.25) * k * mid;
    [p[0] + d, p[1] + d, p[2] + d, p[3]]
}

#[cfg(test)]
mod tests {
    use super::*;
    use yc_core::{Curve, Lut, PathPoint, Qualifier};

    fn grade(set: &[(ParamId, f64)]) -> Grade {
        let mut g = Grade::default();
        set.iter().for_each(|(i, v)| g.node_mut(0).params.set(*i, 0, *v));
        g
    }

    fn run_on(g: &Grade, img: &Image) -> Image {
        let mut i = img.clone();
        if let Some(p) = Program::of(g, 0, img.w, img.h) {
            apply(&mut i, &p);
        }
        i
    }

    fn run(set: &[(ParamId, f64)], c: [f32; 3]) -> [f32; 3] {
        let p = run_on(&grade(set), &Image::new(8, 8, [c[0], c[1], c[2], 1.0])).at(4, 4);
        [p[0], p[1], p[2]]
    }

    fn near(a: [f32; 3], b: [f32; 3]) -> bool {
        (0..3).all(|i| (a[i] - b[i]).abs() < 1e-3)
    }

    #[test]
    fn neutral_grades_change_nothing() {
        assert!(Program::of(&grade(&[]), 0, 8, 8).is_none());
        // Pivot alone does nothing, but takes the whole path: every value must come back.
        for i in 0..=50 {
            let c = [i as f32 / 40.0 - 0.1, 1.0 - i as f32 / 50.0, i as f32 / 100.0];
            let o = run(&[(ParamId::Pivot, 0.3)], c);
            assert!(near(o, c), "{o:?} for {c:?}");
        }
    }

    #[test]
    fn controls_do_what_they_say() {
        // Lift moves black and keeps white; gain moves white and keeps black.
        assert!(near(run(&[(ParamId::LiftY, 0.2)], [0.0, 1.0, 0.0]), [0.2, 1.0, 0.2]));
        assert!(near(run(&[(ParamId::GainY, 0.5)], [1.0, 0.0, 1.0]), [0.5, 0.0, 0.5]));
        // Gamma keeps both ends and brightens the middle.
        assert!(near(run(&[(ParamId::GammaY, 0.2)], [0.0, 1.0, 0.0]), [0.0, 1.0, 0.0]));
        assert!(run(&[(ParamId::GammaY, 0.2)], [0.4; 3])[0] > 0.43);
        // No saturation is grey with the same luma; a hue turn keeps grey.
        let g = run(&[(ParamId::Saturation, 0.0)], [0.8, 0.4, 0.2]);
        assert!(near(g, [luma([0.8, 0.4, 0.2]); 3]), "{g:?}");
        assert!(near(run(&[(ParamId::Hue, 77.0)], [0.35; 3]), [0.35; 3]));
        let w = run(&[(ParamId::Temperature, 50.0)], [0.4; 3]);
        assert!(w[0] > 0.4 && w[2] < 0.4);
        // The log wheels reach their own range only.
        let s = |x: f32| run(&[(ParamId::ShadowY, 0.1)], [x; 3])[0] - x;
        assert!(s(0.05) > 0.099 && s(0.9).abs() < 1e-3);
        let h = |x: f32| run(&[(ParamId::HighY, 0.1)], [x; 3])[0] - x;
        assert!(h(0.05).abs() < 1e-3 && h(0.9) > 0.099);
        // Boost moves pale colours more than strong ones.
        let b = |c: [f32; 3]| {
            let o = run(&[(ParamId::Boost, 100.0)], c);
            (o[0] - o[2]) / (c[0] - c[2])
        };
        assert!(b([0.5, 0.45, 0.42]) > 1.7 && b([0.9, 0.1, 0.05]) < 1.2);
    }

    #[test]
    fn hue_curves_change_only_their_hue() {
        let mut g = Grade::default();
        let c = &mut g.node_mut(0).hue[HueCurve::HueVsSat as usize];
        *c = Curve { points: vec![(0.0, 0.0), (0.1, 0.5), (0.9, 0.5), (1.0, 0.0)] };
        let img = Image::from_fn(3, 1, |x, _| [[0.8, 0.2, 0.2, 1.0], [0.2, 0.8, 0.2, 1.0], [0.5, 0.5, 0.5, 1.0]][x]);
        let o = run_on(&g, &img);
        assert!((o.at(0, 0)[0] - o.at(0, 0)[1]).abs() < 0.01, "red lost its colour: {:?}", o.at(0, 0));
        assert!((0..3).all(|i| (o.at(1, 0)[i] - img.at(1, 0)[i]).abs() < 2e-3 && (o.at(2, 0)[i] - 0.5).abs() < 2e-3));
    }

    #[test]
    fn windows_and_qualifiers_limit_the_work() {
        let img = Image::from_fn(200, 100, |x, _| if x < 100 { [0.7, 0.2, 0.15, 1.0] } else { [0.2, 0.3, 0.8, 1.0] });
        let mut g = grade(&[(ParamId::GainY, 0.0)]);
        let n = g.node_mut(0);
        n.new_window(WindowShape::Ellipse);
        let o = run_on(&g, &img);
        assert!(o.at(100, 50)[2] < 0.01 && o.at(100, 5)[2] == 0.8 && o.at(20, 50)[0] == 0.7);
        // A path of the same size does much the same.
        let n = g.node_mut(0);
        n.windows.clear();
        let i = n.new_window(WindowShape::Path);
        n.windows[i].path.points = [(-0.3, -0.3), (0.3, -0.3), (0.3, 0.3), (-0.3, 0.3)].map(|p| PathPoint::corner(p.0, p.1)).to_vec();
        let o = run_on(&g, &img);
        assert!(o.at(100, 50)[2] < 0.01 && o.at(100, 5)[2] > 0.79 && o.at(60, 50)[0] > 0.69);
        // Only the red half.
        let n = g.node_mut(0);
        n.windows.clear();
        let (h, s, l) = key_parts([0.7, 0.2, 0.15]);
        n.qualifier = Some(Qualifier::around(h, s, l));
        let o = run_on(&g, &img);
        assert!(o.at(30, 50)[0] < 0.01 && o.at(150, 50)[2] == 0.8);
        g.node_mut(0).outside = true;
        let o = run_on(&g, &img);
        assert!(o.at(30, 50)[0] == 0.7 && o.at(150, 50)[2] < 0.01);
    }

    #[test]
    fn parallel_nodes_add_up_and_layers_cover() {
        let mut g = grade(&[(ParamId::OffsetR, 0.1)]);
        let b = g.add(0, Join::Parallel);
        g.nodes[b].params.set(ParamId::OffsetG, 0, 0.2);
        let img = Image::new(4, 4, [0.3, 0.3, 0.3, 1.0]);
        let o = run_on(&g, &img).at(1, 1);
        assert!((o[0] - 0.4).abs() < 1e-3 && (o[1] - 0.5).abs() < 1e-3, "{o:?}");
        g.nodes[b].join = Join::Layer;
        let o = run_on(&g, &img).at(1, 1);
        assert!((o[0] - 0.3).abs() < 1e-3 && (o[1] - 0.5).abs() < 1e-3, "{o:?}");
    }

    #[test]
    fn a_baked_table_gives_the_same_grade() {
        let mut g = grade(&[(ParamId::GammaY, 0.1), (ParamId::Saturation, 1.3), (ParamId::Temperature, 20.0)]);
        g.node_mut(0).curves[0].insert(0.3, 0.24);
        let p = Program::of(&g, 0, 8, 8).unwrap();
        let path = std::env::temp_dir().join(format!("yc-bake-{}.cube", std::process::id()));
        std::fs::write(&path, Cube::bake("t", 33, |c| p.colour(c))).unwrap();
        let mut l = Grade::default();
        l.node_mut(0).lut = Some(Lut { path: path.clone(), mix: 1.0 });
        let q = Program::of(&l, 0, 8, 8).unwrap();
        for c in [[0.2, 0.4, 0.6], [0.8, 0.3, 0.1], [0.5, 0.5, 0.5], [0.05, 0.9, 0.4]] {
            let (a, b) = (p.colour(c), q.colour(c));
            assert!((0..3).all(|i| (a[i] - b[i]).abs() < 0.01), "{a:?} {b:?}");
        }
        let _ = std::fs::remove_file(path);
    }
}
