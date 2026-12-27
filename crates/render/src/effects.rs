// SPDX-License-Identifier: GPL-3.0-or-later
//! Picture effects and generators on the processor. This is the reference: the graphics card's
//! versions in `gpu/` have to give the same picture.

use crate::image::*;
use yc_core::colorspace::{tone_map, Space};
use yc_core::{BlendMode, Effect, EffectKind, Generator, GeneratorKind};

/// What an effect may know besides the picture.
pub struct Moment<'a> {
    /// Clip-local frame.
    pub frame: i64,
    pub fps: f64,
    /// The clip's own picture some frames away, for effects that work over time.
    pub other: &'a mut dyn FnMut(i64) -> Option<Image>,
}

pub fn hash(x: i64, y: i64, z: i64) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x8DA6_B343) ^ (y as u32).wrapping_mul(0xD816_3841) ^ (z as u32).wrapping_mul(0xCB1A_B31F);
    h = (h ^ (h >> 13)).wrapping_mul(0x5BD1_E995);
    h = (h ^ (h >> 15)).wrapping_mul(0x27D4_EB2D);
    ((h ^ (h >> 14)) & 0xFFFF) as f32 / 65535.0
}

/// Smooth noise, 0 to 1.
pub fn noise(x: f32, y: f32, z: f32) -> f32 {
    let (fx, fy, fz) = (x.floor(), y.floor(), z.floor());
    let s = |t: f32| t * t * (3.0 - 2.0 * t);
    let (u, v, w) = (s(x - fx), s(y - fy), s(z - fz));
    let (ix, iy, iz) = (fx as i64, fy as i64, fz as i64);
    let plane = |z: i64| {
        let a = lerp(hash(ix, iy, z), hash(ix + 1, iy, z), u);
        let b = lerp(hash(ix, iy + 1, z), hash(ix + 1, iy + 1, z), u);
        lerp(a, b, v)
    };
    lerp(plane(iz), plane(iz + 1), w)
}

/// Several sizes of smooth noise on top of each other, 0 to 1.
pub fn clouds(x: f32, y: f32, z: f32, detail: f32) -> f32 {
    let (mut sum, mut total, mut size, mut k) = (0.0, 0.0, 1.0, 1.0);
    let whole = detail.floor() as i32;
    for i in 0..=whole {
        let k2 = if i == whole { k * detail.fract() } else { k };
        sum += noise(x * size + i as f32 * 17.3, y * size - i as f32 * 9.1, z * size.sqrt()) * k2;
        total += k2;
        size *= 2.0;
        k *= 0.5;
    }
    sum / total.max(1e-6)
}

/// Hue in turns, saturation and value.
pub fn hsv(c: [f32; 3]) -> (f32, f32, f32) {
    let (max, min) = (c[0].max(c[1]).max(c[2]), c[0].min(c[1]).min(c[2]));
    let d = max - min;
    if d < 1e-6 || max <= 0.0 {
        return (0.0, 0.0, max);
    }
    let h = if max == c[0] {
        ((c[1] - c[2]) / d).rem_euclid(6.0)
    } else if max == c[1] {
        (c[2] - c[0]) / d + 2.0
    } else {
        (c[0] - c[1]) / d + 4.0
    };
    (h / 6.0, d / max, max)
}

/// The projective map that takes the unit square to four corners, as a 3x3 matrix.
pub fn square_to(q: [(f32, f32); 4]) -> [f32; 9] {
    let [(x0, y0), (x1, y1), (x2, y2), (x3, y3)] = q;
    let (dx1, dx2, sx) = (x1 - x2, x3 - x2, x0 - x1 + x2 - x3);
    let (dy1, dy2, sy) = (y1 - y2, y3 - y2, y0 - y1 + y2 - y3);
    let det = dx1 * dy2 - dx2 * dy1;
    let det = if det.abs() < 1e-9 { 1e-9 } else { det };
    let g = (sx * dy2 - dx2 * sy) / det;
    let h = (dx1 * sy - sx * dy1) / det;
    [x1 - x0 + g * x1, x3 - x0 + h * x3, x0, y1 - y0 + g * y1, y3 - y0 + h * y3, y0, g, h, 1.0]
}

pub fn invert3(m: [f32; 9]) -> [f32; 9] {
    let c = |a: usize, b: usize, d: usize, e: usize| m[a] * m[d] - m[b] * m[e];
    let (a, b, d) = (c(4, 5, 8, 7), c(3, 5, 8, 6), c(3, 4, 7, 6));
    let det = m[0] * a - m[1] * b + m[2] * d;
    let k = if det.abs() < 1e-12 { 0.0 } else { 1.0 / det };
    [
        a * k,
        -(m[1] * m[8] - m[2] * m[7]) * k,
        (m[1] * m[5] - m[2] * m[4]) * k,
        -b * k,
        (m[0] * m[8] - m[2] * m[6]) * k,
        -(m[0] * m[5] - m[2] * m[3]) * k,
        d * k,
        -(m[0] * m[7] - m[1] * m[6]) * k,
        (m[0] * m[4] - m[1] * m[3]) * k,
    ]
}

/// Shapes a picture into four corners, given as fractions of it.
pub fn corner_pin(img: &Image, q: [(f32, f32); 4]) -> Image {
    let m = invert3(square_to(q));
    let (w, h) = (img.w as f32, img.h as f32);
    Image::from_fn(img.w, img.h, |x, y| {
        let (x, y) = ((x as f32 + 0.5) / w, (y as f32 + 0.5) / h);
        let k = m[6] * x + m[7] * y + m[8];
        if k <= 1e-6 {
            return [0.0; 4];
        }
        let (u, v) = ((m[0] * x + m[1] * y + m[2]) / k, (m[3] * x + m[4] * y + m[5]) / k);
        img.sample(u * w, v * h, Beyond::Clear)
    })
}

/// How far to blur an alpha, and the level and half-width of the new edge in it. A blurred alpha
/// crosses one half at the old edge; another level moves the edge.
pub fn spread_of(by: f32) -> (f64, f32, f32) {
    let sigma = by.abs() as f64 * 0.8 + 0.3;
    (sigma, if by > 0.0 { 0.12 } else { 0.88 }, 0.35 / (sigma as f32 + 0.5))
}

/// Grows (positive) or shrinks the alpha by some pixels.
pub fn spread_alpha(img: &mut Image, by: f32) {
    if by.abs() < 0.05 {
        return;
    }
    let (sigma, level, width) = spread_of(by);
    let mut soft = Image::from_fn(img.w, img.h, |x, y| [img.at(x, y)[3]; 4]);
    blur(&mut soft, sigma);
    let w = img.w;
    img.map(|x, y, p| {
        let a = smooth(level - width, level + width, soft.px[y * w + x][3]);
        let c = straight(p);
        [c[0] * a, c[1] * a, c[2] * a, a]
    });
}

fn average(n: usize, f: impl Fn(f32) -> Px) -> Px {
    let mut s = [0.0; 4];
    for i in 0..n {
        let p = f((i as f32 + 0.5) / n as f32);
        (0..4).for_each(|c| s[c] += p[c]);
    }
    s.map(|v| v / n as f32)
}

