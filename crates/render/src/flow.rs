// SPDX-License-Identifier: GPL-3.0-or-later
//! Movement in pictures: following points, the camera's path, trackers, and the frames between
//! two frames.

use crate::image::*;
use rayon::prelude::*;
use std::sync::atomic::{AtomicBool, Ordering};
use yc_core::{Motion, Rational, Stabilize, Step};

/// Brightness only, with smaller and smaller copies.
pub struct Gray {
    levels: Vec<Plane>,
}

struct Plane {
    w: usize,
    h: usize,
    px: Vec<f32>,
}

impl Plane {
    #[inline]
    fn at(&self, x: f32, y: f32) -> f32 {
        let (x, y) = (x.clamp(0.0, self.w as f32 - 1.001), y.clamp(0.0, self.h as f32 - 1.001));
        let (i, j) = (x as usize, y as usize);
        let (u, v) = (x - i as f32, y - j as f32);
        let k = j * self.w + i;
        let (dx, dy) = (usize::from(i + 1 < self.w), if j + 1 < self.h { self.w } else { 0 });
        let top = self.px[k] + (self.px[k + dx] - self.px[k]) * u;
        let low = self.px[k + dy] + (self.px[k + dy + dx] - self.px[k + dy]) * u;
        top + (low - top) * v
    }

    fn half(&self) -> Self {
        // A small blur first, or edges would jump between the sizes.
        let k = [0.0625f32, 0.25, 0.375, 0.25, 0.0625];
        let (w, h) = (self.w, self.h);
        let mut rows = vec![0.0f32; w * h];
        rows.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            let s = &self.px[y * w..][..w];
            for (x, o) in row.iter_mut().enumerate() {
                *o = (0..5).map(|i| k[i] * s[(x as i64 + i as i64 - 2).clamp(0, w as i64 - 1) as usize]).sum();
            }
        });
        let (nw, nh) = (w.div_ceil(2), h.div_ceil(2));
        let mut px = vec![0.0f32; nw * nh];
        px.par_chunks_mut(nw).enumerate().for_each(|(y, row)| {
            for (x, o) in row.iter_mut().enumerate() {
                *o = (0..5)
                    .map(|i| k[i] * rows[(y as i64 * 2 + i as i64 - 2).clamp(0, h as i64 - 1) as usize * w + x * 2])
                    .sum();
            }
        });
        Self { w: nw, h: nh, px }
    }
}

impl Gray {
    pub fn new(img: &Image) -> Self {
        let px = img.px.par_iter().map(|p| luma([p[0], p[1], p[2]])).collect();
        Self::build(Plane { w: img.w, h: img.h, px })
    }

    /// From 8-bit or 16-bit frames as they come out of a decoder.
    pub fn of_frame(f: &yc_media::Frame) -> Self {
        let size = if f.deep { 8 } else { 4 };
        let px = f
            .data
            .par_chunks_exact(size)
            .map(|s| {
                let v = |i: usize| if f.deep { s[i * 2 + 1] } else { s[i] } as f32 / 255.0;
                luma([v(0), v(1), v(2)])
            })
            .collect();
        Self::build(Plane { w: f.w, h: f.h, px })
    }

    fn build(first: Plane) -> Self {
        let mut levels = vec![first];
        while levels.len() < 6 && levels.last().unwrap().w.min(levels.last().unwrap().h) >= 32 {
            levels.push(levels.last().unwrap().half());
        }
        Self { levels }
    }

    pub fn size(&self) -> (usize, usize) {
        (self.levels[0].w, self.levels[0].h)
    }
}

