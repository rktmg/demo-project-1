// SPDX-License-Identifier: GPL-3.0-or-later
//! Drawn outlines for masks and power windows, and the motion a tracker found.

use serde::{Deserialize, Serialize};

/// A corner of an outline with its two Bezier handles, both relative to the corner. Lengths are
/// fractions of the picture's height, so a shape keeps its form on every picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PathPoint {
    pub x: f32,
    pub y: f32,
    #[serde(default)]
    pub before: (f32, f32),
    #[serde(default)]
    pub after: (f32, f32),
}

impl PathPoint {
    pub fn corner(x: f32, y: f32) -> Self {
        Self { x, y, ..Default::default() }
    }

    pub fn is_smooth(&self) -> bool {
        self.before != (0.0, 0.0) || self.after != (0.0, 0.0)
    }
}

/// An outline that may change its form over time.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct AnimPath {
    pub points: Vec<PathPoint>,
    /// Clip-local frames, sorted.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<(i64, Vec<PathPoint>)>,
}

impl AnimPath {
    pub fn at(&self, frame: i64) -> Vec<PathPoint> {
        let i = self.keys.partition_point(|k| k.0 <= frame);
        let Some(first) = self.keys.first() else { return self.points.clone() };
        if i == 0 {
            return first.1.clone();
        }
        let a = &self.keys[i - 1];
        let Some(b) = self.keys.get(i).filter(|b| b.1.len() == a.1.len()) else { return a.1.clone() };
        let t = (frame - a.0) as f32 / (b.0 - a.0) as f32;
        let mix = |a: f32, b: f32| a + (b - a) * t;
        let pair = |a: (f32, f32), b: (f32, f32)| (mix(a.0, b.0), mix(a.1, b.1));
        a.1.iter()
            .zip(&b.1)
            .map(|(p, q)| PathPoint {
                x: mix(p.x, q.x),
                y: mix(p.y, q.y),
                before: pair(p.before, q.before),
                after: pair(p.after, q.after),
            })
            .collect()
    }

    /// Changes the outline: at a key when it is animated, else as a whole. A new point count
    /// goes into every key, so the outlines still blend.
    pub fn set(&mut self, frame: i64, points: Vec<PathPoint>) {
        if self.keys.is_empty() {
            self.points = points;
            return;
        }
        match self.keys.binary_search_by_key(&frame, |k| k.0) {
            Ok(i) => self.keys[i].1 = points,
            Err(i) => self.keys.insert(i, (frame, points)),
        }
    }

    pub fn toggle_key(&mut self, frame: i64) {
        match self.keys.binary_search_by_key(&frame, |k| k.0) {
            Ok(i) => {
                let old = self.keys.remove(i).1;
                if self.keys.is_empty() {
                    self.points = old;
                }
            }
            Err(i) => {
                let now = self.at(frame);
                self.keys.insert(i, (frame, now));
            }
        }
    }

    pub fn shift(&mut self, by: i64) {
        self.keys.iter_mut().for_each(|k| k.0 += by);
    }

    /// The closed outline as straight lines, fine enough for a picture of `height` pixels.
    pub fn outline(points: &[PathPoint], height: f32) -> Vec<(f32, f32)> {
        let mut out = Vec::new();
        for (i, a) in points.iter().enumerate() {
            let b = &points[(i + 1) % points.len()];
            out.push((a.x, a.y));
            if a.after == (0.0, 0.0) && b.before == (0.0, 0.0) {
                continue;
            }
            let c = [(a.x, a.y), (a.x + a.after.0, a.y + a.after.1), (b.x + b.before.0, b.y + b.before.1), (b.x, b.y)];
            let len: f32 = c.windows(2).map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1)).sum();
            let n = ((len * height / 4.0) as usize).clamp(6, 96);
            for k in 1..n {
                let t = k as f32 / n as f32;
                let u = 1.0 - t;
                let w = [u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t];
                out.push((
                    (0..4).map(|i| w[i] * c[i].0).sum(),
                    (0..4).map(|i| w[i] * c[i].1).sum(),
                ));
            }
        }
        out
    }
}

/// Where something in the picture went, relative to the frame the track began on.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Step {
    /// Movement in picture heights.
    pub x: f32,
    pub y: f32,
    pub scale: f32,
    /// Degrees clockwise.
    pub angle: f32,
}

impl Default for Step {
    fn default() -> Self {
        Self { x: 0.0, y: 0.0, scale: 1.0, angle: 0.0 }
    }
}

/// One step per frame. The point of reference is where the tracked area was at the start.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Motion {
    /// Clip-local frame of `steps[0]`.
    pub first: i64,
    pub steps: Vec<Step>,
    /// Centre of the area at the reference frame, in picture heights from the picture's centre.
    pub origin: (f32, f32),
}

impl Motion {
    pub fn at(&self, frame: i64) -> Step {
        if self.steps.is_empty() {
            return Step::default();
        }
        self.steps[(frame - self.first).clamp(0, self.steps.len() as i64 - 1) as usize]
    }

    /// Where a point that is at `p` in a frame came from; the inverse of `carry`.
    pub fn uncarry(&self, p: (f32, f32), frame: i64) -> (f32, f32) {
        let s = self.at(frame);
        let (sin, cos) = s.angle.to_radians().sin_cos();
        let k = 1.0 / s.scale.max(1e-4);
        let (x, y) = (p.0 - self.origin.0 - s.x, p.1 - self.origin.1 - s.y);
        (self.origin.0 + (x * cos + y * sin) * k, self.origin.1 + (-x * sin + y * cos) * k)
    }

    /// Where a point (in picture heights from the centre) went by a frame.
    pub fn carry(&self, p: (f32, f32), frame: i64) -> (f32, f32) {
        let s = self.at(frame);
        let (sin, cos) = s.angle.to_radians().sin_cos();
        let (x, y) = (p.0 - self.origin.0, p.1 - self.origin.1);
        (
            self.origin.0 + s.x + (x * cos - y * sin) * s.scale,
            self.origin.1 + s.y + (x * sin + y * cos) * s.scale,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outlines_blend_between_keys() {
        let square = |s: f32| vec![PathPoint::corner(-s, -s), PathPoint::corner(s, -s), PathPoint::corner(s, s)];
        let mut p = AnimPath { points: square(1.0), keys: Vec::new() };
        p.toggle_key(0);
        p.set(10, square(2.0));
        assert_eq!(p.at(5), square(1.5));
        assert_eq!((p.at(-4), p.at(40)), (square(1.0), square(2.0)));
        p.shift(-10);
        assert_eq!(p.at(-5), square(1.5));
    }

    #[test]
    fn a_track_carries_points_along() {
        let m = Motion { first: 2, steps: vec![Step::default(), Step { x: 0.1, y: 0.0, scale: 2.0, angle: 90.0 }], origin: (0.5, 0.0) };
        assert_eq!(m.carry((0.6, 0.0), 0), (0.6, 0.0));
        let p = m.carry((0.6, 0.0), 3);
        assert!((p.0 - 0.6).abs() < 1e-6 && (p.1 - 0.2).abs() < 1e-6, "{p:?}");
        let q = m.uncarry(p, 3);
        assert!((q.0 - 0.6).abs() < 1e-6 && q.1.abs() < 1e-6, "{q:?}");
    }
}