/// Applies one effect.
pub fn apply(img: &Image, e: &Effect, m: &mut Moment) -> Image {
    let v = |i: usize| e.at(i, m.frame) as f32;
    let color = |i: usize| [v(i), v(i + 1), v(i + 2)];
    let on = |i: usize| v(i) > 0.5;
    let (w, h) = (img.w, img.h);
    let (wf, hf) = (w as f32, h as f32);
    // Lengths are given for a 1080-line picture.
    let px = hf / 1080.0;
    let point = |i: usize| (v(i) * wf, v(i + 1) * hf);
    let turn = |i: usize| v(i).to_radians().sin_cos();
    let time = m.frame as f32 / m.fps.max(1.0) as f32;
    let mut out = img.clone();
    match e.kind {
        EffectKind::GaussianBlur => blur(&mut out, (v(0) * px / 2.0) as f64),
        EffectKind::DirectionalBlur => {
            let (s, c) = turn(1);
            let len = v(0) * px;
            let n = (len.ceil() as usize).clamp(1, 64);
            return img.warp_avg(n, |x, y, t| (x + (t - 0.5) * len * c, y + (t - 0.5) * len * s));
        }
        EffectKind::ZoomBlur => {
            let (cx, cy) = point(1);
            let k = v(0);
            return img.warp_avg(32, |x, y, t| {
                let z = 1.0 + (t - 0.5) * k;
                (cx + (x - cx) * z, cy + (y - cy) * z)
            });
        }
        EffectKind::LensBlur => {
            let (r, bright) = (v(0) * px, v(1));
            if r < 0.3 {
                return out;
            }
            let n = ((r * r * 0.8) as usize).clamp(16, 96);
            // Points of a sunflower fill a disc evenly.
            let disc: Vec<(f32, f32)> = (0..n)
                .map(|i| {
                    let (a, d) = (i as f32 * 2.399_963, ((i as f32 + 0.5) / n as f32).sqrt() * r);
                    (a.cos() * d, a.sin() * d)
                })
                .collect();
            return Image::from_fn(w, h, |x, y| {
                let (mut s, mut total) = ([0.0; 4], 0.0);
                for (dx, dy) in &disc {
                    let p = img.sample(x as f32 + 0.5 + dx, y as f32 + 0.5 + dy, Beyond::Stretch);
                    let k = 1.0 + bright * 8.0 * smooth(0.6, 1.0, luma([p[0], p[1], p[2]]));
                    (0..4).for_each(|c| s[c] += p[c] * k);
                    total += k;
                }
                s.map(|v| v / total)
            });
        }
        EffectKind::TiltShift => {
            let (s, c) = turn(4);
            let (mut a, mut b) = (img.clone(), img.clone());
            let sigma = (v(0) * px / 2.0) as f64;
            blur(&mut a, sigma * 0.4);
            blur(&mut b, sigma);
            let (at, sharp, fall) = (v(1), v(2) / 2.0, v(3));
            out.map(|x, y, p| {
                let (dx, dy) = (x as f32 + 0.5 - wf / 2.0, y as f32 + 0.5 - at * hf);
                let d = (dy * c - dx * s).abs() / hf;
                let t = ((d - sharp) / fall).clamp(0.0, 1.0);
                let i = y * w + x;
                if t < 0.5 { mix_px(p, a.px[i], t * 2.0) } else { mix_px(a.px[i], b.px[i], t * 2.0 - 1.0) }
            });
        }
        EffectKind::Sharpen => {
            let mut soft = img.clone();
            blur(&mut soft, (v(1) * px) as f64);
            let k = v(0);
            out.map(|x, y, p| {
                let s = soft.px[y * w + x];
                [p[0] + (p[0] - s[0]) * k, p[1] + (p[1] - s[1]) * k, p[2] + (p[2] - s[2]) * k, p[3]]
                    .map(|v| v.max(0.0))
            });
        }
        EffectKind::Denoise => {
            let r = (v(1) * px.max(0.4)).round().clamp(1.0, 8.0) as i64;
            let (sy, sc) = (0.004 + v(0) * 0.12, 0.004 + v(2) * 0.2);
            let ycc = |p: Px| {
                let y = luma([p[0], p[1], p[2]]);
                [y, p[2] - y, p[0] - y, p[3]]
            };
            let src = Image::from_fn(w, h, |x, y| ycc(img.at(x, y)));
            let space = 1.0 / (r * r) as f32;
            return Image::from_fn(w, h, |x, y| {
                let c = src.at(x, y);
                let (mut s, mut kl, mut kc) = ([0.0f32; 3], 0.0f32, 0.0f32);
                for j in -r..=r {
                    for i in -r..=r {
                        let q = src.near(x as i64 + i, y as i64 + j);
                        let near = (-((i * i + j * j) as f32) * space).exp();
                        let dl = (q[0] - c[0]) / sy;
                        let dc = ((q[1] - c[1]).powi(2) + (q[2] - c[2]).powi(2)) / (sc * sc);
                        let wl = near * (-dl * dl).exp();
                        let wc = near * (-dc - dl * dl * 0.25).exp();
                        s[0] += q[0] * wl;
                        s[1] += q[1] * wc;
                        s[2] += q[2] * wc;
                        kl += wl;
                        kc += wc;
                    }
                }
                let (y, b, r) = (s[0] / kl, s[1] / kc, s[2] / kc);
                let (red, blue) = (r + y, b + y);
                [red, (y - 0.2126 * red - 0.0722 * blue) / 0.7152, blue, c[3]]
            });
        }
        EffectKind::Glow => {
            let (t, k, tint) = (v(0), v(2), color(3));
            let mut light = Image::from_fn(w, h, |x, y| {
                let p = img.at(x, y);
                let g = smooth(t, t + 0.25, luma([p[0], p[1], p[2]]));
                p.map(|v| v * g)
            });
            // A narrow and a wide halo together look like light, one alone like fog.
            let sigma = (v(1) * px / 2.0) as f64;
            let mut wide = light.clone();
            blur(&mut light, sigma * 0.35);
            blur(&mut wide, sigma);
            out.map(|x, y, p| {
                let (a, b) = (light.px[y * w + x], wide.px[y * w + x]);
                let g = |c: usize| (a[c] * 0.5 + b[c] * 0.5) * k * tint[c];
                let a = (p[3] + (a[3] + b[3]) * 0.5 * k).min(1.0);
                [screen(p[0], g(0)), screen(p[1], g(1)), screen(p[2], g(2)), a.max(p[3])]
            });
        }
        EffectKind::LightRays => {
            let (t, len, k) = (v(0), v(1), v(2));
            let (cx, cy) = point(3);
            let light = Image::from_fn(w, h, |x, y| {
                let p = img.at(x, y);
                let g = smooth(t, t + 0.2, luma([p[0], p[1], p[2]]));
                p.map(|v| v * g)
            });
            out.map(|x, y, p| {
                let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
                let r = average(48, |t| {
                    let z = 1.0 - t * len;
                    light.sample(cx + (x - cx) * z, cy + (y - cy) * z, Beyond::Clear).map(|v| v * (1.0 - t))
                });
                [screen(p[0], r[0] * 2.0 * k), screen(p[1], r[1] * 2.0 * k), screen(p[2], r[2] * 2.0 * k), p[3]]
            });
        }
        EffectKind::LensFlare => {
            let (k, size, tint) = (v(0), v(1), color(4));
            let (sx, sy) = point(2);
            out.map(|x, y, p| {
                let f = flare(x as f32 + 0.5, y as f32 + 0.5, (sx, sy), (wf, hf), size, tint);
                [screen(p[0], f[0] * k), screen(p[1], f[1] * k), screen(p[2], f[2] * k), p[3]]
            });
        }
        EffectKind::Vignette => {
            let (amount, size, soft) = (v(0), v(1), v(2));
            let diagonal = (wf * wf + hf * hf).sqrt() / 2.0;
            out.map(|x, y, p| {
                let d = (x as f32 + 0.5 - wf / 2.0).hypot(y as f32 + 0.5 - hf / 2.0) / diagonal;
                let k = 1.0 - amount * smooth(size - soft / 2.0, size + soft / 2.0, d);
                [p[0] * k, p[1] * k, p[2] * k, p[3]]
            });
        }
        EffectKind::Invert => out.map_color(|c| c.map(|x| lerp(x, 1.0 - x, v(0)))),
        EffectKind::BlackWhite => out.map_color(|c| {
            let y = c[0] * v(1) + c[1] * v(2) + c[2] * v(3);
            c.map(|x| lerp(x, y, v(0)))
        }),
        EffectKind::Duotone => {
            let (k, a, b) = (v(0), color(1), color(4));
            out.map_color(|c| {
                let y = luma(c).clamp(0.0, 1.0);
                std::array::from_fn(|i| lerp(c[i], lerp(a[i], b[i], y), k))
            });
        }
        EffectKind::ColorReplace => {
            let (from, to) = (hsv(color(0)), hsv(color(3)));
            let (tol, soft) = (v(6), v(7));
            out.map_color(|c| {
                let (h, s, val) = hsv(c);
                let dh = ((h - from.0 + 1.5).rem_euclid(1.0) - 0.5).abs() * 2.0;
                let d = dh + (s - from.1).abs() * 0.35 + (1.0 - (s / 0.15).min(1.0));
                let k = 1.0 - smooth(tol, tol + soft.max(0.001), d);
                if k <= 0.0 {
                    return c;
                }
                let n = from_hsv((h + to.0 - from.0).rem_euclid(1.0), (s * to.1 / from.1.max(0.05)).min(1.0), val * to.2 / from.2.max(0.05));
                std::array::from_fn(|i| lerp(c[i], n[i], k))
            });
        }
        EffectKind::ColorSpace => {
            let table = SpaceTable::new(v(0) as usize, v(1) as usize, v(2));
            out.map_color(|c| table.apply(c));
        }
        EffectKind::ChannelMixer => out.map_color(|c| {
            std::array::from_fn(|i| c[0] * v(i * 3) + c[1] * v(i * 3 + 1) + c[2] * v(i * 3 + 2))
        }),
        EffectKind::ChromaKey => {
            let (hue, tol, soft, spill) = (v(0) / 360.0, v(1) / 360.0, v(2) / 360.0, v(3));
            out.map(|_, _, p| {
                let c = straight(p);
                let (h, s, _) = hsv(c);
                let d = ((h - hue + 1.5).rem_euclid(1.0) - 0.5).abs();
                // Grey pixels have no hue; let them through gradually.
                let near = 1.0 - smooth(tol, tol + soft.max(1e-4), d);
                let a = p[3] * (1.0 - near * smooth(0.12, 0.35, s));
                let reach = 1.0 - smooth(tol, tol + soft + 20.0 / 360.0, d);
                let (y, k) = (luma(c), spill * reach);
                [lerp(c[0], y, k) * a, lerp(c[1], y, k) * a, lerp(c[2], y, k) * a, a]
            });
            spread_alpha(&mut out, -v(4) * px);
            soften_alpha(&mut out, v(5) * px);
        }
        EffectKind::LumaKey => {
            let (lo, hi, soft) = (v(0), v(1), v(2).max(1e-4));
            let inv = on(3);
            out.map(|_, _, p| {
                let y = luma(straight(p));
                let k = smooth(lo - soft, lo, y) * (1.0 - smooth(hi, hi + soft, y));
                let k = if inv { 1.0 - k } else { k };
                p.map(|v| v * k)
            });
        }
        EffectKind::Mosaic => {
            let b = (v(0) * px).max(1.0);
            let size = |i: usize| (i as f32 / b).floor() * b;
            // The mean of each block, from a copy whose pixels are the blocks.
            let small = blocks(img, b);
            out.map(|x, y, _| {
                let (i, j) = ((size(x) / b).round() as usize, (size(y) / b).round() as usize);
                small.at(i.min(small.w - 1), j.min(small.h - 1))
            });
        }
        EffectKind::FilmGrain => {
            let k = v(0) * 0.36;
            let cell = (v(1) * px).max(0.75);
            let col = on(2);
            let f = m.frame;
            out.map(|x, y, p| {
                let (gx, gy) = (x as f32 / cell, y as f32 / cell);
                let y0 = luma([p[0], p[1], p[2]]);
                let k = k * (0.35 + 2.6 * (y0 * (1.0 - y0)).max(0.0)) * p[3];
                let g = |c: i64| (noise(gx, gy, (f * 7 + c * 1013) as f32) + noise(gx, gy, (f * 7 + c * 1013 + 3) as f32) - 1.0) * 1.6;
                let a = g(0);
                let (b, c) = if col { (g(1), g(2)) } else { (a, a) };
                [(p[0] + a * k).max(0.0), (p[1] + b * k).max(0.0), (p[2] + c * k).max(0.0), p[3]]
            });
        }
        EffectKind::Posterize => {
            let n = (v(0).round() - 1.0).max(1.0);
            out.map_color(|c| c.map(|x| (x * n).round() / n));
        }
        EffectKind::Emboss => {
            let (s, c) = turn(1);
            let (k, mix) = (v(0), v(2));
            let d = px.max(0.75);
            out.map(|x, y, p| {
                let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
                let a = img.sample(x - c * d, y - s * d, Beyond::Stretch);
                let b = img.sample(x + c * d, y + s * d, Beyond::Stretch);
                let g = (0.5 + (luma([b[0], b[1], b[2]]) - luma([a[0], a[1], a[2]])) * k).clamp(0.0, 1.0) * p[3];
                [lerp(p[0], g, mix), lerp(p[1], g, mix), lerp(p[2], g, mix), p[3]]
            });
        }
        EffectKind::EdgeDetect => {
            let (k, keep, inv) = (v(0), on(1), on(2));
            let y0 = |x: i64, y: i64| {
                let p = img.near(x, y);
                luma([p[0], p[1], p[2]])
            };
            out.map(|x, y, p| {
                let (x, y) = (x as i64, y as i64);
                let gx = y0(x + 1, y - 1) + 2.0 * y0(x + 1, y) + y0(x + 1, y + 1) - y0(x - 1, y - 1) - 2.0 * y0(x - 1, y) - y0(x - 1, y + 1);
                let gy = y0(x - 1, y + 1) + 2.0 * y0(x, y + 1) + y0(x + 1, y + 1) - y0(x - 1, y - 1) - 2.0 * y0(x, y - 1) - y0(x + 1, y - 1);
                let g = (gx.hypot(gy) * k).min(1.0);
                let g = if inv { 1.0 - g } else { g };
                if keep { [p[0] * g, p[1] * g, p[2] * g, p[3]] } else { [g * p[3], g * p[3], g * p[3], p[3]] }
            });
        }
        EffectKind::Sketch => {
            let (k, col) = (v(1), on(2));
            let mut soft = Image::from_fn(w, h, |x, y| {
                let p = img.at(x, y);
                [luma(straight(p)); 4]
            });
            blur(&mut soft, (v(0) * px) as f64);
            out.map(|x, y, p| {
                let c = straight(p);
                let l = luma(c);
                let g = (l / soft.px[y * w + x][0].max(0.02)).clamp(0.0, 1.0).powf(k);
                let o = if col { c.map(|v| (v / l.max(0.05) * 0.5 + 0.5).min(1.0) * g) } else { [g; 3] };
                [o[0] * p[3], o[1] * p[3], o[2] * p[3], p[3]]
            });
        }
        EffectKind::Halftone => {
            let size = (v(0) * px).max(2.0);
            let col = on(2);
            let base = v(1);
            let dots = |x: f32, y: f32, angle: f32, c: &dyn Fn(Px) -> f32| -> f32 {
                let (s, k) = angle.to_radians().sin_cos();
                let (u, v) = (x * k + y * s, -x * s + y * k);
                let (cu, cv) = (((u / size).floor() + 0.5) * size, ((v / size).floor() + 0.5) * size);
                let p = img.sample(cu * k - cv * s, cu * s + cv * k, Beyond::Stretch);
                // Dark areas make big dots.
                let r = (1.0 - c(p).clamp(0.0, 1.0)).sqrt() * size * 0.72;
                let d = (u - cu).hypot(v - cv);
                ((d - r) + 0.5).clamp(0.0, 1.0)
            };
            out.map(|x, y, p| {
                let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
                let c = if col {
                    [dots(x, y, base + 15.0, &|p| p[0]), dots(x, y, base + 75.0, &|p| p[1]), dots(x, y, base, &|p| p[2])]
                } else {
                    [dots(x, y, base, &|p| luma([p[0], p[1], p[2]])); 3]
                };
                [c[0] * p[3], c[1] * p[3], c[2] * p[3], p[3]]
            });
        }
        EffectKind::OldTv => {
            let (lines, size, bend, glow) = (v(0), (v(1) * px).max(1.0), v(2), v(3));
            let mut soft = img.clone();
            blur(&mut soft, (8.0 * px) as f64);
            return Image::from_fn(w, h, |x, y| {
                let (nx, ny) = ((x as f32 + 0.5) / wf * 2.0 - 1.0, (y as f32 + 0.5) / hf * 2.0 - 1.0);
                let (ux, uy) = (nx * (1.0 + bend * ny * ny), ny * (1.0 + bend * nx * nx));
                let (sx, sy) = ((ux + 1.0) / 2.0 * wf, (uy + 1.0) / 2.0 * hf);
                let edge = ((1.0 - ux.abs()).min(1.0 - uy.abs()) * hf / 2.0 + 0.5).clamp(0.0, 1.0);
                let p = img.sample(sx, sy, Beyond::Stretch);
                let g = soft.sample(sx, sy, Beyond::Stretch);
                let line = 1.0 - lines * (0.5 - 0.5 * (sy / size * std::f32::consts::TAU).cos());
                // The mask of a tube: red, green and blue stripes side by side.
                let t = (sx / size * 0.75).rem_euclid(3.0);
                let mask = |c: f32| 1.0 - lines * 0.35 * smooth(0.4, 1.2, (t - c - 0.5).abs().min(3.0 - (t - c - 0.5).abs()));
                let o = |c: usize| screen(p[c] * line * mask(c as f32), g[c] * glow * 0.6) * edge;
                [o(0), o(1), o(2), p[3].max(0.0) * edge]
            });
        }
        EffectKind::Vhs => {
            let (k, bleed, grain, track) = (v(0), v(1) * px * v(0), v(2), v(3) * v(0));
            let f = m.frame;
            // Colour was recorded much coarser than brightness.
            let mut chroma = img.clone();
            blur_xy(&mut chroma, (bleed * 0.6) as f64, (1.2 * px * k) as f64);
            let mut sharp = img.clone();
            blur_xy(&mut sharp, (1.6 * px * k) as f64, 0.0);
            return Image::from_fn(w, h, |x, y| {
                let row = y as f32 / px.max(0.1);
                let shake = (noise(row / 9.0, f as f32 * 0.9, 3.0) - 0.5) * 7.0 * px * k;
                // The torn band that wanders up the picture.
                let at = ((f as f32 * 0.011).fract() * 1.3 - 0.15) * hf;
                let band = track * (1.0 - smooth(0.0, 0.05 * hf, (y as f32 - at).abs()));
                let tear = band * (noise(row / 2.0, f as f32, 9.0) - 0.3) * 90.0 * px;
                let sx = x as f32 + 0.5 + shake + tear;
                let sy = y as f32 + 0.5;
                let a = sharp.sample(sx, sy, Beyond::Stretch);
                let c = chroma.sample(sx - bleed * 0.5, sy, Beyond::Stretch);
                let (ya, yc) = (luma([a[0], a[1], a[2]]), luma([c[0], c[1], c[2]]));
                let n = (hash(x as i64 / 2, y as i64, f) - 0.5) * grain * 0.28 + band * (hash(x as i64 / 6, y as i64, f + 77) * 0.7);
                let o = |i: usize| (lerp(a[i], ya + (c[i] - yc) * 0.95, k) + n * a[3]).max(0.0);
                [o(0), o(1), o(2), a[3]]
            });
        }
        EffectKind::Glitch => {
            let (k, size, split) = (v(0), (v(1) * px).max(2.0), v(2) * px);
            let step = (time * v(3)).floor() as i64;
            return Image::from_fn(w, h, |x, y| {
                let row = ((y as f32 + 0.5) / size).floor() as i64;
                let hit = hash(row, step, 1) < k * 0.55;
                let fine = hash(y as i64 / 3, step, 5) < k * 0.08;
                let dx = if hit || fine { (hash(row, step, 2) - 0.5) * wf * 0.25 * k } else { 0.0 };
                let s = if hit { split } else { split * 0.25 * k };
                let (x, y) = (x as f32 + 0.5 + dx, y as f32 + 0.5);
                let g = img.sample(x, y, Beyond::Repeat);
                let r = img.sample(x + s, y, Beyond::Repeat);
                let b = img.sample(x - s, y, Beyond::Repeat);
                [r[0], g[1], b[2], g[3]]
            });
        }
        EffectKind::FilmDamage => {
            let (scratch, dust, flicker, jitter) = (v(0), v(1), v(2), v(3) * px);
            let f = m.frame;
            let shift = ((hash(f, 1, 1) - 0.5) * jitter, (hash(f, 2, 1) - 0.5) * jitter * 1.6);
            let light = 1.0 + (hash(f, 3, 1) - 0.5) * flicker * 0.5;
            let lines: Vec<(f32, f32, f32)> = (0..7)
                .filter(|i| hash(*i, f / 9, 21) < scratch * 0.8)
                .map(|i| {
                    let x = (hash(i, f / 9, 22) + (hash(i, f, 23) - 0.5) * 0.004) * wf;
                    (x, (0.6 + hash(i, f, 24)) * px, if hash(i, 0, 25) > 0.3 { 0.45 } else { -0.5 })
                })
                .collect();
            let specks: Vec<(f32, f32, f32, f32)> = (0..26)
                .filter(|i| hash(*i, f, 31) < dust * 0.7)
                .map(|i| {
                    let r = (1.0 + hash(i, f, 34).powi(3) * 9.0) * px;
                    (hash(i, f, 32) * wf, hash(i, f, 33) * hf, r, if hash(i, f, 35) > 0.5 { 0.8 } else { -0.8 })
                })
                .collect();
            return Image::from_fn(w, h, |x, y| {
                let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
                let p = img.sample(x + shift.0, y + shift.1, Beyond::Stretch);
                let mut add = 0.0;
                for (lx, r, k) in &lines {
                    add += k * (1.0 - ((x - lx).abs() / r).min(1.0));
                }
                for (sx, sy, r, k) in &specks {
                    let d = (x - sx).hypot((y - sy) * 1.3) / r;
                    if d < 1.6 {
                        add += k * (1.0 - smooth(0.6, 1.2 + 0.4 * noise(x / r, y / r, *sx), d));
                    }
                }
                [p[0] * light + add * p[3], p[1] * light + add * p[3], p[2] * light + add * p[3], p[3]].map(|v| v.max(0.0))
            });
        }
        EffectKind::Letterbox => {
            let c = color(1);
            let (bx, by) = bars(wf, hf, v(0));
            out.map(|x, y, p| {
                let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
                let inside = ((x - bx).min(wf - bx - x) + 0.5).clamp(0.0, 1.0) * ((y - by).min(hf - by - y) + 0.5).clamp(0.0, 1.0);
                mix_px([c[0], c[1], c[2], 1.0], p, inside)
            });
        }
        EffectKind::DropShadow => {
            let (s, c) = turn(1);
            let (dx, dy) = (v(0) * px * c, v(0) * px * s);
            let (k, tint) = (v(3), color(4));
            let mut shade = Image::from_fn(w, h, |x, y| [img.at(x, y)[3]; 4]);
            blur(&mut shade, (v(2) * px / 2.0) as f64);
            out.map(|x, y, p| {
                let a = shade.sample(x as f32 + 0.5 - dx, y as f32 + 0.5 - dy, Beyond::Clear)[3] * k;
                over([tint[0] * a, tint[1] * a, tint[2] * a, a], p, BlendMode::Normal)
            });
        }
        EffectKind::Outline => {
            let (k, tint) = (v(1), color(2));
            let mut wide = img.clone();
            spread_alpha(&mut wide, v(0) * px);
            out.map(|x, y, p| {
                let a = wide.px[y * w + x][3].max(p[3]) * k;
                over([tint[0] * a, tint[1] * a, tint[2] * a, a], p, BlendMode::Normal)
            });
        }
        EffectKind::RoundCorners => {
            let r = (v(0) * px).min(wf.min(hf) / 2.0);
            let soft = (v(1) * px).max(1.0);
            out.map(|x, y, p| {
                let (dx, dy) = ((x as f32 + 0.5 - wf / 2.0).abs() - wf / 2.0 + r, (y as f32 + 0.5 - hf / 2.0).abs() - hf / 2.0 + r);
                let d = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - r;
                let k = (0.5 - d / soft).clamp(0.0, 1.0);
                p.map(|v| v * k)
            });
        }
        EffectKind::LensDistortion => {
            let (k, zoom) = (v(0), v(1));
            let (cx, cy) = (wf / 2.0, hf / 2.0);
            let r = cx.hypot(cy);
            return img.warp(Beyond::Clear, |x, y| {
                let (dx, dy) = ((x - cx) / zoom, (y - cy) / zoom);
                let d = (dx * dx + dy * dy) / (r * r);
                let f = 1.0 + k * d;
                (cx + dx * f, cy + dy * f)
            });
        }
        EffectKind::ChromaticAberration => {
            let (k, radial) = (v(0) * px, on(1));
            let (s, c) = turn(2);
            let (cx, cy) = (wf / 2.0, hf / 2.0);
            return Image::from_fn(w, h, |x, y| {
                let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
                let (dx, dy) = if radial { ((x - cx) / cx * k, (y - cy) / cx * k) } else { (c * k, s * k) };
                let p = img.sample(x, y, Beyond::Stretch);
                let r = img.sample(x - dx, y - dy, Beyond::Stretch);
                let b = img.sample(x + dx, y + dy, Beyond::Stretch);
                [r[0], p[1], b[2], p[3]]
            });
        }
        EffectKind::Wave => {
            let (a, len, sp) = (v(0) * px, (v(1) * px).max(1.0), v(2));
            let (s, c) = turn(3);
            return img.warp(Beyond::Mirror, |x, y| {
                let d = (((x * c + y * s) / len + time * sp) * std::f32::consts::TAU).sin() * a;
                (x - s * d, y + c * d)
            });
        }
        EffectKind::Ripple => {
            let (a, len, sp) = (v(0) * px, (v(1) * px).max(1.0), v(2));
            let (cx, cy) = point(3);
            return img.warp(Beyond::Mirror, |x, y| {
                let (dx, dy) = (x - cx, y - cy);
                let r = dx.hypot(dy).max(1e-3);
                let d = ((r / len - time * sp) * std::f32::consts::TAU).sin() * a * (-r / hf).exp();
                (x + dx / r * d, y + dy / r * d)
            });
        }
        EffectKind::Swirl => {
            let (angle, r) = (v(0).to_radians(), v(1) * hf);
            let (cx, cy) = point(2);
            return img.warp(Beyond::Stretch, |x, y| {
                let (dx, dy) = (x - cx, y - cy);
                let t = (1.0 - dx.hypot(dy) / r).max(0.0);
                let (s, c) = (angle * t * t).sin_cos();
                (cx + dx * c - dy * s, cy + dx * s + dy * c)
            });
        }
        EffectKind::Bulge => {
            let (k, r) = (v(0), v(1) * hf);
            let (cx, cy) = point(2);
            return img.warp(Beyond::Stretch, |x, y| {
                let (dx, dy) = (x - cx, y - cy);
                let d = (dx.hypot(dy) / r).min(1.0);
                let f = 1.0 - k * (1.0 - d * d).powi(2) * 0.9;
                (cx + dx * f, cy + dy * f)
            });
        }
        EffectKind::Mirror => {
            let (side, at) = (v(0) as i32, v(1));
            return img.warp(Beyond::Stretch, |x, y| match side {
                0 => (if x > at * wf { 2.0 * at * wf - x } else { x }, y),
                1 => (if x < at * wf { 2.0 * at * wf - x } else { x }, y),
                2 => (x, if y > at * hf { 2.0 * at * hf - y } else { y }),
                _ => (x, if y < at * hf { 2.0 * at * hf - y } else { y }),
            });
        }
        EffectKind::Kaleidoscope => {
            let part = std::f32::consts::TAU / v(0).round().max(1.0);
            let (rot, zoom) = (v(1).to_radians(), v(2));
            let (cx, cy) = point(3);
            return img.warp(Beyond::Mirror, |x, y| {
                let (dx, dy) = ((x - wf / 2.0) / zoom, (y - hf / 2.0) / zoom);
                let a = (dy.atan2(dx) + rot).rem_euclid(part);
                let a = if a > part / 2.0 { part - a } else { a };
                let (s, c) = a.sin_cos();
                let r = dx.hypot(dy);
                (cx + r * c, cy + r * s)
            });
        }
        EffectKind::CornerPin => {
            return corner_pin(img, [(v(0), v(1)), (v(2), v(3)), (v(4), v(5)), (v(6), v(7))]);
        }
        EffectKind::CameraShake => {
            let (dx, dy, angle, zoom) = shake(time, v(0) * px, v(1), v(2), on(3), (wf, hf));
            let (s, c) = angle.sin_cos();
            return img.warp(Beyond::Mirror, |x, y| {
                let (x, y) = ((x - wf / 2.0) / zoom, (y - hf / 2.0) / zoom);
                (x * c - y * s + wf / 2.0 + dx, x * s + y * c + hf / 2.0 + dy)
            });
        }
        EffectKind::Tile => {
            let (nx, ny) = (v(0), v(1));
            let b = if on(2) { Beyond::Mirror } else { Beyond::Repeat };
            return Image::from_fn(w, h, |x, y| {
                // Several samples per pixel: the picture gets much smaller.
                let mut s = [0.0; 4];
                for (a, c) in [(0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)] {
                    let p = img.sample((x as f32 + a) * nx, (y as f32 + c) * ny, b);
                    (0..4).for_each(|i| s[i] += p[i] * 0.25);
                }
                s
            });
        }
        EffectKind::Echo => {
            let (n, apart, decay, how) = (v(0).round() as i64, v(1).round() as i64, v(2), v(3) as i32);
            let (mut total, mut k) = (1.0f32, 1.0f32);
            for i in 1..=n {
                k *= decay;
                let Some(o) = (m.other)(-i * apart).filter(|o| (o.w, o.h) == (w, h)) else { break };
                total += k;
                out.map(|x, y, p| {
                    let q = o.px[y * w + x];
                    std::array::from_fn(|c| match how {
                        1 => p[c].max(q[c] * k),
                        2 => p[c] + q[c] * k,
                        _ => p[c] + q[c] * k,
                    })
                });
            }
            if how == 0 {
                out.map(|_, _, p| p.map(|v| v / total));
            }
        }
        EffectKind::FrameBlend => {
            let n = v(0).round() as i64;
            let mut count = 1.0;
            for i in 1..n {
                let Some(o) = (m.other)(-i).filter(|o| (o.w, o.h) == (w, h)) else { break };
                out.map(|x, y, p| {
                    let q = o.px[y * w + x];
                    std::array::from_fn(|c| p[c] + q[c])
                });
                count += 1.0;
            }
            out.map(|_, _, p| p.map(|v| v / count));
        }
        EffectKind::Stutter => {
            let back = m.frame.rem_euclid((v(0).round() as i64).max(1));
            if back > 0 {
                return (m.other)(-back).unwrap_or(out);
            }
        }
        EffectKind::Strobe => {
            let (every, len) = ((v(0).round() as i64).max(1), v(1).round() as i64);
            if m.frame.rem_euclid(every) < len {
                let (c, k) = (color(2), v(5));
                out.map(|_, _, p| mix_px(p, [c[0] * p[3], c[1] * p[3], c[2] * p[3], p[3]], k));
            }
        }
    }
    out
}