/// Follows one point from `a` to `b` on one size (Lucas-Kanade). `d` is the guess and result.
fn refine(a: &Plane, b: &Plane, p: (f32, f32), d: &mut (f32, f32), r: i32, rounds: usize) -> Option<f32> {
    let n = ((2 * r + 1) * (2 * r + 1)) as usize;
    let mut patch = [[0.0f32; 3]; 441];
    let (mut xx, mut xy, mut yy) = (0.0f32, 0.0f32, 0.0f32);
    let mut i = 0;
    for y in -r..=r {
        for x in -r..=r {
            let (u, v) = (p.0 + x as f32, p.1 + y as f32);
            let gx = (a.at(u + 1.0, v) - a.at(u - 1.0, v)) / 2.0;
            let gy = (a.at(u, v + 1.0) - a.at(u, v - 1.0)) / 2.0;
            patch[i] = [a.at(u, v), gx, gy];
            i += 1;
            xx += gx * gx;
            xy += gx * gy;
            yy += gy * gy;
        }
    }
    let det = xx * yy - xy * xy;
    if det < 1e-7 * n as f32 {
        return None;
    }
    let mut miss = 0.0;
    for _ in 0..rounds {
        let (mut bx, mut by) = (0.0f32, 0.0f32);
        miss = 0.0;
        let mut i = 0;
        for y in -r..=r {
            for x in -r..=r {
                let [v, gx, gy] = patch[i];
                i += 1;
                let e = v - b.at(p.0 + x as f32 + d.0, p.1 + y as f32 + d.1);
                bx += e * gx;
                by += e * gy;
                miss += e.abs();
            }
        }
        let (sx, sy) = ((yy * bx - xy * by) / det, (xx * by - xy * bx) / det);
        d.0 += sx.clamp(-4.0, 4.0);
        d.1 += sy.clamp(-4.0, 4.0);
        if sx.abs() + sy.abs() < 0.01 {
            break;
        }
    }
    Some(miss / n as f32)
}

/// Where a point of `a` is in `b`; `None` when that cannot be told.
pub fn follow(a: &Gray, b: &Gray, p: (f32, f32)) -> Option<(f32, f32)> {
    let one = |a: &Gray, b: &Gray, p: (f32, f32)| {
        let mut d = (0.0, 0.0);
        let mut miss = f32::MAX;
        for l in (0..a.levels.len().min(5)).rev() {
            let k = 1.0 / (1 << l) as f32;
            d = (d.0 * 2.0, d.1 * 2.0);
            let at = ((p.0 + 0.5) * k - 0.5, (p.1 + 0.5) * k - 0.5);
            match refine(&a.levels[l], &b.levels[l], at, &mut d, 7, 20) {
                Some(m) => miss = m,
                None if l == 0 => return None,
                None => {}
            }
        }
        (miss < 0.08).then_some((p.0 + d.0, p.1 + d.1))
    };
    let q = one(a, b, p)?;
    // It has to find its way back.
    let back = one(b, a, q)?;
    let (w, h) = a.size();
    let inside = q.0 >= 0.0 && q.1 >= 0.0 && q.0 < w as f32 && q.1 < h as f32;
    (inside && (back.0 - p.0).hypot(back.1 - p.1) < 0.7).then_some(q)
}

/// Points that are easy to follow (Shi-Tomasi), spread over the area `inside` accepts.
pub fn corners(g: &Gray, most: usize, inside: impl Fn(f32, f32) -> bool + Sync) -> Vec<(f32, f32)> {
    let p = &g.levels[0];
    let (w, h) = (p.w as i64, p.h as i64);
    let rows: Vec<i64> = (4..h - 4).step_by(2).collect();
    let mut found: Vec<(f32, i64, i64)> = rows
        .into_par_iter()
        .flat_map_iter(|y| {
            let inside = &inside;
            (4..w - 4).step_by(2).filter(move |x| inside(*x as f32, y as f32)).filter_map(move |x| {
                let v = |i: i64, j: i64| p.px[(j * w + i) as usize];
                let (mut xx, mut xy, mut yy) = (0.0f32, 0.0f32, 0.0f32);
                for j in y - 2..=y + 2 {
                    for i in x - 2..=x + 2 {
                        let (gx, gy) = (v(i + 1, j) - v(i - 1, j), v(i, j + 1) - v(i, j - 1));
                        xx += gx * gx;
                        xy += gx * gy;
                        yy += gy * gy;
                    }
                }
                let low = (xx + yy) / 2.0 - (((xx - yy) / 2.0).powi(2) + xy * xy).sqrt();
                (low > 0.002).then_some((low, x, y))
            })
        })
        .collect();
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    let area = found.len() as f32 * 4.0;
    let apart = (area / most.max(1) as f32).sqrt().clamp(4.0, 24.0) * 0.8;
    let mut out: Vec<(f32, f32)> = Vec::new();
    for (_, x, y) in found {
        let q = (x as f32, y as f32);
        if out.iter().all(|o| (o.0 - q.0).hypot(o.1 - q.1) >= apart) {
            out.push(q);
            if out.len() >= most {
                break;
            }
        }
    }
    out
}

