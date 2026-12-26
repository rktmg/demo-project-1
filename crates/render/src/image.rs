// SPDX-License-Identifier: GPL-3.0-or-later
//! Pictures in memory. All work is done in 32-bit float with premultiplied alpha, so nothing is
//! lost between steps; only the finished picture is rounded.

use rayon::prelude::*;
use yc_core::BlendMode;
use yc_media::Frame;

pub type Px = [f32; 4];

/// A working picture: premultiplied RGBA. Values may lie outside 0..1 on the way.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub px: Vec<Px>,
}

/// A finished picture for the screen or a file: 8-bit RGBA.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub w: usize,
    pub h: usize,
    pub data: Vec<u8>,
}

impl Picture {
    pub fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
        let i = (y * self.w + x) * 4;
        self.data[i..i + 4].try_into().unwrap()
    }
}

/// What lies beyond the border when a picture is read there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Beyond {
    Clear,
    Repeat,
    Mirror,
    Stretch,
}

pub fn luma(p: [f32; 3]) -> f32 {
    0.2126 * p[0] + 0.7152 * p[1] + 0.0722 * p[2]
}

pub fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

pub fn mix_px(a: Px, b: Px, t: f32) -> Px {
    std::array::from_fn(|i| lerp(a[i], b[i], t))
}

pub fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// The colour without its alpha.
pub fn straight(p: Px) -> [f32; 3] {
    if p[3] >= 0.9999 {
        [p[0], p[1], p[2]]
    } else if p[3] <= 1e-5 {
        [0.0; 3]
    } else {
        [p[0] / p[3], p[1] / p[3], p[2] / p[3]]
    }
}

impl Image {
    pub fn new(w: usize, h: usize, color: Px) -> Self {
        Self { w, h, px: vec![color; w * h] }
    }

    pub fn from_fn(w: usize, h: usize, f: impl Fn(usize, usize) -> Px + Sync) -> Self {
        let mut px = vec![[0.0; 4]; w * h];
        px.par_chunks_mut(w.max(1)).enumerate().for_each(|(y, row)| {
            row.iter_mut().enumerate().for_each(|(x, p)| *p = f(x, y));
        });
        Self { w, h, px }
    }

    pub fn at(&self, x: usize, y: usize) -> Px {
        self.px[y * self.w + x]
    }

    /// Reads with the border stretched outwards.
    pub fn near(&self, x: i64, y: i64) -> Px {
        self.px[y.clamp(0, self.h as i64 - 1) as usize * self.w + x.clamp(0, self.w as i64 - 1) as usize]
    }

