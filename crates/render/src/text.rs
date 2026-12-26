// SPDX-License-Identifier: GPL-3.0-or-later
//! Titles. Text is shaped as whole lines, so Devanagari, Arabic and emoji come out right with
//! any font that has them.

use crate::effects::blur;
use crate::image::Image;
use cosmic_text::{
    Attrs, Buffer, Color, Family, FontSystem, Metrics, Shaping, Style, SwashCache, Weight,
};
use rayon::prelude::*;
use std::sync::Arc;
use yc_core::{Align, Title};

pub struct TextEngine {
    fonts: FontSystem,
    glyphs: SwashCache,
    done: Vec<(Title, usize, usize, Arc<Image>)>,
}

impl Default for TextEngine {
    fn default() -> Self {
        Self { fonts: FontSystem::new(), glyphs: SwashCache::new(), done: Vec::new() }
    }
}

/// Premultiplied source over premultiplied destination.
fn paint(dst: &mut [u8], color: [u8; 4], coverage: u8) {
    let a = color[3] as u32 * coverage as u32 / 255;
    if a > 0 {
        for c in 0..3 {
            dst[c] = ((color[c] as u32 * a + dst[c] as u32 * (255 - a) + 127) / 255) as u8;
        }
        dst[3] = (a + (dst[3] as u32 * (255 - a) + 127) / 255) as u8;
    }
}

fn paint_mask(img: &mut Image, mask: &[u8], color: [u8; 4], (dx, dy): (i64, i64)) {
    let (w, h) = (img.w as i64, img.h as i64);
    img.map(|x, y, p| {
        let (sx, sy) = (x as i64 - dx, y as i64 - dy);
        if (0..w).contains(&sx) && (0..h).contains(&sy) {
            paint(p, color, mask[(sy * w + sx) as usize]);
        }
    });
}

/// Grows a mask by `r` pixels in every direction.
fn grow(mask: &[u8], w: usize, h: usize, r: f32) -> Vec<u8> {
    let mut steps = Vec::new();
    let rings = (r / 2.0).ceil().max(1.0) as usize;
    for ring in 1..=rings {
        let d = r * ring as f32 / rings as f32;
        let n = ((d * 3.2) as usize).clamp(8, 48);
        steps.extend((0..n).map(|i| {
            let a = i as f32 / n as f32 * std::f32::consts::TAU;
            ((a.cos() * d).round() as i64, (a.sin() * d).round() as i64)
        }));
    }
    steps.sort_unstable();
    steps.dedup();
    let mut out = mask.to_vec();
    out.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (x, o) in row.iter_mut().enumerate() {
            for (dx, dy) in &steps {
                let (sx, sy) = (x as i64 + dx, y as i64 + dy);
                if sx >= 0 && sy >= 0 && sx < w as i64 && sy < h as i64 {
                    *o = (*o).max(mask[sy as usize * w + sx as usize]);
                }
            }
        }
    });
    out
}

impl TextEngine {
    /// The title on a clear canvas of `w` x `h`; `scale` is canvas pixels per timeline pixel.
    pub fn title(&mut self, t: &Title, w: usize, h: usize, scale: f32) -> Arc<Image> {
        if let Some(i) = self.done.iter().position(|d| d.0 == *t && (d.1, d.2) == (w, h)) {
            let hit = self.done.remove(i);
            self.done.push(hit);
            return self.done.last().unwrap().3.clone();
        }
        let img = Arc::new(self.draw(t, w, h, scale));
        self.done.push((t.clone(), w, h, img.clone()));
        if self.done.len() > 8 {
            self.done.remove(0);
        }
        img
    }