/// x' = a x - b y + dx, y' = b x + a y + dy.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Similar {
    pub a: f32,
    pub b: f32,
    pub dx: f32,
    pub dy: f32,
}

impl Similar {
    pub const SAME: Self = Self { a: 1.0, b: 0.0, dx: 0.0, dy: 0.0 };

    pub fn apply(&self, p: (f32, f32)) -> (f32, f32) {
        (self.a * p.0 - self.b * p.1 + self.dx, self.b * p.0 + self.a * p.1 + self.dy)
    }

    /// First `self`, then `next`.
    pub fn then(&self, next: &Self) -> Self {
        let d = next.apply((self.dx, self.dy));
        Self { a: self.a * next.a - self.b * next.b, b: self.a * next.b + self.b * next.a, dx: d.0, dy: d.1 }
    }

    /// The best one for pairs of points, by least squares.
    fn best(pairs: &[((f32, f32), (f32, f32))]) -> Option<Self> {
        let n = pairs.len() as f32;
        if pairs.is_empty() {
            return None;
        }
        let mean = |f: &dyn Fn(&((f32, f32), (f32, f32))) -> f32| pairs.iter().map(f).sum::<f32>() / n;
        let (px, py, qx, qy) = (mean(&|p| p.0 .0), mean(&|p| p.0 .1), mean(&|p| p.1 .0), mean(&|p| p.1 .1));
        let (mut s, mut c, mut k) = (0.0, 0.0, 0.0);
        for (p, q) in pairs {
            let (x, y, u, v) = (p.0 - px, p.1 - py, q.0 - qx, q.1 - qy);
            c += x * u + y * v;
            s += x * v - y * u;
            k += x * x + y * y;
        }
        let (a, b) = if k > 1e-3 { (c / k, s / k) } else { (1.0, 0.0) };
        Some(Self { a, b, dx: qx - a * px + b * py, dy: qy - b * px - a * py })
    }

    /// The same, but points that move differently from most are left out. Also tells the share
    /// of points that agree.
    pub fn fit(pairs: &[((f32, f32), (f32, f32))], tolerance: f32) -> Option<(Self, f32)> {
        if pairs.len() < 2 {
            return Self::best(pairs).map(|s| (s, 1.0));
        }
        let near = |s: &Self| -> Vec<((f32, f32), (f32, f32))> {
            pairs
                .iter()
                .filter(|(p, q)| {
                    let r = s.apply(*p);
                    (r.0 - q.0).hypot(r.1 - q.1) < tolerance
                })
                .copied()
                .collect()
        };
        let mut best: Vec<((f32, f32), (f32, f32))> = Vec::new();
        let mut seed = 12345u32;
        for _ in 0..80 {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let i = (seed >> 8) as usize % pairs.len();
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let j = (seed >> 8) as usize % pairs.len();
            if i == j {
                continue;
            }
            let Some(s) = Self::best(&[pairs[i], pairs[j]]).filter(|s| (0.5..2.0).contains(&s.a.hypot(s.b))) else { continue };
            let n = near(&s);
            if n.len() > best.len() {
                best = n;
            }
        }
        if best.len() < 2 {
            // Fall back to a plain shift by the median.
            let mid = |f: &dyn Fn(&((f32, f32), (f32, f32))) -> f32| {
                let mut v: Vec<f32> = pairs.iter().map(f).collect();
                v.sort_by(f32::total_cmp);
                v[v.len() / 2]
            };
            let s = Self { dx: mid(&|p| p.1 .0 - p.0 .0), dy: mid(&|p| p.1 .1 - p.0 .1), ..Self::SAME };
            return Some((s, 0.0));
        }
        let mut s = Self::best(&best)?;
        for _ in 0..3 {
            let n = near(&s);
            if n.len() < 2 {
                break;
            }
            s = Self::best(&n)?;
            best = n;
        }
        Some((s, best.len() as f32 / pairs.len() as f32))
    }
}

/// What a tracker may look for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Follow {
    pub zoom: bool,
    pub rotation: bool,
}