    /// Changes every pixel; `f` gets the position and the pixel.
    pub fn map(&mut self, f: impl Fn(usize, usize, Px) -> Px + Sync) {
        let w = self.w.max(1);
        self.px.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
            row.iter_mut().enumerate().for_each(|(x, p)| *p = f(x, y, *p));
        });
    }

    /// Changes the colours and leaves the alpha; `f` works on straight colour.
    pub fn map_color(&mut self, f: impl Fn([f32; 3]) -> [f32; 3] + Sync) {
        self.map(|_, _, p| {
            if p[3] <= 1e-5 {
                return p;
            }
            let c = f(straight(p));
            [c[0] * p[3], c[1] * p[3], c[2] * p[3], p[3]]
        });
    }

    /// Bilinear sample at a position in pixels, where 0.5 is the middle of the first one.
    #[inline]
    pub fn sample(&self, x: f32, y: f32, beyond: Beyond) -> Px {
        let (w, h) = (self.w as f32, self.h as f32);
        let (x, y) = match beyond {
            Beyond::Stretch => (x, y),
            Beyond::Repeat => (x.rem_euclid(w), y.rem_euclid(h)),
            Beyond::Mirror => {
                let fold = |v: f32, n: f32| {
                    let t = v.rem_euclid(2.0 * n);
                    if t > n { 2.0 * n - t } else { t }
                };
                (fold(x, w), fold(y, h))
            }
            Beyond::Clear => {
                if x <= -0.5 || y <= -0.5 || x >= w + 0.5 || y >= h + 0.5 || !x.is_finite() || !y.is_finite() {
                    return [0.0; 4];
                }
                (x, y)
            }
        };
        let (u, v) = (x - 0.5, y - 0.5);
        let (iu, iv) = (u.floor(), v.floor());
        let (fu, fv) = (u - iu, v - iv);
        let (iu, iv) = (iu as i64, iv as i64);
        let get = |x: i64, y: i64| -> Px {
            match beyond {
                Beyond::Clear => {
                    if x < 0 || y < 0 || x >= self.w as i64 || y >= self.h as i64 {
                        [0.0; 4]
                    } else {
                        self.px[y as usize * self.w + x as usize]
                    }
                }
                Beyond::Repeat => {
                    let (x, y) = (x.rem_euclid(self.w as i64), y.rem_euclid(self.h as i64));
                    self.px[y as usize * self.w + x as usize]
                }
                _ => self.near(x, y),
            }
        };
        let (a, b, c, d) = (get(iu, iv), get(iu + 1, iv), get(iu, iv + 1), get(iu + 1, iv + 1));
        std::array::from_fn(|i| {
            let top = a[i] + (b[i] - a[i]) * fu;
            let low = c[i] + (d[i] - c[i]) * fu;
            top + (low - top) * fv
        })
    }

    /// A picture whose pixels come from other places of this one.
    pub fn warp(&self, beyond: Beyond, f: impl Fn(f32, f32) -> (f32, f32) + Sync) -> Self {
        Self::from_fn(self.w, self.h, |x, y| {
            let (u, v) = f(x as f32 + 0.5, y as f32 + 0.5);
            self.sample(u, v, beyond)
        })
    }

    pub fn from_frame(f: &Frame) -> Self {
        let mut px = vec![[0.0f32; 4]; f.w * f.h];
        let size = if f.deep { 8 } else { 4 };
        px.par_chunks_mut(4096).zip(f.data.par_chunks(4096 * size)).for_each(|(d, s)| {
            for (d, s) in d.iter_mut().zip(s.chunks_exact(size)) {
                *d = if f.deep {
                    std::array::from_fn(|i| u16::from_le_bytes([s[i * 2], s[i * 2 + 1]]) as f32 / 65535.0)
                } else {
                    std::array::from_fn(|i| s[i] as f32 / 255.0)
                };
                if d[3] < 1.0 {
                    let a = d[3];
                    (0..3).for_each(|i| d[i] *= a);
                }
            }
        });
        Self { w: f.w, h: f.h, px }
    }

    /// For the screen; what is see-through turns black.
    pub fn to_picture(&self) -> Picture {
        let mut data = vec![0u8; self.px.len() * 4];
        data.par_chunks_mut(4096 * 4).zip(self.px.par_chunks(4096)).for_each(|(d, s)| {
            for (d, s) in d.chunks_exact_mut(4).zip(s) {
                (0..3).for_each(|i| d[i] = (s[i].clamp(0.0, 1.0) * 255.0 + 0.5) as u8);
                d[3] = 255;
            }
        });
        Picture { w: self.w, h: self.h, data }
    }

    /// Straight-alpha 8-bit values, for files that keep the alpha.
    pub fn to_straight8(&self) -> Vec<u8> {
        self.px
            .iter()
            .flat_map(|p| {
                let c = straight(*p);
                [c[0], c[1], c[2], p[3]].map(|v| (v.clamp(0.0, 1.0) * 255.0 + 0.5) as u8)
            })
            .collect()
    }

    /// 16 bits per channel, little endian; straight when `alpha`, else on black.
    pub fn to_bytes16(&self, alpha: bool) -> Vec<u8> {
        let mut data = vec![0u8; self.px.len() * 8];
        data.par_chunks_mut(4096 * 8).zip(self.px.par_chunks(4096)).for_each(|(d, s)| {
            for (d, s) in d.chunks_exact_mut(8).zip(s) {
                let c = if alpha { straight(*s) } else { [s[0], s[1], s[2]] };
                let a = if alpha { s[3] } else { 1.0 };
                for (i, v) in [c[0], c[1], c[2], a].into_iter().enumerate() {
                    let v = (v.clamp(0.0, 1.0) * 65535.0 + 0.5) as u16;
                    d[i * 2..i * 2 + 2].copy_from_slice(&v.to_le_bytes());
                }
            }
        });
        data
    }

    pub fn from_picture(p: &Picture) -> Self {
        let px = p.data.chunks_exact(4).map(|s| std::array::from_fn(|i| s[i] as f32 / 255.0)).collect();
        Self { w: p.w, h: p.h, px }
    }

    /// Area-averaged copy at another size.
    pub fn resized(&self, w: usize, h: usize) -> Self {
        if (w, h) == (self.w, self.h) {
            return self.clone();
        }
        let (kx, ky) = (self.w as f32 / w as f32, self.h as f32 / h as f32);
        let (nx, ny) = (kx.ceil().max(1.0) as usize, ky.ceil().max(1.0) as usize);
        let n = (nx * ny) as f32;
        Self::from_fn(w, h, |x, y| {
            let mut s = [0.0; 4];
            for j in 0..ny {
                for i in 0..nx {
                    let u = (x as f32 + (i as f32 + 0.5) / nx as f32) * kx;
                    let v = (y as f32 + (j as f32 + 0.5) / ny as f32) * ky;
                    let p = self.sample(u, v, Beyond::Stretch);
                    (0..4).for_each(|c| s[c] += p[c]);
                }
            }
            s.map(|v| v / n)
        })
    }
}

