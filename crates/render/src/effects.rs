// SPDX-License-Identifier: GPL-3.0-or-later
use crate::image::Image;
use rayon::prelude::*;
use yc_core::{Effect, EffectKind};

/// One pass of a box blur along the rows of a premultiplied picture.
fn box_rows(src: &[u8], dst: &mut [u8], w: usize, r: usize) {
    let n = (2 * r + 1) as u32;
    dst.par_chunks_mut(w * 4).zip(src.par_chunks(w * 4)).for_each(|(d, s)| {
        let at = |i: i64| (i.clamp(0, w as i64 - 1) * 4) as usize;
        let mut sum = [0u32; 4];
        for i in -(r as i64)..=r as i64 {
            (0..4).for_each(|c| sum[c] += s[at(i) + c] as u32);
        }
        for x in 0..w {
            for c in 0..4 {
                d[x * 4 + c] = ((sum[c] + n / 2) / n) as u8;
                sum[c] += s[at((x + r + 1) as i64) + c] as u32;
                sum[c] -= s[at(x as i64 - r as i64) + c] as u32;
            }
        }
    });
}

fn transpose(src: &[u8], dst: &mut [u8], w: usize, h: usize) {
    dst.par_chunks_mut(h * 4 * 16).enumerate().for_each(|(block, rows)| {
        for y in 0..h {
            for (i, row) in rows.chunks_exact_mut(h * 4).enumerate() {
                let s = (y * w + block * 16 + i) * 4;
                row[y * 4..y * 4 + 4].copy_from_slice(&src[s..s + 4]);
            }
        }
    });
}

/// Gaussian blur as three box passes per direction. `sigma` is in pixels.
pub fn blur(img: &mut Image, sigma: f64) {
    if sigma < 0.3 {
        return;
    }
    let (w, h) = (img.w, img.h);
    let clear = !img.is_opaque();
    if clear {
        img.map(|_, _, p| {
            let a = p[3] as u32;
            (0..3).for_each(|c| p[c] = ((p[c] as u32 * a + 127) / 255) as u8);
        });
    }
    // Widths of the three boxes whose variances add up to sigma squared.
    let ideal = (4.0 * sigma * sigma + 1.0).sqrt();
    let low = ((ideal - 1.0) / 2.0).floor();
    let m = (12.0 * sigma * sigma - 3.0 * (2.0 * low + 1.0).powi(2) - 12.0 * low - 9.0) / (-8.0 * low - 8.0);
    let radius = |i: usize| low as usize + (i as f64 >= m.round()) as usize;
    let mut a = std::mem::take(&mut img.data);
    let mut b = vec![0u8; a.len()];
    for (w, h) in [(w, h), (h, w)] {
        for i in 0..3 {
            if radius(i) > 0 {
                box_rows(&a, &mut b, w, radius(i).min(4 * w));
                std::mem::swap(&mut a, &mut b);
            }
        }
        transpose(&a, &mut b, w, h);
        std::mem::swap(&mut a, &mut b);
    }
    img.data = a;
    if clear {
        img.map(|_, _, p| {
            let a = p[3] as u32;
            if a > 0 {
                (0..3).for_each(|c| p[c] = ((p[c] as u32 * 255 + a / 2) / a).min(255) as u8);
            }
        });
    }
}

fn hash(x: u32, y: u32, z: u32) -> f32 {
    let mut h = x.wrapping_mul(0x8DA6_B343) ^ y.wrapping_mul(0xD816_3841) ^ z.wrapping_mul(0xCB1A_B31F);
    h = (h ^ (h >> 13)).wrapping_mul(0x5BD1_E995);
    h = (h ^ (h >> 15)).wrapping_mul(0x27D4_EB2D);
    ((h ^ (h >> 14)) & 0xFFFF) as f32 / 65535.0
}