/// Follows an area through frames, one after another.
pub struct Tracker {
    last: Gray,
    points: Vec<(f32, f32)>,
    /// From the first frame to the last one, in pixels.
    pub total: Similar,
    what: Follow,
    /// Outline of the area in the first frame, relative to the centre, and the centre.
    area: Box<dyn Fn(f32, f32) -> bool + Send + Sync>,
    centre: (f32, f32),
    most: usize,
}

impl Tracker {
    /// `area` accepts the pixels of the first frame that belong to the thing.
    pub fn new(first: Gray, centre: (f32, f32), what: Follow, most: usize, area: Box<dyn Fn(f32, f32) -> bool + Send + Sync>) -> Self {
        let points = corners(&first, most, &area);
        Self { last: first, points, total: Similar::SAME, what, area, centre, most }
    }

    pub fn found(&self) -> usize {
        self.points.len()
    }

    /// Goes on to the next frame; tells how sure it is, 0 to 1. `None`: it lost the thing.
    pub fn step(&mut self, next: Gray) -> Option<f32> {
        let went: Vec<_> =
            self.points.par_iter().filter_map(|p| follow(&self.last, &next, *p).map(|q| (*p, q))).collect();
        if went.len() < 3.min(self.points.len().max(1)) {
            return None;
        }
        let (mut s, sure) = Similar::fit(&went, 1.2)?;
        // Take out what is not asked for, around the middle of the thing.
        let at = self.total.apply(self.centre);
        let to = s.apply(at);
        let size = s.a.hypot(s.b);
        let (mut a, mut b) = (s.a, s.b);
        if !self.what.rotation {
            (a, b) = (size, 0.0);
        }
        if !self.what.zoom {
            (a, b) = (a / size.max(1e-3), b / size.max(1e-3));
        }
        s = Similar { a, b, dx: to.0 - a * at.0 + b * at.1, dy: to.1 - b * at.0 - a * at.1 };
        self.total = self.total.then(&s);
        self.points = went
            .iter()
            .filter(|(p, q)| {
                let r = s.apply(*p);
                (r.0 - q.0).hypot(r.1 - q.1) < 2.5
            })
            .map(|w| w.1)
            .collect();
        if self.points.len() * 2 < self.most {
            // Look for new points where the area is now.
            let k = (self.total.a * self.total.a + self.total.b * self.total.b).max(1e-6);
            let t = self.total;
            let back = |x: f32, y: f32| {
                let (x, y) = (x - t.dx, y - t.dy);
                ((t.a * x + t.b * y) / k, (-t.b * x + t.a * y) / k)
            };
            let area = &self.area;
            let more = corners(&next, self.most, |x, y| {
                let p = back(x, y);
                area(p.0, p.1)
            });
            for p in more {
                if self.points.iter().all(|o| (o.0 - p.0).hypot(o.1 - p.1) > 5.0) {
                    self.points.push(p);
                }
            }
        }
        self.last = next;
        Some(sure)
    }

    /// The movement so far as a step of a [`Motion`], in picture heights around the centre.
    pub fn moved(&self) -> Step {
        self.moved_after(Step::default(), self.centre)
    }

    /// The same behind a step an earlier track found, around that track's `origin` (in pixels).
    pub fn moved_after(&self, before: Step, origin: (f32, f32)) -> Step {
        let h = self.last.size().1 as f32;
        // The origin went to `at` before, and on from there.
        let at = (origin.0 + before.x * h, origin.1 + before.y * h);
        let to = self.total.apply(at);
        Step {
            x: (to.0 - origin.0) / h,
            y: (to.1 - origin.1) / h,
            scale: before.scale * self.total.a.hypot(self.total.b),
            angle: before.angle + self.total.b.atan2(self.total.a).to_degrees(),
        }
    }
}