/// Where a picture lands on the canvas, in canvas pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// Size of the uncropped, unzoomed picture.
    pub size: (f64, f64),
    pub centre: (f64, f64),
    pub zoom: (f64, f64),
    pub degrees: f64,
    /// Pivot, from the picture's centre.
    pub anchor: (f64, f64),
    /// Left, right, top, bottom, as fractions.
    pub crop: [f64; 4],
    pub flip: (bool, bool),
}

impl Placement {
    /// Fills a canvas exactly.
    pub fn full(w: usize, h: usize) -> Self {
        Self {
            size: (w as f64, h as f64),
            centre: (w as f64 / 2.0, h as f64 / 2.0),
            zoom: (1.0, 1.0),
            degrees: 0.0,
            anchor: (0.0, 0.0),
            crop: [0.0; 4],
            flip: (false, false),
        }
    }

    /// Whether a picture of this size lands pixel on pixel, and at which offset.
    pub fn exact(&self, w: usize, h: usize) -> Option<(i64, i64)> {
        let whole = |v: f64| (v - v.round()).abs() < 1e-6;
        let (x, y) = (self.centre.0 - self.size.0 / 2.0, self.centre.1 - self.size.1 / 2.0);
        (self.degrees == 0.0
            && self.crop == [0.0; 4]
            && self.flip == (false, false)
            && self.zoom == (1.0, 1.0)
            && (self.size.0 - w as f64).abs() < 1e-6
            && (self.size.1 - h as f64).abs() < 1e-6
            && whole(x)
            && whole(y))
        .then_some((x.round() as i64, y.round() as i64))
    }
}

fn hsl_parts(c: [f32; 3]) -> (f32, f32) {
    (luma(c), c[0].max(c[1]).max(c[2]) - c[0].min(c[1]).min(c[2]))
}

/// Gives a colour another luma and pulls it back into range without changing its hue.
fn set_luma(c: [f32; 3], l: f32) -> [f32; 3] {
    let d = l - luma(c);
    let mut c = c.map(|v| v + d);
    let y = luma(c);
    let (n, x) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    if n < 0.0 {
        c = c.map(|v| y + (v - y) * y / (y - n).max(1e-6));
    }
    if x > 1.0 {
        c = c.map(|v| y + (v - y) * (1.0 - y) / (x - y).max(1e-6));
    }
    c
}

fn set_sat(c: [f32; 3], s: f32) -> [f32; 3] {
    let (n, x) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    if x - n < 1e-6 { [0.0; 3] } else { c.map(|v| (v - n) / (x - n) * s) }
}

