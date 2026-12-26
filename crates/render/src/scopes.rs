// SPDX-License-Identifier: GPL-3.0-or-later
//! Measuring pictures: waveform, parade, vectorscope and histogram.

use crate::image::Picture;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopeKind {
    Parade,
    Waveform,
    Vectorscope,
    Histogram,
}

impl ScopeKind {
    pub const ALL: [ScopeKind; 4] =
        [ScopeKind::Parade, ScopeKind::Waveform, ScopeKind::Vectorscope, ScopeKind::Histogram];
    pub fn label(self) -> &'static str {
        match self {
            ScopeKind::Parade => "Parade",
            ScopeKind::Waveform => "Waveform",
            ScopeKind::Vectorscope => "Vectorscope",
            ScopeKind::Histogram => "Histogram",
        }
    }
}

const TINT: [[f32; 3]; 3] = [[1.0, 0.28, 0.24], [0.3, 0.95, 0.4], [0.32, 0.5, 1.0]];

pub fn scope(img: &Picture, kind: ScopeKind, w: usize, h: usize) -> Picture {
    let mut hits = vec![[0f32; 3]; w * h];
    let pixels = || img.data.chunks_exact(4).enumerate();
    let row = |v: f32| h - 1 - (v.clamp(0.0, 1.0) * (h - 1) as f32 + 0.5) as usize;
    match kind {
        ScopeKind::Parade | ScopeKind::Waveform => {
            for (i, p) in pixels() {
                let x = (i % img.w) as f32 / img.w as f32;
                for c in 0..3 {
                    let col = if kind == ScopeKind::Parade {
                        ((c as f32 + x * 0.96 + 0.02) / 3.0 * w as f32) as usize
                    } else {
                        (x * w as f32) as usize
                    };
                    let hit = &mut hits[row(p[c] as f32 / 255.0) * w + col.min(w - 1)];
                    hit[c] += 1.0;
                }
            }
        }
        ScopeKind::Vectorscope => {
            let r = w.min(h) as f32 / 2.0;
            for (_, p) in pixels() {
                let [red, g, b] = [p[0], p[1], p[2]].map(|v| v as f32 / 255.0);
                let y = 0.2126 * red + 0.7152 * g + 0.0722 * b;
                let (cb, cr) = ((b - y) / 1.8556, (red - y) / 1.5748);
                let x = (w as f32 / 2.0 + cb * 1.9 * r) as usize;
                let yy = (h as f32 / 2.0 - cr * 1.9 * r) as usize;
                let hit = &mut hits[yy.min(h - 1) * w + x.min(w - 1)];
                (0..3).for_each(|k| hit[k] += 0.35 + 0.65 * [red, g, b][k]);
            }
        }
        ScopeKind::Histogram => {
            let mut bins = vec![[0f32; 3]; w];
            for (_, p) in pixels() {
                (0..3).for_each(|c| bins[p[c] as usize * (w - 1) / 255][c] += 1.0);
            }
            // The very ends often hold clipped areas; they must not flatten the rest.
            let top = bins[1..w - 1].iter().flatten().fold(1.0f32, |m, v| m.max(*v));
            for (x, b) in bins.iter().enumerate() {
                for c in 0..3 {
                    let tall = ((b[c] / top).min(1.0).sqrt() * (h - 1) as f32) as usize;
                    for y in 0..tall {
                        let hit = &mut hits[(h - 1 - y) * w + x];
                        (0..3).for_each(|k| hit[k] += TINT[c][k] * 0.55);
                    }
                }
            }
        }
    }
    // A pixel that is hit rarely still has to show.
    let dense = 1.7 * (w * h) as f32 / (img.w * img.h).max(1) as f32;
    let mut data = vec![255u8; w * h * 4];
    let back = [12.0f32, 12.0, 14.0];
    for (p, v) in data.chunks_exact_mut(4).zip(&hits) {
        let light = match kind {
            ScopeKind::Histogram => *v,
            ScopeKind::Vectorscope => v.map(|v| 1.0 - (-v * dense).exp()),
            // Each channel glows in its own colour; where all three meet it turns white.
            _ => {
                let k = v.map(|v| 1.0 - (-v * dense).exp());
                [0, 1, 2].map(|i| (0..3).map(|c| TINT[c][i] * k[c]).sum())
            }
        };
        (0..3).for_each(|c| p[c] = (back[c] + light[c].min(1.0) * (240.0 - back[c])) as u8);
    }
    Picture { w, h, data }
}