/// Measures the camera's own movement over a stretch of a file; one step per source frame,
/// from the file's first frame on (frames before the stretch stand still).
pub fn camera_path(
    item: &yc_core::MediaItem,
    from_us: i64,
    to_us: i64,
    cancel: &AtomicBool,
    mut progress: impl FnMut(f32),
) -> Result<Motion, String> {
    let h = 360.min(item.height.max(1) as usize);
    let w = (item.width as usize * h / item.height.max(1) as usize).max(1);
    let mut pool = yc_media::FramePool::new(1, 16 << 20);
    let (a, b) = (item.fps.us_to_frames(from_us + 50).max(0), item.fps.us_to_frames(to_us + 50));
    let get = |pool: &mut yc_media::FramePool, i: i64| {
        pool.get(item, item.fps.frames_to_us(i), w, h).map(|f| Gray::of_frame(&f)).ok_or("The file cannot be read")
    };
    let mut last = get(&mut pool, a)?;
    let mut total = Similar::SAME;
    let mut motion = Motion { first: a, steps: vec![Step::default()], origin: (0.0, 0.0) };
    let mid = (w as f32 / 2.0, h as f32 / 2.0);
    for i in a + 1..b.max(a + 1) {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let next = get(&mut pool, i)?;
        let points = corners(&last, 160, |_, _| true);
        let went: Vec<_> = points.par_iter().filter_map(|p| follow(&last, &next, *p).map(|q| (*p, q))).collect();
        // Where too little can be seen (a flash, a cut) the camera is taken as still.
        if went.len() >= 8 {
            if let Some((s, sure)) = Similar::fit(&went, 1.0) {
                if sure > 0.25 {
                    total = total.then(&s);
                }
            }
        }
        let to = total.apply(mid);
        motion.steps.push(Step {
            x: (to.0 - mid.0) / h as f32,
            y: (to.1 - mid.1) / h as f32,
            scale: total.a.hypot(total.b),
            angle: total.b.atan2(total.a).to_degrees(),
        });
        last = next;
        progress((i - a) as f32 / (b - a).max(1) as f32);
    }
    Ok(motion)
}

/// How a stabilized picture has to be moved at a source time: zoom, degrees, and shift in
/// picture heights.
pub fn steady(st: &Stabilize, fps: Rational, us: i64, aspect: f64) -> (f64, f64, f64, f64) {
    let steps = &st.path.steps;
    if steps.is_empty() {
        return (1.0, 0.0, 0.0, 0.0);
    }
    let value = |s: &Step| [s.x as f64, s.y as f64, s.angle as f64, (s.scale.max(1e-3) as f64).ln()];
    let n = steps.len() as i64;
    let mean = |a: i64, b: i64, sigma: f64, mid: f64| {
        let (mut sum, mut total) = ([0.0; 4], 0.0);
        for i in a..=b {
            let k = if sigma > 0.0 { (-((i as f64 - mid) / sigma).powi(2) / 2.0).exp() } else { 1.0 };
            let v = value(&steps[i.clamp(0, n - 1) as usize]);
            (0..4).for_each(|c| sum[c] += v[c] * k);
            total += k;
        }
        sum.map(|v| v / total)
    };
    let sigma = (st.smooth as f64 * fps.as_f64() / 2.0).max(0.5);
    let wanted = |i: i64| {
        if st.lock { mean(0, n - 1, 0.0, 0.0) } else { mean(i - (sigma * 3.0) as i64, i + (sigma * 3.0) as i64, sigma, i as f64) }
    };
    let k = st.strength as f64;
    // The change at a frame: from where the camera was to where it should have been.
    let change = |i: i64| {
        let (is, want) = (value(&steps[i.clamp(0, n - 1) as usize]), wanted(i));
        let d: [f64; 4] = std::array::from_fn(|c| (want[c] - is[c]) * k);
        let (zoom, degrees) = (d[3].exp(), d[2]);
        // Turning and scaling happen around the frame's middle, the shift is measured there too.
        let (s, c) = degrees.to_radians().sin_cos();
        let (x, y) = (is[0], is[1]);
        let moved = (zoom * (x * c - y * s), zoom * (x * s + y * c));
        let to = (is[0] + d[0], is[1] + d[1]);
        (zoom, degrees, to.0 - moved.0, to.1 - moved.1)
    };
    let at = fps.us_to_frames(us + 50) - st.path.first;
    let mut c = change(at);
    if st.fill {
        // One zoom for the whole clip that hides every border.
        let need = |c: (f64, f64, f64, f64)| {
            let (s, cos) = (c.1.to_radians().sin().abs(), c.1.to_radians().cos().abs());
            let grow = (cos + s / aspect).max(cos + s * aspect);
            let x = 1.0 + 2.0 * c.2.abs() / aspect;
            let y = 1.0 + 2.0 * c.3.abs();
            grow * x.max(y) / c.0
        };
        let every = (n / 240).max(1);
        let most = (0..n).step_by(every as usize).map(|i| need(change(i))).fold(1.0, f64::max).min(2.5);
        c = (c.0 * most, c.1, c.2 * most, c.3 * most);
    }
    c
}