/// The colour two pictures make together where both are solid: `b` below, `s` on top.
pub fn blend(mode: BlendMode, b: [f32; 3], s: [f32; 3]) -> [f32; 3] {
    let each = |f: fn(f32, f32) -> f32| [f(b[0], s[0]), f(b[1], s[1]), f(b[2], s[2])];
    fn hard(b: f32, s: f32) -> f32 {
        if s < 0.5 { 2.0 * b * s } else { 1.0 - 2.0 * (1.0 - b) * (1.0 - s) }
    }
    match mode {
        BlendMode::Normal => s,
        BlendMode::Add => each(|b, s| b + s),
        BlendMode::Screen => each(|b, s| b + s - b * s),
        BlendMode::Lighten => each(f32::max),
        BlendMode::Multiply => each(|b, s| b * s),
        BlendMode::Darken => each(f32::min),
        BlendMode::Overlay => each(|b, s| hard(s, b)),
        BlendMode::HardLight => each(hard),
        BlendMode::SoftLight => each(|b, s| {
            if s <= 0.5 {
                b - (1.0 - 2.0 * s) * b * (1.0 - b)
            } else {
                let d = if b <= 0.25 { ((16.0 * b - 12.0) * b + 4.0) * b } else { b.max(0.0).sqrt() };
                b + (2.0 * s - 1.0) * (d - b)
            }
        }),
        BlendMode::Difference => each(|b, s| (b - s).abs()),
        BlendMode::ColorDodge => each(|b, s| if b <= 0.0 { 0.0 } else { (b / (1.0 - s).max(1e-4)).min(1.0) }),
        BlendMode::ColorBurn => each(|b, s| if b >= 1.0 { 1.0 } else { 1.0 - ((1.0 - b) / s.max(1e-4)).min(1.0) }),
        BlendMode::Exclusion => each(|b, s| b + s - 2.0 * b * s),
        BlendMode::Subtract => each(|b, s| (b - s).max(0.0)),
        BlendMode::Hue => set_luma(set_sat(s, hsl_parts(b).1), luma(b)),
        BlendMode::Saturation => set_luma(set_sat(b, hsl_parts(s).1), luma(b)),
        BlendMode::Color => set_luma(s, luma(b)),
        BlendMode::Luminosity => set_luma(b, luma(s)),
    }
}

/// Puts one premultiplied pixel over another.
#[inline]
pub fn over(d: Px, s: Px, mode: BlendMode) -> Px {
    let keep = 1.0 - s[3];
    if mode == BlendMode::Normal {
        return [s[0] + d[0] * keep, s[1] + d[1] * keep, s[2] + d[2] * keep, s[3] + d[3] * keep];
    }
    if s[3] <= 0.0 {
        return d;
    }
    let mixed = blend(mode, straight(d), straight(s));
    let both = s[3] * d[3];
    let mut o = [0.0; 4];
    for i in 0..3 {
        o[i] = s[i] * (1.0 - d[3]) + d[i] * keep + both * mixed[i];
    }
    o[3] = s[3] + d[3] * keep;
    o
}