/// Movement of a hand-held camera: x, y, radians and the zoom that hides the border.
pub fn shake(t: f32, amount: f32, degrees: f32, speed: f32, fill: bool, size: (f32, f32)) -> (f32, f32, f32, f32) {
    let n = |k: f32| (clouds(t * speed, k, 0.0, 2.0) - 0.5) * 2.0;
    let (dx, dy, a) = (n(1.7) * amount, n(5.3) * amount, n(9.1) * degrees.to_radians());
    let zoom = if fill {
        1.0 + 2.0 * amount / size.1.min(size.0).max(1.0) + (degrees.to_radians().sin().abs()) * size.0 / size.1.max(1.0)
    } else {
        1.0
    };
    (dx, dy, a, zoom)
}

/// Width of the bars at the sides and at top and bottom that leave a picture of an aspect.
pub fn bars(w: f32, h: f32, aspect: f32) -> (f32, f32) {
    if aspect <= 0.0 {
        return (0.0, 0.0);
    }
    if w / h > aspect { ((w - h * aspect) / 2.0, 0.0) } else { (0.0, (h - w / aspect) / 2.0) }
}

/// Light over light without going past white too soon; values above 1 stay additive.
pub fn screen(a: f32, b: f32) -> f32 {
    if a >= 1.0 { a + b * 0.0 } else { a + b * (1.0 - a).max(0.0) }
}