/// The picture `t` of the way from `a` to `b`, following the movement between them.
pub fn between(a: &Image, b: &Image, t: f32) -> Image {
    let small = |i: &Image| {
        let h = i.h.min(360);
        i.resized((i.w * h / i.h.max(1)).max(1), h)
    };
    let (ga, gb) = (Gray::new(&small(a)), Gray::new(&small(b)));
    let field = dense(&ga, &gb);
    let scale = a.h as f32 / ga.size().1 as f32;
    let (fw, fh) = (field.w as f32, field.h as f32);
    let (w, h) = (a.w as f32, a.h as f32);
    Image::from_fn(a.w, a.h, |x, y| {
        let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
        let f = field.sample(x / w * fw, y / h * fh, Beyond::Stretch);
        let (dx, dy) = (f[0] * scale, f[1] * scale);
        let p = a.sample(x - dx * t, y - dy * t, Beyond::Stretch);
        let q = b.sample(x + dx * (1.0 - t), y + dy * (1.0 - t), Beyond::Stretch);
        // Where the two disagree the nearer frame is right more often.
        let miss = (0..3).map(|c| (p[c] - q[c]).abs()).fold(0.0, f32::max);
        let k = lerp(t, if t < 0.5 { 0.0 } else { 1.0 }, smooth(0.1, 0.4, miss));
        mix_px(p, q, k)
    })
}