/// Draws `src` onto `dst`.
pub fn draw(dst: &mut Image, src: &Image, p: &Placement, opacity: f32, mode: BlendMode) {
    if opacity <= 0.0 || p.zoom.0 <= 0.0 || p.zoom.1 <= 0.0 || src.w == 0 || src.h == 0 {
        return;
    }
    let (dw, dh) = (dst.w, dst.h);
    if let Some((ox, oy)) = p.exact(src.w, src.h) {
        dst.px.par_chunks_mut(dw).enumerate().for_each(|(y, row)| {
            let sy = y as i64 - oy;
            if !(0..src.h as i64).contains(&sy) {
                return;
            }
            let from = &src.px[sy as usize * src.w..][..src.w];
            let (a, b) = (ox.max(0) as usize, (ox + src.w as i64).clamp(0, dw as i64) as usize);
            for x in a..b {
                let s = from[(x as i64 - ox) as usize];
                row[x] = if s[3] * opacity >= 1.0 && mode == BlendMode::Normal {
                    s
                } else {
                    over(row[x], s.map(|v| v * opacity), mode)
                };
            }
        });
        return;
    }
    let (sin, cos) = p.degrees.to_radians().sin_cos();
    // canvas = centre + anchor + R * Z * (picture - anchor), pictures measured from the middle.
    let pivot = (p.centre.0 + p.anchor.0, p.centre.1 + p.anchor.1);
    let half = (p.size.0 / 2.0, p.size.1 / 2.0);
    let low = (-half.0 + p.crop[0] * p.size.0, -half.1 + p.crop[2] * p.size.1);
    let high = (half.0 - p.crop[1] * p.size.0, half.1 - p.crop[3] * p.size.1);
    if low.0 >= high.0 || low.1 >= high.1 {
        return;
    }
    let forward = |x: f64, y: f64| {
        let (x, y) = ((x - p.anchor.0) * p.zoom.0, (y - p.anchor.1) * p.zoom.1);
        (pivot.0 + x * cos - y * sin, pivot.1 + x * sin + y * cos)
    };
    let corners = [forward(low.0, low.1), forward(high.0, low.1), forward(low.0, high.1), forward(high.0, high.1)];
    let min = corners.iter().fold((f64::MAX, f64::MAX), |m, c| (m.0.min(c.0), m.1.min(c.1)));
    let max = corners.iter().fold((f64::MIN, f64::MIN), |m, c| (m.0.max(c.0), m.1.max(c.1)));
    let x0 = (min.0 - 1.0).floor().clamp(0.0, dw as f64) as usize;
    let x1 = (max.0 + 1.0).ceil().clamp(0.0, dw as f64) as usize;
    let y0 = (min.1 - 1.0).floor().clamp(0.0, dh as f64) as usize;
    let y1 = (max.1 + 1.0).ceil().clamp(0.0, dh as f64) as usize;
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let to_src = (src.w as f64 / p.size.0, src.h as f64 / p.size.1);
    let (dx, dy) = (cos / p.zoom.0, -sin / p.zoom.1);
    // Much smaller than its pixels: average several samples, or fine detail flickers.
    let shrink = (to_src.0 / p.zoom.0).max(to_src.1 / p.zoom.1);
    let taps = (shrink.ceil() as usize).clamp(1, 4);
    dst.px[y0 * dw..y1 * dw].par_chunks_mut(dw).enumerate().for_each(|(i, row)| {
        let cy = (y0 + i) as f64 + 0.5 - pivot.1;
        let cx = x0 as f64 + 0.5 - pivot.0;
        let mut x = (cx * cos + cy * sin) / p.zoom.0 + p.anchor.0;
        let mut y = (-cx * sin + cy * cos) / p.zoom.1 + p.anchor.1;
        for d in &mut row[x0..x1] {
            // Coverage at the picture's edges, measured in canvas pixels, keeps them smooth.
            let ex = ((x - low.0).min(high.0 - x) * p.zoom.0 + 0.5).min(1.0);
            let ey = ((y - low.1).min(high.1 - y) * p.zoom.1 + 0.5).min(1.0);
            if ex > 0.0 && ey > 0.0 {
                let place = |x: f64, y: f64| {
                    let u = if p.flip.0 { -x } else { x };
                    let v = if p.flip.1 { -y } else { y };
                    (((u + half.0) * to_src.0) as f32, ((v + half.1) * to_src.1) as f32)
                };
                let s = if taps == 1 {
                    let (u, v) = place(x, y);
                    src.sample(u, v, Beyond::Stretch)
                } else {
                    let mut sum = [0.0; 4];
                    for j in 0..taps {
                        for i in 0..taps {
                            let f = |k: usize| (k as f64 + 0.5) / taps as f64 - 0.5;
                            let (a, b) = (f(i), f(j));
                            let (u, v) = place(x + (a * cos + b * sin) / p.zoom.0, y + (-a * sin + b * cos) / p.zoom.1);
                            let q = src.sample(u, v, Beyond::Stretch);
                            (0..4).for_each(|c| sum[c] += q[c]);
                        }
                    }
                    sum.map(|v| v / (taps * taps) as f32)
                };
                let k = opacity * (ex * ey) as f32;
                *d = over(*d, s.map(|v| v * k), mode);
            }
            x += dx;
            y += dy;
        }
    });
}