/// Colour of a lens flare at a pixel.
pub fn flare(x: f32, y: f32, s: (f32, f32), size: (f32, f32), k: f32, tint: [f32; 3]) -> [f32; 3] {
    let h = size.1;
    let (cx, cy) = (size.0 / 2.0, size.1 / 2.0);
    let d = (x - s.0).hypot(y - s.1) / h / k;
    let mut o = [0.0f32; 3];
    let mut add = |v: f32, c: [f32; 3]| (0..3).for_each(|i| o[i] += v * c[i]);
    add((-d * d * 260.0).exp() * 1.4 + 0.045 / (d + 0.05), tint);
    // A streak and a ring.
    add((-((y - s.1) / h / k).abs() * 90.0).exp() * (-((x - s.0) / h / k).abs() * 2.2).exp() * 0.5, [0.5, 0.7, 1.0]);
    add((-((d - 0.33) * 34.0).powi(2)).exp() * 0.12, [0.9, 0.6, 0.4]);
    // Ghosts on the line through the middle.
    for (t, r, v, c) in [
        (0.45, 0.035, 0.13, [0.4, 0.9, 0.6]),
        (0.8, 0.06, 0.08, [0.9, 0.6, 0.3]),
        (1.35, 0.09, 0.09, [0.4, 0.5, 1.0]),
        (1.75, 0.045, 0.14, [1.0, 0.5, 0.6]),
        (2.2, 0.15, 0.05, [0.5, 0.9, 1.0]),
    ] {
        let (gx, gy) = (s.0 + (cx - s.0) * t, s.1 + (cy - s.1) * t);
        let g = (x - gx).hypot(y - gy) / h / k;
        add(v * (1.0 - smooth(r * 0.85, r, g)) * (0.55 + 0.45 * g / r), c);
    }
    o
}