/// Movement of every 4th pixel, in pixels; from coarse to fine, smoothed at every size.
fn dense(a: &Gray, b: &Gray) -> Image {
    const EVERY: usize = 4;
    let mut field = Image::new(1, 1, [0.0; 4]);
    for l in (0..a.levels.len().min(5)).rev() {
        let (p, q) = (&a.levels[l], &b.levels[l]);
        let (w, h) = (p.w.div_ceil(EVERY), p.h.div_ceil(EVERY));
        let old = field;
        field = Image::from_fn(w, h, |x, y| {
            let s = old.sample((x as f32 + 0.5) / w as f32 * old.w as f32, (y as f32 + 0.5) / h as f32 * old.h as f32, Beyond::Stretch);
            let guess = (s[0] * 2.0, s[1] * 2.0);
            let mut d = guess;
            let at = ((x * EVERY) as f32 + 1.5, (y * EVERY) as f32 + 1.5);
            let ok = refine(p, q, at, &mut d, 4, 8).is_some_and(|m| m < 0.15) && (d.0 - guess.0).hypot(d.1 - guess.1) < 8.0;
            if ok { [d.0, d.1, 1.0, 0.0] } else { [guess.0, guess.1, 0.05, 0.0] }
        });
        // The median of the neighbours removes single mistakes, the blur fills flat areas.
        let raw = field.clone();
        field.map(|x, y, _| {
            let (mut u, mut v): (Vec<f32>, Vec<f32>) = (Vec::with_capacity(9), Vec::with_capacity(9));
            for j in -1..=1 {
                for i in -1..=1 {
                    let s = raw.near(x as i64 + i, y as i64 + j);
                    if s[2] > 0.5 || (i, j) == (0, 0) {
                        u.push(s[0]);
                        v.push(s[1]);
                    }
                }
            }
            u.sort_by(f32::total_cmp);
            v.sort_by(f32::total_cmp);
            let k = raw.at(x, y)[2];
            [u[u.len() / 2] * k, v[v.len() / 2] * k, k, 0.0]
        });
        blur(&mut field, 0.9);
        field.map(|_, _, p| [p[0] / p[2].max(1e-4), p[1] / p[2].max(1e-4), 1.0, 0.0]);
    }
    field
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::effects::clouds;
    use std::sync::Arc;

    /// A picture full of detail, seen through a moved camera.
    fn scene(dx: f32, dy: f32, degrees: f32, zoom: f32) -> Image {
        let (s, c) = degrees.to_radians().sin_cos();
        Image::from_fn(320, 180, |x, y| {
            let (x, y) = ((x as f32 - 160.0 - dx) / zoom, (y as f32 - 90.0 - dy) / zoom);
            let (x, y) = (x * c + y * s + 1000.0, -x * s + y * c + 1000.0);
            let v = clouds(x / 14.0, y / 14.0, 0.0, 3.0);
            [v, v, v, 1.0]
        })
    }

    #[test]
    fn points_are_followed_exactly() {
        let (a, b) = (Gray::new(&scene(0.0, 0.0, 0.0, 1.0)), Gray::new(&scene(11.3, -6.7, 0.0, 1.0)));
        let c = corners(&a, 60, |_, _| true);
        assert!(c.len() > 40);
        let went: Vec<_> = c.iter().filter_map(|p| follow(&a, &b, *p).map(|q| (q.0 - p.0, q.1 - p.1))).collect();
        assert!(went.len() > 30, "{}", went.len());
        let good = went.iter().filter(|d| (d.0 - 11.3).abs() < 0.15 && (d.1 + 6.7).abs() < 0.15).count();
        assert!(good * 10 > went.len() * 9, "{good} of {}", went.len());
    }

    #[test]
    fn a_tracker_finds_shift_turn_and_zoom() {
        let at = |i: f32| Gray::new(&scene(i * 2.0, i * 1.0, i * 1.5, 1.0 + i * 0.02));
        let mid = (160.0, 90.0);
        let area = move |x: f32, y: f32| (x - mid.0).hypot(y - mid.1) < 50.0;
        let mut t = Tracker::new(at(0.0), mid, Follow { zoom: true, rotation: true }, 60, Box::new(area));
        for i in 1..=10 {
            assert!(t.step(at(i as f32)).unwrap() > 0.5);
        }
        let m = t.moved();
        assert!((m.x * 180.0 - 20.0).abs() < 0.8 && (m.y * 180.0 - 10.0).abs() < 0.8, "{m:?}");
        assert!((m.angle - 15.0).abs() < 0.4 && (m.scale - 1.2).abs() < 0.01, "{m:?}");
    }

    #[test]
    fn stabilizing_takes_the_shake_out() {
        let steps: Vec<Step> = (0..100)
            .map(|i| Step { x: i as f32 * 0.001 + if i % 2 == 0 { 0.01 } else { -0.01 }, y: 0.0, scale: 1.0, angle: 0.0 })
            .collect();
        let path = Arc::new(Motion { first: 0, steps: steps.clone(), origin: (0.0, 0.0) });
        let mut st = Stabilize { path, strength: 1.0, smooth: 1.0, lock: false, fill: false };
        let fps = Rational::new(25, 1);
        let seen: Vec<f64> = (20..80).map(|i| steps[i].x as f64 + steady(&st, fps, i as i64 * 40_000, 1.78).2).collect();
        let jumps = seen.windows(2).map(|w| (w[1] - w[0] - 0.001).abs()).fold(0.0, f64::max);
        assert!(jumps < 2e-4, "{jumps}");
        st.lock = true;
        let seen: Vec<f64> = (0..100).map(|i| steps[i].x as f64 + steady(&st, fps, i as i64 * 40_000, 1.78).2).collect();
        assert!(seen.iter().all(|v| (v - seen[0]).abs() < 1e-6));
        st.fill = true;
        assert!(steady(&st, fps, 0, 1.78).0 > 1.03);
    }

    #[test]
    fn the_frame_between_two_lies_between_them() {
        let (a, b, mid) = (scene(0.0, 0.0, 0.0, 1.0), scene(9.0, 4.0, 0.0, 1.0), scene(4.5, 2.0, 0.0, 1.0));
        let m = between(&a, &b, 0.5);
        let miss = |p: &Image, q: &Image| {
            let inner = (20..160).flat_map(|y| (20..300).map(move |x| (x, y)));
            inner.map(|(x, y)| (p.at(x, y)[0] - q.at(x, y)[0]).abs()).sum::<f32>() / (140.0 * 280.0)
        };
        let blend = miss(&Image::from_fn(320, 180, |x, y| mix_px(a.at(x, y), b.at(x, y), 0.5)), &mid);
        assert!(miss(&m, &mid) < blend * 0.25, "{} against {blend} for a plain blend", miss(&m, &mid));
    }
}