/// One pass of a box blur along the rows; `whole` neighbours count fully, the next one by `part`.
fn box_rows(src: &[Px], dst: &mut [Px], w: usize, whole: usize, part: f32) {
    let scale = 1.0 / (2.0 * whole as f32 + 1.0 + 2.0 * part);
    dst.par_chunks_mut(w).zip(src.par_chunks(w)).for_each(|(d, s)| {
        let at = |i: i64| s[i.clamp(0, w as i64 - 1) as usize];
        let r = whole as i64;
        let mut sum = [0.0f64; 4];
        for i in -r..=r {
            let p = at(i);
            (0..4).for_each(|c| sum[c] += p[c] as f64);
        }
        for x in 0..w as i64 {
            let (a, b) = (at(x - r - 1), at(x + r + 1));
            d[x as usize] = std::array::from_fn(|c| (sum[c] as f32 + (a[c] + b[c]) * part) * scale);
            let gone = at(x - r);
            (0..4).for_each(|c| sum[c] += b[c] as f64 - gone[c] as f64);
        }
    });
}

fn transpose(src: &[Px], dst: &mut [Px], w: usize, h: usize) {
    dst.par_chunks_mut(h * 16).enumerate().for_each(|(block, rows)| {
        for y in 0..h {
            for (i, row) in rows.chunks_exact_mut(h).enumerate() {
                row[y] = src[y * w + block * 16 + i];
            }
        }
    });
}

/// Gaussian blur as three box passes per direction, with boxes of any width, so a radius can
/// be animated without steps. `sigma` is in pixels.
pub fn blur(img: &mut Image, sigma: f64) {
    blur_xy(img, sigma, sigma);
}

/// The box that gives this sigma after three passes: whole neighbours on each side, and how much
/// of the next one.
pub fn box_of(sigma: f64, most: usize) -> (usize, f32) {
    let v = sigma * sigma / 3.0;
    let r = (((12.0 * v + 1.0).sqrt() - 1.0) / 2.0).floor().min(4.0 * most as f64);
    let have = r * (r + 1.0) * (2.0 * r + 1.0) / 3.0;
    let part = (v * (2.0 * r + 1.0) - have) / (2.0 * ((r + 1.0) * (r + 1.0) - v));
    (r as usize, part.clamp(0.0, 1.0) as f32)
}