fn from_hsv(h: f32, s: f32, v: f32) -> [f32; 3] {
    let f = |n: f32| {
        let k = (n + h * 6.0).rem_euclid(6.0);
        v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
    };
    [f(5.0), f(3.0), f(1.0)]
}

fn soften_alpha(img: &mut Image, radius: f32) {
    if radius < 0.1 {
        return;
    }
    let mut soft = Image::from_fn(img.w, img.h, |x, y| [img.at(x, y)[3]; 4]);
    blur(&mut soft, (radius / 2.0) as f64);
    let w = img.w;
    img.map(|x, y, p| {
        // Only inwards, so no background colour comes back.
        let a = p[3].min(smooth(0.25, 1.0, soft.px[y * w + x][3]));
        let c = straight(p);
        [c[0] * a, c[1] * a, c[2] * a, a]
    });
}

/// Means of square blocks.
fn blocks(img: &Image, b: f32) -> Image {
    let (w, h) = ((img.w as f32 / b).ceil().max(1.0) as usize, (img.h as f32 / b).ceil().max(1.0) as usize);
    Image::from_fn(w, h, |i, j| {
        let (x0, x1) = ((i as f32 * b).round() as usize, (((i + 1) as f32 * b).round() as usize).min(img.w));
        let (y0, y1) = ((j as f32 * b).round() as usize, (((j + 1) as f32 * b).round() as usize).min(img.h));
        let (mut s, mut n) = ([0.0; 4], 0.0f32);
        for y in y0..y1 {
            for p in &img.px[y * img.w + x0.min(img.w)..y * img.w + x1] {
                (0..4).for_each(|c| s[c] += p[c]);
                n += 1.0;
            }
        }
        s.map(|v| v / n.max(1.0))
    })
}

