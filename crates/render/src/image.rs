// SPDX-License-Identifier: GPL-3.0-or-later
//! 8-bit RGBA pictures and the one drawing operation: an image through an affine transform onto
//! a canvas. Sources are straight alpha, canvases premultiplied.

use rayon::prelude::*;
use yc_core::BlendMode;

#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub w: usize,
    pub h: usize,
    pub data: Vec<u8>,
}

impl Image {
    pub fn new(w: usize, h: usize, color: [u8; 4]) -> Self {
        Self { w, h, data: color.repeat(w * h) }
    }

    pub fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
        let i = (y * self.w + x) * 4;
        self.data[i..i + 4].try_into().unwrap()
    }

    pub fn is_opaque(&self) -> bool {
        self.data.par_chunks(1 << 16).all(|c| c.chunks_exact(4).all(|p| p[3] == 255))
    }

    /// Changes every pixel; `f` gets the position and the pixel.
    pub fn map(&mut self, f: impl Fn(usize, usize, &mut [u8]) + Sync) {
        let w = self.w;
        self.data.par_chunks_mut(w * 4).enumerate().for_each(|(y, row)| {
            row.chunks_exact_mut(4).enumerate().for_each(|(x, p)| f(x, y, p));
        });
    }
}

/// Where a picture lands on the canvas, in canvas pixels.
#[derive(Clone, Copy, Debug)]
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

fn blend(mode: BlendMode, b: f32, s: f32) -> f32 {
    match mode {
        BlendMode::Normal => s,
        BlendMode::Add => (b + s).min(1.0),
        BlendMode::Screen => b + s - b * s,
        BlendMode::Lighten => b.max(s),
        BlendMode::Multiply => b * s,
        BlendMode::Darken => b.min(s),
        BlendMode::Overlay => {
            if b < 0.5 { 2.0 * b * s } else { 1.0 - 2.0 * (1.0 - b) * (1.0 - s) }
        }
        BlendMode::SoftLight => {
            if s <= 0.5 {
                b - (1.0 - 2.0 * s) * b * (1.0 - b)
            } else {
                let d = if b <= 0.25 { ((16.0 * b - 12.0) * b + 4.0) * b } else { b.sqrt() };
                b + (2.0 * s - 1.0) * (d - b)
            }
        }
        BlendMode::Difference => (b - s).abs(),
    }
}

/// Puts one straight-alpha colour over a premultiplied pixel.
#[inline]
fn over(dst: &mut [u8], src: [f32; 3], alpha: f32, mode: BlendMode) {
    const K: f32 = 1.0 / 255.0;
    let back = dst[3] as f32 * K;
    for c in 0..3 {
        let b = dst[c] as f32 * K;
        let s = src[c] * K;
        let v = if mode == BlendMode::Normal {
            s * alpha + b * (1.0 - alpha)
        } else {
            let plain = if back > 0.0 { (b / back).min(1.0) } else { 0.0 };
            s * alpha * (1.0 - back) + b * (1.0 - alpha) + alpha * back * blend(mode, plain, s)
        };
        dst[c] = (v * 255.0 + 0.5) as u8;
    }
    dst[3] = ((alpha + back * (1.0 - alpha)) * 255.0 + 0.5) as u8;
}