pub fn blur_xy(img: &mut Image, sx: f64, sy: f64) {
    if (sx < 0.05 && sy < 0.05) || img.w == 0 || img.h == 0 {
        return;
    }
    let (w, h) = (img.w, img.h);
    let mut a = std::mem::take(&mut img.px);
    let mut b = vec![[0.0; 4]; a.len()];
    for (w, h, sigma) in [(w, h, sx), (h, w, sy)] {
        if sigma >= 0.05 {
            let (whole, part) = box_of(sigma, w);
            for _ in 0..3 {
                box_rows(&a, &mut b, w, whole, part);
                std::mem::swap(&mut a, &mut b);
            }
        }
        transpose(&a, &mut b, w, h);
        std::mem::swap(&mut a, &mut b);
    }
    img.px = a;
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numbered(w: usize, h: usize) -> Image {
        Image::from_fn(w, h, |x, y| [x as f32 / 50.0, y as f32 / 50.0, (x + y) as f32 / 100.0, 1.0])
    }
    const BLACK: Px = [0.0, 0.0, 0.0, 1.0];

    fn close(a: &Image, b: &Image) -> bool {
        a.px.iter().zip(&b.px).all(|(a, b)| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4))
    }

    #[test]
    fn slow_and_fast_paths_agree() {
        let src = numbered(32, 24);
        let mut a = Image::new(32, 24, BLACK);
        draw(&mut a, &src, &Placement::full(32, 24), 1.0, BlendMode::Normal);
        assert_eq!(a, src);
        // A crop of nothing visible forces the general path.
        let mut b = Image::new(32, 24, BLACK);
        let p = Placement { crop: [0.0, 0.0, 0.0, 1e-9], ..Placement::full(32, 24) };
        draw(&mut b, &src, &p, 1.0, BlendMode::Normal);
        assert!(close(&b, &src));
    }

    #[test]
    fn turns_flips_and_moves() {
        let src = numbered(20, 20);
        let full = Placement::full(20, 20);
        let same = |a: Px, b: Px| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4);
        let mut d = Image::new(20, 20, BLACK);
        draw(&mut d, &src, &Placement { degrees: 90.0, ..full }, 1.0, BlendMode::Normal);
        // Clockwise: the top left corner goes to the top right.
        assert!(same(d.at(19, 0), src.at(0, 0)) && same(d.at(19, 19), src.at(19, 0)));
        draw(&mut d, &src, &Placement { flip: (true, false), ..full }, 1.0, BlendMode::Normal);
        assert!(same(d.at(0, 3), src.at(19, 3)));
        let mut d = Image::new(20, 20, BLACK);
        draw(&mut d, &src, &Placement { centre: (15.0, 10.0), ..full }, 1.0, BlendMode::Normal);
        assert_eq!((d.at(4, 4), d.at(5, 4)), (BLACK, src.at(0, 4)));
    }

    #[test]
    fn opacity_and_blend_modes() {
        let s = Image::new(4, 4, [0.8, 0.0, 0.4, 1.0]);
        let full = Placement::full(4, 4);
        let mut d = Image::new(4, 4, [0.4, 0.4, 0.4, 1.0]);
        draw(&mut d, &s, &full, 0.5, BlendMode::Normal);
        assert!((d.at(1, 1)[0] - 0.6).abs() < 1e-6 && (d.at(1, 1)[1] - 0.2).abs() < 1e-6);
        let mut d = Image::new(4, 4, [0.5, 0.5, 0.5, 1.0]);
        draw(&mut d, &s, &full, 1.0, BlendMode::Multiply);
        assert!((d.at(1, 1)[0] - 0.4).abs() < 1e-6);
        for m in BlendMode::ALL {
            // On an empty canvas every mode shows the plain picture.
            let mut d = Image::new(4, 4, [0.0; 4]);
            draw(&mut d, &s, &full, 1.0, m);
            assert!(d.at(1, 1).iter().zip(s.at(0, 0)).all(|(a, b)| (a - b).abs() < 1e-5), "{m:?}");
            // And stays in range on a full one.
            for g in [0.0, 0.3, 1.0] {
                let c = blend(m, [g, 0.5, 1.0 - g], [0.9, g, 0.2]);
                assert!(m == BlendMode::Add || c.iter().all(|v| (-1e-4..=1.0001).contains(v)), "{m:?} {c:?}");
            }
        }
    }

    #[test]
    fn blur_keeps_brightness_and_has_the_right_width() {
        for sigma in [0.6, 1.5, 4.0, 4.4] {
            let mut i = Image::from_fn(101, 61, |x, _| if x == 50 { [1.0; 4] } else { [0.0; 4] });
            blur(&mut i, sigma);
            let row: Vec<f64> = (0..101).map(|x| i.at(x, 30)[0] as f64).collect();
            let sum: f64 = row.iter().sum();
            assert!((sum - 1.0).abs() < 1e-3, "{sum}");
            let var = row.iter().enumerate().map(|(x, v)| v * (x as f64 - 50.0).powi(2)).sum::<f64>();
            assert!((var.sqrt() - sigma).abs() < 0.01, "{} for {sigma}", var.sqrt());
        }
        let mut flat = Image::new(40, 30, [0.3, 0.1, 0.8, 1.0]);
        blur(&mut flat, 9.0);
        assert!(close(&flat, &Image::new(40, 30, [0.3, 0.1, 0.8, 1.0])));
    }
}