/// A camera's colours to Rec.709, prepared for many pixels.
pub struct SpaceTable {
    curve: Vec<f32>,
    matrix: [[f32; 3]; 3],
    tone: Vec<f32>,
    neutral: bool,
}

/// Linear light above this is white in every tone curve.
const BRIGHTEST: f32 = 64.0;

impl SpaceTable {
    pub fn new(space: usize, tone: usize, exposure: f32) -> Self {
        let s = Space::ALL[space.min(Space::ALL.len() - 1)];
        let k = (exposure as f64).exp2();
        let n = 4096;
        Self {
            curve: (0..=n).map(|i| (s.to_linear(i as f64 / n as f64) * k) as f32).collect(),
            matrix: s.to_rec709().map(|r| r.map(|v| v as f32)),
            // Spaced by the fourth root: fine steps in the dark.
            tone: (0..=n).map(|i| tone_map((i as f64 / n as f64).powi(4) * BRIGHTEST as f64, tone) as f32).collect(),
            neutral: s == Space::Rec709 && exposure == 0.0,
        }
    }

    /// The matrix, and both curves one after the other.
    pub fn parts(&self) -> (&[[f32; 3]; 3], Vec<f32>) {
        (&self.matrix, [&self.curve[..], &self.tone[..]].concat())
    }