    fn draw(&mut self, t: &Title, w: usize, h: usize, scale: f32) -> Image {
        let mut img = Image::new(w, h, [0; 4]);
        let size = (t.size * scale).max(1.0);
        let mut attrs = Attrs::new()
            .weight(if t.bold { Weight::BOLD } else { Weight::NORMAL })
            .style(if t.italic { Style::Italic } else { Style::Normal });
        attrs = attrs.family(if t.font.is_empty() { Family::SansSerif } else { Family::Name(&t.font) });
        let mut buf = Buffer::new(&mut self.fonts, Metrics::new(size, size * 1.2));
        buf.set_size(Some(w as f32 * 0.92), None);
        buf.set_text(&t.text, &attrs, Shaping::Advanced, None);
        buf.shape_until_scroll(&mut self.fonts, false);

        // Extent of every line that has something in it.
        let lines: Vec<(f32, f32)> = buf
            .layout_runs()
            .map(|r| {
                let a = r.glyphs.iter().map(|g| g.x).fold(f32::MAX, f32::min);
                let b = r.glyphs.iter().map(|g| g.x + g.w).fold(f32::MIN, f32::max);
                if a < b { (a, b) } else { (0.0, 0.0) }
            })
            .collect();
        let block_w = lines.iter().map(|l| l.1 - l.0).fold(0.0, f32::max);
        let block_h = lines.len() as f32 * size * 1.2;
        let part = match t.align {
            Align::Left => 0.0,
            Align::Center => 0.5,
            Align::Right => 1.0,
        };
        let left = t.x * w as f32 - block_w * part;
        let top = t.y * h as f32 - block_h / 2.0;

        if t.background[3] > 0 && block_w > 0.0 {
            let pad = size * 0.35;
            let (x0, x1) = (left - pad, left + block_w + pad);
            let (y0, y1) = (top - pad * 0.6, top + block_h + pad * 0.6);
            img.map(|x, y, p| {
                let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
                let cx = ((x - x0).min(x1 - x) + 0.5).clamp(0.0, 1.0);
                let cy = ((y - y0).min(y1 - y) + 0.5).clamp(0.0, 1.0);
                paint(p, t.background, (cx * cy * 255.0) as u8);
            });
        }

        let mut mask = vec![0u8; w * h];
        let mut colored: Vec<(usize, [u8; 4])> = Vec::new();
        for (run, line) in buf.layout_runs().zip(&lines) {
            let x0 = left + (block_w - (line.1 - line.0)) * part - line.0;
            for g in run.glyphs {
                let at = g.physical((x0, top + run.line_y), 1.0);
                // Glyphs drawn from outlines come in the base colour; emoji bring their own.
                let base = Color::rgb(1, 2, 3);
                self.glyphs.with_pixels(&mut self.fonts, at.cache_key, base, |dx, dy, c| {
                    let (x, y) = (at.x + dx, at.y + dy);
                    if x < 0 || y < 0 || x >= w as i32 || y >= h as i32 || c.a() == 0 {
                        return;
                    }
                    let i = y as usize * w + x as usize;
                    if (c.r(), c.g(), c.b()) == (1, 2, 3) {
                        mask[i] = mask[i].max(c.a());
                    } else {
                        colored.push((i, [c.r(), c.g(), c.b(), c.a()]));
                    }
                });
            }
        }
        let outline = t.outline * scale;
        let wide = (outline > 0.2).then(|| grow(&mask, w, h, outline));
        if t.shadow {
            let mut soft = Image::new(w, h, [0, 0, 0, 255]);
            let from = wide.as_ref().unwrap_or(&mask);
            soft.map(|x, y, p| p[0] = from[y * w + x]);
            blur(&mut soft, size as f64 * 0.05);
            let soft: Vec<u8> = soft.data.chunks_exact(4).map(|p| p[0]).collect();
            let d = (size * 0.06).round() as i64;
            paint_mask(&mut img, &soft, [0, 0, 0, 190], (d, d));
        }
        if let Some(wide) = &wide {
            paint_mask(&mut img, wide, t.outline_color, (0, 0));
        }
        paint_mask(&mut img, &mask, t.color, (0, 0));
        for (i, c) in colored {
            paint(&mut img.data[i * 4..i * 4 + 4], c, 255);
        }
        // Back to straight alpha.
        img.map(|_, _, p| {
            let a = p[3] as u32;
            if a > 0 && a < 255 {
                (0..3).for_each(|c| p[c] = ((p[c] as u32 * 255 + a / 2) / a).min(255) as u8);
            }
        });
        img
    }
}
