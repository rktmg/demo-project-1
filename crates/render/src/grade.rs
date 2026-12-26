// SPDX-License-Identifier: GPL-3.0-or-later
//! The grade of a clip: tone tables per channel, a 3x3 matrix for hue and saturation, then the
//! curves. Order: offset, gain, lift, gamma, contrast, shadows and highlights, temperature and
//! tint, hue and saturation, curves.

use crate::image::Image;
use yc_core::{Clip, ParamId};

const LUMA: [f32; 3] = [0.2126, 0.7152, 0.0722];
const OUT: usize = 1023;

pub struct Grade {
    tone: [[f32; 256]; 3],
    matrix: Option<[[f32; 3]; 3]>,
    curves: Vec<[u8; 3]>,
}

impl Grade {
    /// `None` when the grade changes nothing.
    pub fn of(clip: &Clip, frame: i64) -> Option<Self> {
        let graded = clip.params.iter().any(|(id, _)| id.is_grade());
        if !graded && clip.curves.iter().all(|c| c.is_identity()) {
            return None;
        }
        let v = |id: ParamId| clip.params.at(id, frame) as f32;
        use ParamId::*;
        let lift = [LiftR, LiftG, LiftB].map(|i| v(i) + v(LiftY));
        let gamma = [GammaR, GammaG, GammaB].map(|i| (-2.0 * (v(i) + v(GammaY))).exp2());
        let gain = [GainR, GainG, GainB].map(|i| v(i) * v(GainY));
        let offset = [OffsetR, OffsetG, OffsetB].map(|i| v(i) + v(OffsetY));
        let (contrast, pivot) = (v(Contrast), v(Pivot));
        let (shadows, highlights) = (v(Shadows) / 100.0, v(Highlights) / 100.0);
        let (warm, tint) = (v(Temperature) / 100.0, v(Tint) / 100.0);
        // Warmer means more red and less blue at the same luma; tint works green to magenta.
        let mut white = [1.0 + 0.3 * warm + 0.1 * tint, 1.0 - 0.2 * tint, 1.0 - 0.3 * warm + 0.1 * tint];
        let y: f32 = (0..3).map(|c| white[c] * LUMA[c]).sum();
        white.iter_mut().for_each(|w| *w /= y);
        let mut tone = [[0.0; 256]; 3];
        for c in 0..3 {
            for (i, out) in tone[c].iter_mut().enumerate() {
                let mut x = i as f32 / 255.0;
                x = (x + offset[c]) * gain[c];
                x += lift[c] * (1.0 - x);
                if gamma[c] != 1.0 && x > 0.0 {
                    x = x.powf(gamma[c]);
                }
                x = (x - pivot) * contrast + pivot;
                if (0.0..=1.0).contains(&x) {
                    let r = 1.0 - x;
                    x += 0.9 * (shadows * x * r * r + highlights * x * x * r);
                }
                *out = x * white[c];
            }
        }
        let (sat, hue) = (v(Saturation), v(Hue));
        let matrix = (sat != 1.0 || hue != 0.0).then(|| {
            // A turn about the grey axis, then a blend with luma.
            let (s, c) = hue.to_radians().sin_cos();
            let (k, s) = ((1.0 - c) / 3.0, s / 3f32.sqrt());
            let turn = [[c + k, k - s, k + s], [k + s, c + k, k - s], [k - s, k + s, c + k]];
            let mut m = [[0.0; 3]; 3];
            for i in 0..3 {
                for j in 0..3 {
                    let luma: f32 = (0..3).map(|n| LUMA[n] * turn[n][j]).sum();
                    m[i][j] = luma + (turn[i][j] - luma) * sat;
                }
            }
            m
        });
        let curves = (0..=OUT)
            .map(|i| {
                let x = clip.curves[0].eval(i as f32 / OUT as f32);
                [1, 2, 3].map(|c| (clip.curves[c].eval(x) * 255.0 + 0.5) as u8)
            })
            .collect();
        Some(Self { tone, matrix, curves })
    }

    #[inline]
    pub fn pixel(&self, p: &mut [u8]) {
        let mut c = [
            self.tone[0][p[0] as usize],
            self.tone[1][p[1] as usize],
            self.tone[2][p[2] as usize],
        ];
        if let Some(m) = &self.matrix {
            c = [0, 1, 2].map(|i| m[i][0] * c[0] + m[i][1] * c[1] + m[i][2] * c[2]);
        }
        for i in 0..3 {
            p[i] = self.curves[(c[i].clamp(0.0, 1.0) * OUT as f32 + 0.5) as usize][i];
        }
    }

    pub fn apply(&self, img: &mut Image) {
        img.map(|_, _, p| self.pixel(p));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use yc_core::ClipKind;

    fn clip(set: &[(ParamId, f64)]) -> Clip {
        let mut c = Clip::new(ClipKind::Adjustment, "", 0, 10);
        set.iter().for_each(|(i, v)| c.params.set(*i, 0, *v));
        c
    }

    fn run(set: &[(ParamId, f64)], p: [u8; 3]) -> [u8; 3] {
        let mut p = p;
        Grade::of(&clip(set), 0).unwrap().pixel(&mut p);
        p
    }

    #[test]
    fn neutral_grades_change_nothing() {
        assert!(Grade::of(&clip(&[]), 0).is_none());
        // Pivot alone does nothing, but takes the whole path: every value must come back.
        for i in 0..=255u8 {
            let p = [i, 255 - i, i / 2];
            assert_eq!(run(&[(ParamId::Pivot, 0.3)], p), p);
        }
    }

    #[test]
    fn controls_do_what_they_say() {
        // Lift moves black and keeps white; gain moves white and keeps black.
        assert_eq!(run(&[(ParamId::LiftY, 0.2)], [0, 128, 255])[2], 255);
        assert_eq!(run(&[(ParamId::LiftY, 0.2)], [0; 3]), [51; 3]);
        assert_eq!(run(&[(ParamId::GainY, 0.5)], [255, 0, 255]), [128, 0, 128]);
        // Gamma keeps both ends and brightens the middle.
        assert_eq!(run(&[(ParamId::GammaY, 0.2)], [0, 255, 0]), [0, 255, 0]);
        assert!(run(&[(ParamId::GammaY, 0.2)], [100; 3])[0] > 110);
        // No saturation is grey with the same luma; a hue turn keeps grey.
        let g = run(&[(ParamId::Saturation, 0.0)], [200, 100, 50]);
        assert!(g[0] == g[1] && g[1] == g[2] && (g[0] as i32 - 118).abs() <= 1, "{g:?}");
        assert_eq!(run(&[(ParamId::Hue, 77.0)], [90; 3]), [90; 3]);
        let w = run(&[(ParamId::Temperature, 50.0)], [100; 3]);
        assert!(w[0] > 100 && w[2] < 100);
    }
}