    pub fn apply(&self, c: [f32; 3]) -> [f32; 3] {
        if self.neutral {
            return c;
        }
        let look = |t: &[f32], x: f32| {
            let x = x.clamp(0.0, 1.0) * (t.len() - 1) as f32;
            let i = (x as usize).min(t.len() - 2);
            lerp(t[i], t[i + 1], x - i as f32)
        };
        let l = c.map(|v| look(&self.curve, v));
        std::array::from_fn(|i| {
            let v = self.matrix[i][0] * l[0] + self.matrix[i][1] * l[1] + self.matrix[i][2] * l[2];
            look(&self.tone, (v.max(0.0) / BRIGHTEST).sqrt().sqrt())
        })
    }
}

impl Image {
    /// The mean of several warps, for blurs along a path; `f` gets the position and 0..1.
    fn warp_avg(&self, n: usize, f: impl Fn(f32, f32, f32) -> (f32, f32) + Sync) -> Self {
        Self::from_fn(self.w, self.h, |x, y| {
            average(n, |t| {
                let (u, v) = f(x as f32 + 0.5, y as f32 + 0.5, t);
                self.sample(u, v, Beyond::Stretch)
            })
        })
    }
}

/// A generated picture. The digits of the countdown are drawn by the caller.
pub fn generate(g: &Generator, w: usize, h: usize, frame: i64, fps: f64) -> Image {
    let v = |i: usize| g.at(i, frame) as f32;
    let color = |i: usize| [v(i), v(i + 1), v(i + 2), 1.0];
    let (wf, hf) = (w as f32, h as f32);
    let px = hf / 1080.0;
    let time = frame as f32 / fps.max(1.0) as f32;
    match g.kind {
        GeneratorKind::Gradient => {
            let (a, b) = (color(2), color(5));
            let (s, c) = v(1).to_radians().sin_cos();
            let (radial, off) = (v(0) > 0.5, v(8));
            let half = (wf * c).abs() / 2.0 + (hf * s).abs() / 2.0;
            Image::from_fn(w, h, |x, y| {
                let (x, y) = (x as f32 + 0.5 - wf / 2.0, y as f32 + 0.5 - hf / 2.0);
                let t = if radial { x.hypot(y) / wf.hypot(hf) * 2.0 } else { (x * c + y * s) / half / 2.0 + 0.5 };
                mix_px(a, b, (t + off).clamp(0.0, 1.0))
            })
        }
        GeneratorKind::ColorBars => {
            const TOP: [[f32; 3]; 7] = [
                [0.75, 0.75, 0.75], [0.75, 0.75, 0.0], [0.0, 0.75, 0.75], [0.0, 0.75, 0.0], [0.75, 0.0, 0.75], [0.75, 0.0, 0.0], [0.0, 0.0, 0.75],
            ];
            Image::from_fn(w, h, |x, y| {
                let (x, y) = ((x as f32 + 0.5) / wf, (y as f32 + 0.5) / hf);
                let i = (x * 7.0) as usize;
                let c = if y < 0.67 {
                    TOP[i.min(6)]
                } else if y < 0.75 {
                    [TOP[6], [0.0; 3], TOP[4], [0.0; 3], TOP[2], [0.0; 3], TOP[0]][i.min(6)]
                } else if y < 0.84 {
                    [x; 3]
                } else {
                    let j = (x * 6.0) as usize;
                    [[0.0, 0.13, 0.3], [1.0; 3], [0.2, 0.0, 0.42], [0.0; 3], [0.0; 3], [0.0; 3]][j.min(5)]
                };
                [c[0], c[1], c[2], 1.0]
            })
        }
        GeneratorKind::Checkerboard => {
            let (s, a, b) = ((v(0) * px).max(1.0), color(1), color(4));
            Image::from_fn(w, h, |x, y| {
                let q = |i: usize| (i as f32 / s).floor() as i64;
                if (q(x) + q(y)) % 2 == 0 { a } else { b }
            })
        }
        GeneratorKind::Grid => {
            let (s, t, a, b) = ((v(0) * px).max(2.0), v(1) * px / 2.0, color(2), color(5));
            Image::from_fn(w, h, |x, y| {
                let d = |i: usize, n: f32| {
                    let u = (i as f32 + 0.5 - n / 2.0).rem_euclid(s);
                    u.min(s - u)
                };
                mix_px(b, a, (t - d(x, wf).min(d(y, hf)) + 0.5).clamp(0.0, 1.0))
            })
        }
        GeneratorKind::Clouds => cloud_picture(w, h, [v(0), v(1), v(2)], time * v(3), color(4), color(7)),
        GeneratorKind::WhiteNoise => {
            let (s, col) = ((v(0) * px).max(1.0), v(1) > 0.5);
            Image::from_fn(w, h, |x, y| {
                let (i, j) = ((x as f32 / s) as i64, (y as f32 / s) as i64);
                let r = hash(i, j, frame);
                if col { [r, hash(i, j, frame + 5000), hash(i, j, frame + 9000), 1.0] } else { [r, r, r, 1.0] }
            })
        }
        GeneratorKind::Countdown => {
            let (c, b) = (color(1), color(4));
            let turn = time.fract();
            Image::from_fn(w, h, |x, y| {
                let (dx, dy) = (x as f32 + 0.5 - wf / 2.0, y as f32 + 0.5 - hf / 2.0);
                let d = dx.hypot(dy) / hf;
                let a = (dx.atan2(-dy) / std::f32::consts::TAU).rem_euclid(1.0);
                let line = |v: f32, r: f32| (1.0 - ((v - r).abs() * hf - 2.0 * px).max(0.0)).clamp(0.0, 1.0);
                let marks = line(d, 0.4).max(line(d, 0.36)).max(line(dx / hf, 0.0)).max(line(dy / hf, 0.0));
                let shade = if a < turn { 0.78 } else { 1.0 };
                let back = [b[0], b[1], b[2], 1.0];
                let base = mix_px(back, c, shade);
                mix_px(base, back, marks)
            })
        }
    }
}

