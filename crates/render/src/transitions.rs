// SPDX-License-Identifier: GPL-3.0-or-later
//! The pictures between two clips. Both sides and the result are premultiplied.

use crate::effects::{clouds, hash};
use crate::image::*;
use yc_core::TransitionKind;

/// Width of a wipe's soft edge, as a part of the way.
const EDGE: f32 = 0.02;

/// Radius both sides are blurred with before they are mixed.
pub fn blur_of(kind: TransitionKind, t: f32, h: usize) -> f64 {
    match kind {
        TransitionKind::BlurDissolve => (h as f64 * 0.035) * (t as f64 * std::f64::consts::PI).sin(),
        _ => 0.0,
    }
}

fn ease(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

/// Where along its way a wipe passes a point, 0 to 1. `None` for kinds that are no wipes.
fn wipe_position(kind: TransitionKind, x: f32, y: f32, aspect: f32) -> Option<f32> {
    use TransitionKind::*;
    let (cx, cy) = ((x - 0.5) * aspect, y - 0.5);
    let far = (aspect * aspect + 1.0).sqrt() / 2.0;
    Some(match kind {
        WipeLeft => 1.0 - x,
        WipeRight => x,
        WipeUp => 1.0 - y,
        WipeDown => y,
        DiagonalWipe => (x + y) / 2.0,
        ClockWipe => (cx.atan2(-cy) / std::f32::consts::TAU).rem_euclid(1.0),
        BarnDoor => (x - 0.5).abs() * 2.0,
        Blinds => (y * 10.0).fract(),
        Checker => {
            let (i, j) = ((x * 12.0 * aspect / 1.777).floor(), (y * 7.0).floor());
            let odd = (i as i64 + j as i64).rem_euclid(2) as f32;
            ((x * 12.0 * aspect / 1.777).fract() + odd) / 2.0
        }
        IrisCircle => cx.hypot(cy) / far,
        IrisDiamond => (cx.abs() + cy.abs()) / (aspect / 2.0 + 0.5),
        IrisStar => {
            let a = cx.atan2(-cy);
            let k = 0.72 + 0.28 * (a * 5.0).cos();
            cx.hypot(cy) / k / (far / 0.44)
        }
        NoiseDissolve => ((clouds(x * aspect * 5.0, y * 5.0, 0.0, 5.0) - 0.5) * 1.7 + 0.5).clamp(0.0, 1.0),
        _ => return None,
    })
}

/// The picture `t` of the way (0 to 1) from `a` to `b`, which have the same size.
pub fn mix(kind: TransitionKind, t: f32, a: &Image, b: &Image) -> Image {
    use TransitionKind::*;
    let (w, h) = (a.w, a.h);
    let (wf, hf) = (w as f32, h as f32);
    let aspect = wf / hf;
    let look = |i: &Image, x: f32, y: f32| i.sample(x, y, Beyond::Clear);
    let stretch = |i: &Image, x: f32, y: f32| i.sample(x, y, Beyond::Stretch);
    let on = |low: Px, top: Px| over(low, top, yc_core::BlendMode::Normal);
    Image::from_fn(w, h, |x, y| {
        let (p, q) = (a.at(x, y), b.at(x, y));
        let (fx, fy) = (x as f32 + 0.5, y as f32 + 0.5);
        if let Some(at) = wipe_position(kind, fx / wf, fy / hf, aspect) {
            return mix_px(p, q, ((t * (1.0 + EDGE) - at) / EDGE).clamp(0.0, 1.0));
        }
        match kind {
            AdditiveDissolve => {
                let (u, v) = ((2.0 - 2.0 * t).min(1.0), (2.0 * t).min(1.0));
                std::array::from_fn(|c| (p[c] * u + q[c] * v).min(p[c].max(q[c]).max(1.0)))
            }
            DipToBlack | DipToWhite => {
                let v = if kind == DipToWhite { 1.0 } else { 0.0 };
                let side = if t >= 0.5 { q } else { p };
                mix_px(side, [v, v, v, 1.0], 1.0 - (2.0 * t - 1.0).abs())
            }
            PixelDissolve => {
                let block = (hf / 9.0 * (t * std::f32::consts::PI).sin()).max(1.0);
                let c = |v: f32, n: f32| ((v - n / 2.0) / block).round() * block + n / 2.0;
                let (u, v) = (c(fx, wf), c(fy, hf));
                let k = smooth(0.35, 0.65, t);
                mix_px(stretch(a, u, v), stretch(b, u, v), k)
            }
            Slide => {
                let d = (1.0 - ease(t)) * wf;
                on(p, look(b, fx - d, fy))
            }
            SlideUp => {
                let d = (1.0 - ease(t)) * hf;
                on(p, look(b, fx, fy - d))
            }
            Push => {
                let d = (1.0 - ease(t)) * wf;
                if fx < d { stretch(a, fx - d + wf, fy) } else { stretch(b, fx - d, fy) }
            }
            PushUp => {
                let d = (1.0 - ease(t)) * hf;
                if fy < d { stretch(a, fx, fy - d + hf) } else { stretch(b, fx, fy - d) }
            }
            Split => {
                let d = ease(t) * wf / 2.0;
                let half = if fx < wf / 2.0 { fx + d } else { fx - d };
                let gone = (fx - wf / 2.0).abs() < d;
                if gone { q } else { on(q, look(a, half, fy)) }
            }
            Zoom => {
                let z = 1.0 + 2.5 * t * t;
                let s = stretch(a, wf / 2.0 + (fx - wf / 2.0) / z, hf / 2.0 + (fy - hf / 2.0) / z);
                mix_px(s, q, ease(t))
            }
            CrossZoom => {
                // Towards the middle of the way everything is a streak.
                let s = (t * std::f32::consts::PI).sin() * 0.45;
                let k = smooth(0.3, 0.7, t);
                let mut sum = [0.0; 4];
                for i in 0..24 {
                    let z = 1.0 - (i as f32 + hash(x as i64, y as i64, 3)) / 24.0 * s;
                    let (u, v) = (wf / 2.0 + (fx - wf / 2.0) * z, hf / 2.0 + (fy - hf / 2.0) * z);
                    let m = mix_px(stretch(a, u, v), stretch(b, u, v), k);
                    (0..4).for_each(|c| sum[c] += m[c] / 24.0);
                }
                sum
            }
            Spin => {
                let turn = |i: &Image, angle: f32, z: f32| {
                    let (s, c) = angle.sin_cos();
                    let (dx, dy) = ((fx - wf / 2.0) / z, (fy - hf / 2.0) / z);
                    i.sample(wf / 2.0 + dx * c + dy * s, hf / 2.0 - dx * s + dy * c, Beyond::Mirror)
                };
                let e = ease(t);
                let half = std::f32::consts::PI;
                let z = 1.0 + 0.6 * (e * half).sin();
                let mut sum = [0.0; 4];
                let blur = (e * half).sin() * 0.22;
                for i in 0..8 {
                    let d = (i as f32 / 8.0 - 0.5) * blur;
                    let m = mix_px(turn(a, e * half + d, z), turn(b, (e - 1.0) * half + d, z), smooth(0.4, 0.6, t));
                    (0..4).for_each(|c| sum[c] += m[c] / 8.0);
                }
                sum
            }
            WhipPan => {
                // Both pictures side by side, mirrored in between, run past quickly.
                let e = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
                let speed = 30.0 * t * t * (1.0 - t) * (1.0 - t);
                let mut sum = [0.0; 4];
                for i in 0..24 {
                    let d = (i as f32 + 0.5) / 24.0 - 0.5;
                    let at = fx / wf + e * 3.0 + d * speed * 0.35;
                    let m = if at < 1.5 { a.sample(at * wf, fy, Beyond::Mirror) } else { b.sample((at - 3.0) * wf, fy, Beyond::Mirror) };
                    (0..4).for_each(|c| sum[c] += m[c] / 24.0);
                }
                sum
            }
            Glitch => {
                let k = (t * std::f32::consts::PI).sin();
                let step = (t * 14.0) as i64;
                let row = (fy / hf * 26.0) as i64;
                let hit = hash(row, step, 11) < k;
                let d = if hit { (hash(row, step, 12) - 0.5) * wf * 0.3 * k } else { 0.0 };
                let new = hash(row, step, 13) * 0.6 + 0.2 < t;
                let i = if new { b } else { a };
                let split = wf * 0.02 * k;
                let (r, g, bl) = (
                    i.sample(fx + d + split, fy, Beyond::Mirror),
                    i.sample(fx + d, fy, Beyond::Mirror),
                    i.sample(fx + d - split, fy, Beyond::Mirror),
                );
                [r[0], g[1], bl[2], g[3]]
            }
            LightLeak => {
                let m = mix_px(p, q, smooth(0.35, 0.65, t));
                let k = (t * std::f32::consts::PI).sin();
                let n = clouds(fx / hf * 1.1 - t * 1.6, fy / hf * 0.8, t * 1.3, 2.0);
                let glow = (k * 1.5 * smooth(0.25, 0.85, n + k * 0.35)).min(1.4);
                let warm = [1.0, 0.55, 0.2];
                let mut o = m;
                for c in 0..3 {
                    let g = glow * (warm[c] + (1.0 - warm[c]) * smooth(0.7, 1.4, glow)) * m[3];
                    o[c] = m[c] + g * (1.0 - m[c].min(1.0));
                }
                o
            }
            _ => mix_px(p, q, t),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_kind_starts_and_ends_clean_and_stays_solid() {
        let a = Image::from_fn(96, 54, |x, y| [0.8, x as f32 / 96.0, y as f32 / 54.0, 1.0]);
        let b = Image::from_fn(96, 54, |x, y| [0.1, y as f32 / 54.0, x as f32 / 96.0, 1.0]);
        let far = |p: &Image, q: &Image| {
            let sum: f32 = p.px.iter().zip(&q.px).flat_map(|(p, q)| (0..3).map(move |c| (p[c] - q[c]).abs())).sum();
            sum / (96.0 * 54.0 * 3.0)
        };
        for k in TransitionKind::VIDEO {
            for (t, side) in [(0.004, &a), (0.996, &b)] {
                let m = mix(*k, t, &a, &b);
                assert!(far(&m, side) < 0.03, "{k:?} at {t}: {}", far(&m, side));
            }
            for t in [0.2, 0.5, 0.8] {
                let m = mix(*k, t, &a, &b);
                assert!(m.px.iter().all(|p| p[3] > 0.999 && p.iter().all(|v| v.is_finite())), "{k:?} at {t}");
            }
            let m = mix(*k, 0.5, &a, &b);
            assert!(far(&m, &a) > 0.02 && far(&m, &b) > 0.02, "{k:?} does something in the middle");
        }
    }

    #[test]
    fn wipes_run_where_they_say() {
        let (a, b) = (Image::new(100, 50, [0.0, 0.0, 0.0, 1.0]), Image::new(100, 50, [1.0; 4]));
        let at = |k, x: usize, y: usize| mix(k, 0.3, &a, &b).at(x, y)[0] > 0.5;
        assert!(at(TransitionKind::WipeRight, 10, 25) && !at(TransitionKind::WipeRight, 60, 25));
        assert!(at(TransitionKind::WipeLeft, 90, 25) && !at(TransitionKind::WipeLeft, 40, 25));
        assert!(at(TransitionKind::WipeDown, 50, 5) && !at(TransitionKind::WipeDown, 50, 40));
        assert!(at(TransitionKind::WipeUp, 50, 45) && !at(TransitionKind::WipeUp, 50, 10));
        assert!(at(TransitionKind::IrisCircle, 50, 25) && !at(TransitionKind::IrisCircle, 2, 2));
    }
}