/// Hue in degrees and saturation.
fn hue_sat(p: &[u8]) -> (f32, f32) {
    let [r, g, b] = [p[0], p[1], p[2]].map(|v| v as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    if d < 1e-6 {
        return (0.0, 0.0);
    }
    let h = if max == r {
        ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    };
    (h * 60.0, d / max)
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a).max(1e-6)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Applies one effect. `frame` is the clip-local frame.
pub fn apply(img: &mut Image, e: &Effect, frame: i64) {
    let v = |i: usize| e.at(i, frame);
    let px = img.h as f64 / 1080.0;
    let clamp = |v: f32| (v + 0.5).clamp(0.0, 255.0) as u8;
    match e.kind {
        EffectKind::GaussianBlur => blur(img, v(0) * px / 2.0),
        EffectKind::Sharpen => {
            let mut soft = img.clone();
            blur(&mut soft, v(1) * px);
            let k = v(0) as f32;
            let w = img.w;
            img.map(|x, y, p| {
                let s = &soft.data[(y * w + x) * 4..];
                for c in 0..3 {
                    p[c] = clamp(p[c] as f32 + (p[c] as f32 - s[c] as f32) * k);
                }
            });
        }
        EffectKind::Vignette => {
            let (amount, size, soft) = (v(0) as f32, v(1) as f32, v(2) as f32);
            let (cx, cy) = (img.w as f32 / 2.0, img.h as f32 / 2.0);
            let diagonal = (cx * cx + cy * cy).sqrt();
            img.map(|x, y, p| {
                let (dx, dy) = (x as f32 + 0.5 - cx, y as f32 + 0.5 - cy);
                let d = (dx * dx + dy * dy).sqrt() / diagonal;
                let k = 1.0 - amount * smooth(size - soft / 2.0, size + soft / 2.0, d);
                (0..3).for_each(|c| p[c] = clamp(p[c] as f32 * k));
            });
        }
        EffectKind::Mosaic => {
            let b = (v(0) * px).round().max(1.0) as usize;
            if b < 2 {
                return;
            }
            let (w, h) = (img.w, img.h);
            img.data.par_chunks_mut(w * 4 * b).for_each(|band| {
                let rows = band.len() / (w * 4);
                for x0 in (0..w).step_by(b) {
                    let x1 = (x0 + b).min(w);
                    let mut sum = [0u32; 4];
                    for y in 0..rows {
                        for p in band[(y * w + x0) * 4..(y * w + x1) * 4].chunks_exact(4) {
                            (0..4).for_each(|c| sum[c] += p[c] as u32);
                        }
                    }
                    let n = (rows * (x1 - x0)) as u32;
                    let mean = sum.map(|s| ((s + n / 2) / n) as u8);
                    for y in 0..rows {
                        for p in band[(y * w + x0) * 4..(y * w + x1) * 4].chunks_exact_mut(4) {
                            p.copy_from_slice(&mean);
                        }
                    }
                }
            });
            debug_assert_eq!(img.data.len(), w * h * 4);
        }
        EffectKind::FilmGrain => {
            let k = v(0) as f32 * 90.0;
            // Grain has a size of its own: a third of a 1080-line pixel grid step or more.
            let cell = (1.4 * px).max(1.0);
            img.map(|x, y, p| {
                let (gx, gy) = ((x as f64 / cell) as u32, (y as f64 / cell) as u32);
                let n = hash(gx, gy, frame as u32) + hash(gx, gy, frame as u32 ^ 0x5555) - 1.0;
                let luma = (p[0] as f32 * 0.21 + p[1] as f32 * 0.72 + p[2] as f32 * 0.07) / 255.0;
                let k = k * (0.35 + 2.6 * luma * (1.0 - luma));
                (0..3).for_each(|c| p[c] = clamp(p[c] as f32 + n * k));
            });
        }
        EffectKind::ChromaKey => {
            let (hue, tolerance, soft, spill) = (v(0) as f32, v(1) as f32, v(2) as f32, v(3) as f32);
            img.map(|_, _, p| {
                let (h, s) = hue_sat(p);
                let d = ((h - hue + 540.0).rem_euclid(360.0) - 180.0).abs();
                // Grey pixels have no hue; let them through gradually.
                let near = 1.0 - smooth(tolerance, tolerance + soft.max(0.01), d);
                let key = near * smooth(0.12, 0.35, s);
                p[3] = clamp(p[3] as f32 * (1.0 - key));
                let reach = 1.0 - smooth(tolerance, tolerance + soft + 20.0, d);
                let k = spill * reach;
                if k > 0.0 {
                    let grey = p[0] as f32 * 0.21 + p[1] as f32 * 0.72 + p[2] as f32 * 0.07;
                    (0..3).for_each(|c| p[c] = clamp(p[c] as f32 + (grey - p[c] as f32) * k));
                }
            });
        }
        EffectKind::Invert => {
            let k = v(0) as f32;
            img.map(|_, _, p| {
                (0..3).for_each(|c| p[c] = clamp(p[c] as f32 + (255.0 - 2.0 * p[c] as f32) * k));
            });
        }
        EffectKind::Posterize => {
            let n = (v(0).round() as f32 - 1.0).max(1.0);
            img.map(|_, _, p| {
                (0..3).for_each(|c| p[c] = clamp((p[c] as f32 / 255.0 * n).round() / n * 255.0));
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blur_keeps_brightness_and_has_the_right_width() {
        let mut i = Image::new(101, 61, [0, 0, 0, 255]);
        for y in 0..61 {
            i.data[(y * 101 + 50) * 4] = 255;
        }
        blur(&mut i, 4.0);
        let row: Vec<f64> = (0..101).map(|x| i.pixel(x, 30)[0] as f64).collect();
        let sum: f64 = row.iter().sum();
        assert!((sum - 255.0).abs() < 25.0, "{sum}");
        let var = row.iter().enumerate().map(|(x, v)| v * (x as f64 - 50.0).powi(2)).sum::<f64>() / sum;
        assert!((var.sqrt() - 4.0).abs() < 0.5, "{}", var.sqrt());
        // A flat picture stays exactly the same.
        let mut flat = Image::new(40, 30, [90, 10, 200, 255]);
        blur(&mut flat, 9.0);
        assert_eq!(flat, Image::new(40, 30, [90, 10, 200, 255]));
    }

    #[test]
    fn chroma_key_takes_green_and_leaves_skin() {
        let e = Effect::new(EffectKind::ChromaKey);
        let mut g = Image::new(2, 2, [30, 200, 40, 255]);
        apply(&mut g, &e, 0);
        assert_eq!(g.pixel(0, 0)[3], 0);
        let mut s = Image::new(2, 2, [220, 170, 140, 255]);
        apply(&mut s, &e, 0);
        assert_eq!(s.pixel(0, 0), [220, 170, 140, 255]);
    }

    #[test]
    fn every_effect_runs_on_tiny_pictures() {
        for k in EffectKind::ALL {
            for (w, h) in [(1, 1), (3, 1), (1, 7), (17, 5)] {
                let mut i = Image::new(w, h, [120, 60, 200, 255]);
                apply(&mut i, &Effect::new(k), 3);
                assert_eq!(i.data.len(), w * h * 4);
            }
        }
    }
}