/// Draws `src` onto `dst`.
pub fn draw(dst: &mut Image, src: &Image, p: &Placement, opacity: f32, mode: BlendMode) {
    if opacity <= 0.0 || p.zoom.0 <= 0.0 || p.zoom.1 <= 0.0 {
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
    let corners =
        [forward(low.0, low.1), forward(high.0, low.1), forward(low.0, high.1), forward(high.0, high.1)];
    let min = corners.iter().fold((f64::MAX, f64::MAX), |m, c| (m.0.min(c.0), m.1.min(c.1)));
    let max = corners.iter().fold((f64::MIN, f64::MIN), |m, c| (m.0.max(c.0), m.1.max(c.1)));
    let x0 = (min.0 - 1.0).floor().clamp(0.0, dst.w as f64) as usize;
    let x1 = (max.0 + 1.0).ceil().clamp(0.0, dst.w as f64) as usize;
    let y0 = (min.1 - 1.0).floor().clamp(0.0, dst.h as f64) as usize;
    let y1 = (max.1 + 1.0).ceil().clamp(0.0, dst.h as f64) as usize;
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let to_src = (src.w as f64 / p.size.0, src.h as f64 / p.size.1);
    let (sw, sh) = (src.w, src.h);
    let stride = dst.w * 4;

    // The common case: the picture's own pixels land exactly on canvas pixels.
    let whole = |v: f64| (v - v.round()).abs() < 1e-6;
    if p.degrees == 0.0
        && p.crop == [0.0; 4]
        && p.flip == (false, false)
        && opacity >= 1.0
        && mode == BlendMode::Normal
        && whole(min.0)
        && whole(min.1)
        && (max.0 - min.0 - sw as f64).abs() < 1e-6
        && (max.1 - min.1 - sh as f64).abs() < 1e-6
        && src.is_opaque()
    {
        let (ox, oy) = (min.0.round() as i64, min.1.round() as i64);
        let from = (-ox).max(0) as usize;
        let to = (dst.w as i64 - ox).min(sw as i64).max(0) as usize;
        if from >= to {
            return;
        }
        let left = (ox.max(0) * 4) as usize;
        dst.data.par_chunks_mut(stride).enumerate().for_each(|(y, row)| {
            let sy = y as i64 - oy;
            if (0..sh as i64).contains(&sy) {
                let s = &src.data[(sy as usize * sw + from) * 4..(sy as usize * sw + to) * 4];
                row[left..left + s.len()].copy_from_slice(s);
            }
        });
        return;
    }

    // Steps of the picture position per canvas pixel.
    let dx = (cos / p.zoom.0, -sin / p.zoom.1);
    let rows = &mut dst.data[y0 * stride..y1 * stride];
    rows.par_chunks_mut(stride).enumerate().for_each(|(i, row)| {
        let cy = (y0 + i) as f64 + 0.5 - pivot.1;
        let cx = x0 as f64 + 0.5 - pivot.0;
        let mut x = (cx * cos + cy * sin) / p.zoom.0 + p.anchor.0;
        let mut y = (-cx * sin + cy * cos) / p.zoom.1 + p.anchor.1;
        for d in row[x0 * 4..x1 * 4].chunks_exact_mut(4) {
            // Coverage at the picture's edges, measured in canvas pixels, keeps them smooth.
            let ex = ((x - low.0).min(high.0 - x) * p.zoom.0 + 0.5).min(1.0);
            let ey = ((y - low.1).min(high.1 - y) * p.zoom.1 + 0.5).min(1.0);
            if ex > 0.0 && ey > 0.0 {
                let u = if p.flip.0 { -x } else { x };
                let v = if p.flip.1 { -y } else { y };
                let u = ((u + half.0) * to_src.0 - 0.5).clamp(0.0, (sw - 1) as f64);
                let v = ((v + half.1) * to_src.1 - 0.5).clamp(0.0, (sh - 1) as f64);
                let (iu, iv) = (u as usize, v as usize);
                let (fu, fv) = ((u - iu as f64) as f32, (v - iv as f64) as f32);
                let a = (iv * sw + iu) * 4;
                let right = if iu + 1 < sw { 4 } else { 0 };
                let down = if iv + 1 < sh { sw * 4 } else { 0 };
                let w = [(1.0 - fu) * (1.0 - fv), fu * (1.0 - fv), (1.0 - fu) * fv, fu * fv];
                let at = [a, a + right, a + down, a + right + down];
                let alphas = at.map(|i| src.data[i + 3]);
                let mut c = [0.0f32; 3];
                let alpha = if alphas == [255; 4] {
                    for k in 0..4 {
                        let s = &src.data[at[k]..at[k] + 3];
                        (0..3).for_each(|j| c[j] += s[j] as f32 * w[k]);
                    }
                    1.0
                } else {
                    // Weighted by alpha, so transparent neighbours do not bleed their colour.
                    let mut sum = 0.0;
                    for k in 0..4 {
                        let wa = w[k] * alphas[k] as f32;
                        let s = &src.data[at[k]..at[k] + 3];
                        (0..3).for_each(|j| c[j] += s[j] as f32 * wa);
                        sum += wa;
                    }
                    if sum > 0.0 {
                        c.iter_mut().for_each(|v| *v /= sum);
                    }
                    sum / 255.0
                };
                let alpha = alpha * opacity * (ex * ey) as f32;
                if alpha > 0.0 {
                    over(d, c, alpha, mode);
                }
            }
            x += dx.0;
            y += dx.1;
        }
    });
}

/// Puts a premultiplied layer over the canvas.
pub fn draw_layer(dst: &mut Image, src: &Image, mode: BlendMode) {
    dst.data.par_chunks_mut(4096).zip(src.data.par_chunks(4096)).for_each(|(d, s)| {
        for (d, s) in d.chunks_exact_mut(4).zip(s.chunks_exact(4)) {
            if s[3] == 0 {
                continue;
            }
            if s[3] == 255 && mode == BlendMode::Normal {
                d.copy_from_slice(s);
                continue;
            }
            let a = s[3] as f32 / 255.0;
            over(d, [s[0] as f32 / a, s[1] as f32 / a, s[2] as f32 / a], a, mode);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full(w: usize, h: usize) -> Placement {
        Placement {
            size: (w as f64, h as f64),
            centre: (w as f64 / 2.0, h as f64 / 2.0),
            zoom: (1.0, 1.0),
            degrees: 0.0,
            anchor: (0.0, 0.0),
            crop: [0.0; 4],
            flip: (false, false),
        }
    }

    fn numbered(w: usize, h: usize) -> Image {
        let mut i = Image::new(w, h, [0, 0, 0, 255]);
        i.map(|x, y, p| p[..3].copy_from_slice(&[(x * 7) as u8, (y * 9) as u8, (x + y) as u8]));
        i
    }

    #[test]
    fn slow_and_fast_paths_agree() {
        let src = numbered(32, 24);
        let mut a = Image::new(32, 24, [0, 0, 0, 255]);
        draw(&mut a, &src, &full(32, 24), 1.0, BlendMode::Normal);
        assert_eq!(a, src);
        // A crop of nothing visible forces the general path.
        let mut b = Image::new(32, 24, [0, 0, 0, 255]);
        let p = Placement { crop: [0.0, 0.0, 0.0, 1e-9], ..full(32, 24) };
        draw(&mut b, &src, &p, 1.0, BlendMode::Normal);
        assert_eq!(b, src);
    }

    #[test]
    fn turns_flips_and_moves() {
        let src = numbered(20, 20);
        let mut d = Image::new(20, 20, [0, 0, 0, 255]);
        draw(&mut d, &src, &Placement { degrees: 90.0, ..full(20, 20) }, 1.0, BlendMode::Normal);
        // Clockwise: the top left corner goes to the top right.
        assert_eq!(d.pixel(19, 0), src.pixel(0, 0));
        assert_eq!(d.pixel(19, 19), src.pixel(19, 0));
        draw(&mut d, &src, &Placement { flip: (true, false), ..full(20, 20) }, 1.0, BlendMode::Normal);
        assert_eq!(d.pixel(0, 3), src.pixel(19, 3));
        let mut d = Image::new(20, 20, [0, 0, 0, 255]);
        let p = Placement { centre: (15.0, 10.0), ..full(20, 20) };
        draw(&mut d, &src, &p, 1.0, BlendMode::Normal);
        assert_eq!((d.pixel(4, 4), d.pixel(5, 4)), ([0, 0, 0, 255], src.pixel(0, 4)));
    }

    #[test]
    fn opacity_and_blend_modes() {
        let mut d = Image::new(4, 4, [100, 100, 100, 255]);
        let s = Image::new(4, 4, [200, 0, 100, 255]);
        draw(&mut d, &s, &full(4, 4), 0.5, BlendMode::Normal);
        assert_eq!(d.pixel(1, 1), [150, 50, 100, 255]);
        let mut d = Image::new(4, 4, [128, 128, 128, 255]);
        draw(&mut d, &s, &full(4, 4), 1.0, BlendMode::Multiply);
        assert_eq!(d.pixel(1, 1), [100, 0, 50, 255]);
        // On an empty canvas every mode shows the plain picture.
        for m in BlendMode::ALL {
            let mut d = Image::new(4, 4, [0; 4]);
            draw(&mut d, &s, &full(4, 4), 1.0, m);
            assert_eq!(d.pixel(1, 1), [200, 0, 100, 255], "{m:?}");
        }
    }
}