pub fn cloud_picture(w: usize, h: usize, set: [f32; 3], z: f32, low: Px, high: Px) -> Image {
    let px = h as f32 / 1080.0;
    let s = (set[0] * px).max(1.0);
    Image::from_fn(w, h, |x, y| {
        let n = clouds(x as f32 / s, y as f32 / s, z, set[1]);
        mix_px(low, high, ((n - 0.5) * set[2] * 2.0 + 0.5).clamp(0.0, 1.0))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(kind: EffectKind, set: &[(usize, f64)], img: &Image, frame: i64) -> Image {
        let mut e = Effect::new(kind);
        set.iter().for_each(|(i, v)| e.values[*i].base = *v);
        apply(img, &e, &mut Moment { frame, fps: 25.0, other: &mut |_| Some(img.clone()) })
    }

    #[test]
    fn chroma_key_takes_green_and_leaves_skin() {
        let k = |c: Px| run(EffectKind::ChromaKey, &[], &Image::new(2, 2, c), 0).at(0, 0);
        assert!(k([0.12, 0.78, 0.16, 1.0])[3] < 0.001);
        let skin = [0.86, 0.67, 0.55, 1.0];
        assert!(k(skin).iter().zip(skin).all(|(a, b)| (a - b).abs() < 1e-4));
    }

    #[test]
    fn every_effect_runs_on_any_size_and_stays_finite() {
        for k in EffectKind::ALL {
            for (w, h) in [(1, 1), (3, 1), (1, 7), (17, 5), (64, 36)] {
                let i = Image::from_fn(w, h, |x, y| [x as f32 / 64.0, 0.4, y as f32 / 36.0, 1.0]);
                for f in [0, 3] {
                    let o = run(*k, &[], &i, f);
                    assert_eq!((o.w, o.h), (w, h), "{k:?}");
                    assert!(o.px.iter().flatten().all(|v| v.is_finite()), "{k:?}");
                }
            }
        }
    }

    #[test]
    fn neutral_settings_change_nothing() {
        use EffectKind::*;
        let i = Image::from_fn(48, 27, |x, y| [x as f32 / 48.0, (x * y % 7) as f32 / 7.0, y as f32 / 27.0, 1.0]);
        let sets: &[(EffectKind, &[(usize, f64)])] = &[
            (GaussianBlur, &[(0, 0.0)]),
            (Sharpen, &[(0, 0.0)]),
            (Glow, &[(2, 0.0)]),
            (Vignette, &[(0, 0.0)]),
            (Invert, &[(0, 0.0)]),
            (ChannelMixer, &[]),
            (ColorSpace, &[]),
            (LensDistortion, &[(0, 0.0)]),
            (Wave, &[(0, 0.0)]),
            (Swirl, &[(0, 0.0)]),
            (Bulge, &[(0, 0.0)]),
            (CornerPin, &[]),
            (Tile, &[(0, 1.0), (1, 1.0)]),
            (CameraShake, &[(0, 0.0), (1, 0.0)]),
            (FilmGrain, &[(0, 0.0)]),
            (Mosaic, &[(0, 1.0)]),
            (RoundCorners, &[(0, 0.0)]),
            (FrameBlend, &[]),
        ];
        for (k, set) in sets {
            let o = run(*k, set, &i, 5);
            let worst = o.px.iter().flatten().zip(i.px.iter().flatten()).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            // Tile samples between pixels on purpose.
            assert!(worst < if *k == Tile { 0.4 } else { 2e-3 }, "{k:?}: {worst}");
        }
    }

    #[test]
    fn log_footage_becomes_rec709() {
        let t = SpaceTable::new(5, 2, 0.0);
        let grey = t.apply([420.0 / 1023.0; 3]);
        assert!((grey[0] - 0.18f32.powf(1.0 / 2.4)).abs() < 0.004 && (grey[0] - grey[2]).abs() < 1e-3, "{grey:?}");
        let up = SpaceTable::new(5, 2, 1.0).apply([420.0 / 1023.0; 3]);
        assert!((up[0] - 0.36f32.powf(1.0 / 2.4)).abs() < 0.004);
    }

    #[test]
    fn corners_go_where_they_are_put() {
        let i = Image::from_fn(100, 100, |x, _| if x < 50 { [1.0, 0.0, 0.0, 1.0] } else { [0.0, 1.0, 0.0, 1.0] });
        let o = corner_pin(&i, [(0.5, 0.0), (1.0, 0.0), (1.0, 1.0), (0.5, 1.0)]);
        assert_eq!(o.at(20, 50), [0.0; 4]);
        assert!(o.at(60, 50)[0] > 0.99 && o.at(90, 50)[1] > 0.99);
    }
}
