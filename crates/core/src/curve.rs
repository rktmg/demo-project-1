// SPDX-License-Identifier: GPL-3.0-or-later
//! Colour curves: a monotone cubic through a few points of the unit square, so a curve never
//! overshoots between its points (Fritsch-Carlson).

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Curve {
    pub points: Vec<(f32, f32)>,
}

impl Default for Curve {
    fn default() -> Self {
        Self { points: vec![(0.0, 0.0), (1.0, 1.0)] }
    }
}

impl Curve {
    pub fn is_identity(&self) -> bool {
        self.points.iter().all(|p| (p.0 - p.1).abs() < 1e-6)
    }

    /// A curve with no effect for the hue curves: a line at the middle.
    pub fn flat() -> Self {
        Self { points: vec![(0.0, 0.5), (1.0, 0.5)] }
    }

    pub fn is_flat(&self) -> bool {
        self.points.iter().all(|p| (p.1 - 0.5).abs() < 1e-6)
    }

    /// Like `eval`, but the right end continues at the left one, as hues do.
    pub fn eval_round(&self, x: f32) -> f32 {
        let p = &self.points;
        if p.is_empty() {
            return 0.5;
        }
        // Points at both ends of the axis are the same hue; the first one counts.
        let inner: Vec<_> = p.iter().copied().filter(|q| q.0 < 0.9999).collect();
        let (first, last) = (inner[0], inner[inner.len() - 1]);
        let mut points = Vec::with_capacity(inner.len() + 4);
        if inner.len() > 1 {
            let q = inner[inner.len() - 2];
            points.push((q.0 - 1.0, q.1));
        }
        points.push((last.0 - 1.0, last.1));
        points.extend(&inner);
        points.push((first.0 + 1.0, first.1));
        if inner.len() > 1 {
            points.push((inner[1].0 + 1.0, inner[1].1));
        }
        Curve { points }.eval(x.rem_euclid(1.0))
    }

    /// Adds a point and returns its index. Points keep a small distance in x.
    pub fn insert(&mut self, x: f32, y: f32) -> usize {
        let (x, y) = (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0));
        let i = self.points.partition_point(|p| p.0 < x);
        self.points.insert(i, (x, y));
        self.move_point(i, x, y);
        i
    }

    pub fn move_point(&mut self, i: usize, x: f32, y: f32) {
        const GAP: f32 = 0.004;
        let lo = if i == 0 { 0.0 } else { self.points[i - 1].0 + GAP };
        let hi = if i + 1 == self.points.len() { 1.0 } else { self.points[i + 1].0 - GAP };
        self.points[i] = (x.clamp(lo.min(hi), hi.max(lo)), y.clamp(0.0, 1.0));
    }

    pub fn remove(&mut self, i: usize) {
        if self.points.len() > 2 {
            self.points.remove(i);
        }
    }

    pub fn eval(&self, x: f32) -> f32 {
        let p = &self.points;
        let n = p.len();
        if n == 0 {
            return x;
        }
        if x <= p[0].0 {
            return p[0].1;
        }
        if x >= p[n - 1].0 {
            return p[n - 1].1;
        }
        let k = p.partition_point(|q| q.0 <= x) - 1;
        let slope = |i: usize| (p[i + 1].1 - p[i].1) / (p[i + 1].0 - p[i].0).max(1e-6);
        let d = slope(k);
        let tangent = |i: usize| -> f32 {
            if i == 0 {
                slope(0)
            } else if i == n - 1 {
                slope(n - 2)
            } else {
                let (a, b) = (slope(i - 1), slope(i));
                if a * b <= 0.0 { 0.0 } else { (a + b) * 0.5 }
            }
        };
        let (mut m0, mut m1) = (tangent(k), tangent(k + 1));
        if d == 0.0 {
            m0 = 0.0;
            m1 = 0.0;
        } else {
            // Limiting each tangent to three times the slope is enough for monotone segments.
            m0 = d * (m0 / d).clamp(0.0, 3.0);
            m1 = d * (m1 / d).clamp(0.0, 3.0);
        }
        let h = p[k + 1].0 - p[k].0;
        let t = (x - p[k].0) / h;
        let (t2, t3) = (t * t, t * t * t);
        (2.0 * t3 - 3.0 * t2 + 1.0) * p[k].1
            + (t3 - 2.0 * t2 + t) * h * m0
            + (3.0 * t2 - 2.0 * t3) * p[k + 1].1
            + (t3 - t2) * h * m1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identity_and_monotone() {
        let mut c = Curve::default();
        assert!(c.is_identity());
        for i in 0..=20 {
            let x = i as f32 / 20.0;
            assert!((c.eval(x) - x).abs() < 1e-5);
        }
        c.insert(0.25, 0.05);
        c.insert(0.7, 0.95);
        let mut last = -1.0;
        for i in 0..=1000 {
            let y = c.eval(i as f32 / 1000.0);
            assert!(y >= last - 1e-6 && (0.0..=1.0).contains(&y), "at {i}: {y} after {last}");
            last = y;
        }
        assert!((c.eval(0.25) - 0.05).abs() < 1e-5);
    }

    #[test]
    fn hue_curves_meet_at_red() {
        let mut c = Curve::flat();
        assert!(c.is_flat() && c.eval_round(0.3) == 0.5);
        c.insert(0.95, 0.9);
        c.insert(0.4, 0.5);
        assert!((c.eval_round(0.0001) - c.eval_round(0.9999)).abs() < 0.01);
        assert!((c.eval_round(0.95) - 0.9).abs() < 1e-5);
    }
}
