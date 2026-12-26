// SPDX-License-Identifier: GPL-3.0-or-later
//! Keyframed numbers. Key positions are clip-local frames.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Interp {
    #[default]
    Linear,
    /// Leaves the key slowly.
    EaseOut,
    /// Arrives at the next key slowly.
    EaseIn,
    EaseInOut,
    /// Holds the value until the next key.
    Hold,
    /// A curve of its own: the two handles of a cubic Bezier, as thousandths of the segment's
    /// length and of its change (time and value of the first, then of the second).
    Bezier([i16; 4]),
}

impl Interp {
    pub const ALL: [Interp; 5] =
        [Interp::Linear, Interp::EaseIn, Interp::EaseOut, Interp::EaseInOut, Interp::Hold];

    pub fn label(self) -> &'static str {
        match self {
            Interp::Linear => "Linear",
            Interp::EaseIn => "Ease In",
            Interp::EaseOut => "Ease Out",
            Interp::EaseInOut => "Ease In and Out",
            Interp::Hold => "Hold",
            Interp::Bezier(_) => "Curve",
        }
    }

    /// The handles of the curve, as parts of the segment.
    pub fn handles(self) -> Option<[f64; 4]> {
        const A: f64 = 1.0 / 3.0;
        const B: f64 = 2.0 / 3.0;
        Some(match self {
            Interp::Linear => [A, A, B, B],
            Interp::EaseOut => [A, 0.0, B, B],
            Interp::EaseIn => [A, A, B, 1.0],
            Interp::EaseInOut => [A, 0.0, B, 1.0],
            Interp::Hold => return None,
            Interp::Bezier(b) => b.map(|v| v as f64 / 1000.0),
        })
    }

    /// The curve with these handles; one of the usual ones when it is the same.
    pub fn with_handles(h: [f64; 4]) -> Self {
        let h = [h[0].clamp(0.0, 1.0), h[1], h[2].clamp(0.0, 1.0), h[3]].map(|v| (v * 1000.0).round().clamp(-32_000.0, 32_000.0) as i16);
        let same = |i: &Interp| i.handles().is_some_and(|k| k.iter().zip(h).all(|(a, b)| (a * 1000.0 - b as f64).abs() <= 1.0));
        [Interp::Linear, Interp::EaseIn, Interp::EaseOut, Interp::EaseInOut].into_iter().find(same).unwrap_or(Interp::Bezier(h))
    }

    /// Where on its Bezier a segment is at a part of the time.
    fn along(self, t: f64) -> f64 {
        let Interp::Bezier(_) = self else { return t };
        let [a, _, b, _] = self.handles().unwrap();
        let x = |s: f64| {
            let u = 1.0 - s;
            3.0 * u * u * s * a + 3.0 * u * s * s * b + s * s * s
        };
        let (mut low, mut high) = (0.0, 1.0);
        for _ in 0..40 {
            let mid = (low + high) / 2.0;
            if x(mid) < t { low = mid } else { high = mid }
        }
        (low + high) / 2.0
    }

    /// The curves of both halves when the segment is parted at a part of its time, so that the
    /// movement stays the same.
    fn parted(self, t: f64) -> Option<(Self, Self)> {
        let [ax, ay, bx, by] = self.handles()?;
        let s = self.along(t);
        let mix = |p: (f64, f64), q: (f64, f64)| (p.0 + (q.0 - p.0) * s, p.1 + (q.1 - p.1) * s);
        let (p0, p1, p2, p3) = ((0.0, 0.0), (ax, ay), (bx, by), (1.0, 1.0));
        let (a, b, c) = (mix(p0, p1), mix(p1, p2), mix(p2, p3));
        let (d, e) = (mix(a, b), mix(b, c));
        let m = mix(d, e);
        // Each half as parts of its own length and change.
        let own = |from: (f64, f64), to: (f64, f64), p: (f64, f64), q: (f64, f64)| {
            let part = |v: f64, a: f64, b: f64, flat: f64| if (b - a).abs() < 1e-9 { flat } else { (v - a) / (b - a) };
            Interp::with_handles([
                part(p.0, from.0, to.0, 0.0),
                part(p.1, from.1, to.1, 0.0),
                part(q.0, from.0, to.0, 1.0),
                part(q.1, from.1, to.1, 1.0),
            ])
        };
        Some((own(p0, m, a, d), own(m, p3, e, c)))
    }

    /// Way covered at a part of the time.
    pub fn at(self, t: f64) -> f64 {
        // Cubic Bezier with handles a third of the segment long: flat handles ease.
        match self {
            Interp::Linear => t,
            Interp::EaseOut => t * t * (2.0 - t),
            Interp::EaseIn => t * (1.0 + t - t * t),
            Interp::EaseInOut => t * t * (3.0 - 2.0 * t),
            Interp::Hold => 0.0,
            Interp::Bezier(_) => {
                let [_, a, _, b] = self.handles().unwrap();
                let s = self.along(t);
                let u = 1.0 - s;
                3.0 * u * u * s * a + 3.0 * u * s * s * b + s * s * s
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Key {
    pub frame: i64,
    pub value: f64,
    /// Shape of the segment that starts at this key.
    #[serde(default)]
    pub interp: Interp,
}

/// A number that may be animated. Without keys it is `base`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Anim {
    pub base: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub keys: Vec<Key>,
}

impl Anim {
    pub fn new(base: f64) -> Self {
        Self { base, keys: Vec::new() }
    }

    pub fn is_animated(&self) -> bool {
        !self.keys.is_empty()
    }

    pub fn at(&self, frame: i64) -> f64 {
        self.at_f(frame as f64)
    }

    /// Value at a fractional frame (the audio mixer reads between frames).
    pub fn at_f(&self, frame: f64) -> f64 {
        let i = self.keys.partition_point(|k| k.frame as f64 <= frame);
        if self.keys.is_empty() {
            return self.base;
        }
        if i == 0 {
            return self.keys[0].value;
        }
        let a = &self.keys[i - 1];
        let Some(b) = self.keys.get(i) else { return a.value };
        let t = (frame - a.frame as f64) / (b.frame - a.frame) as f64;
        a.value + (b.value - a.value) * a.interp.at(t)
    }

    pub fn key_at(&self, frame: i64) -> Option<usize> {
        self.keys.binary_search_by_key(&frame, |k| k.frame).ok()
    }

    /// Adds a key or replaces the value of the one already there.
    pub fn set_key(&mut self, frame: i64, value: f64) {
        match self.keys.binary_search_by_key(&frame, |k| k.frame) {
            Ok(i) => self.keys[i].value = value,
            Err(i) => {
                let interp = if i > 0 { self.keys[i - 1].interp } else { Interp::Linear };
                self.keys.insert(i, Key { frame, value, interp });
            }
        }
    }

    /// The inspector's rule: an animated value gets a key here, a plain one just changes.
    pub fn set_value(&mut self, frame: i64, value: f64) {
        if self.is_animated() {
            self.set_key(frame, value);
        } else {
            self.base = value;
        }
    }

    pub fn toggle_key(&mut self, frame: i64) {
        if let Some(i) = self.key_at(frame) {
            let v = self.keys.remove(i).value;
            if self.keys.is_empty() {
                self.base = v;
            }
        } else {
            self.insert_key(frame);
        }
    }

    /// Adds a key on the curve without changing the movement.
    pub fn insert_key(&mut self, frame: i64) {
        let v = self.at(frame);
        let i = self.keys.partition_point(|k| k.frame <= frame);
        let parted = match (i.checked_sub(1).and_then(|i| self.keys.get(i)), self.keys.get(i)) {
            (Some(a), Some(b)) if a.frame < frame => a.interp.parted((frame - a.frame) as f64 / (b.frame - a.frame) as f64),
            _ => None,
        };
        self.set_key(frame, v);
        if let Some((a, b)) = parted {
            (self.keys[i - 1].interp, self.keys[i].interp) = (a, b);
        }
    }

    pub fn shift(&mut self, by: i64) {
        for k in &mut self.keys {
            k.frame += by;
        }
    }

    /// Takes out keys that straight lines between their neighbours replace to within
    /// `tolerance`, as after recording a movement by hand.
    pub fn simplify(&mut self, range: std::ops::RangeInclusive<i64>, tolerance: f64) {
        fn keep(k: &[Key], tolerance: f64, out: &mut Vec<i64>) {
            let (Some(a), Some(b)) = (k.first(), k.last()) else { return };
            let off = |x: &Key| {
                let t = (x.frame - a.frame) as f64 / (b.frame - a.frame).max(1) as f64;
                (x.value - a.value - (b.value - a.value) * t).abs()
            };
            let far = (1..k.len().saturating_sub(1)).max_by(|i, j| off(&k[*i]).total_cmp(&off(&k[*j])));
            match far.filter(|i| off(&k[*i]) > tolerance) {
                Some(i) => {
                    keep(&k[..=i], tolerance, out);
                    keep(&k[i..], tolerance, out);
                }
                None => out.extend([a.frame, b.frame]),
            }
        }
        let part: Vec<Key> = self.keys.iter().copied().filter(|k| range.contains(&k.frame)).collect();
        let mut stay = Vec::new();
        keep(&part, tolerance, &mut stay);
        self.keys.retain(|k| !range.contains(&k.frame) || stay.contains(&k.frame));
    }

    pub fn prev_key(&self, frame: i64) -> Option<i64> {
        self.keys.iter().rev().find(|k| k.frame < frame).map(|k| k.frame)
    }

    pub fn next_key(&self, frame: i64) -> Option<i64> {
        self.keys.iter().find(|k| k.frame > frame).map(|k| k.frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn own_curves_move_as_drawn_and_can_be_parted() {
        // The same as the easing it is made of.
        let c = Interp::Bezier([333, 0, 667, 1000]);
        assert!((0..=20).all(|i| (c.at(i as f64 / 20.0) - Interp::EaseInOut.at(i as f64 / 20.0)).abs() < 2e-3));
        assert_eq!(Interp::with_handles([0.333, 0.0, 0.667, 1.0]), Interp::EaseInOut);
        // One that shoots past the end and comes back.
        let over = Interp::with_handles([0.2, 1.6, 0.6, 1.0]);
        assert!((0..100).any(|i| over.at(i as f64 / 100.0) > 1.05) && (over.at(1.0) - 1.0).abs() < 1e-9 && over.at(0.0).abs() < 1e-9);
        // A new key in the middle leaves the movement as it was.
        for interp in [over, Interp::EaseOut, Interp::EaseInOut, Interp::Linear, Interp::Hold] {
            let a = Anim { base: 0.0, keys: vec![Key { frame: 10, value: 5.0, interp }, Key { frame: 110, value: 45.0, interp: Interp::Linear }] };
            let mut b = a.clone();
            b.toggle_key(47);
            assert_eq!(b.keys.len(), 3);
            for f in 0..130 {
                assert!((a.at(f) - b.at(f)).abs() < 0.2, "{interp:?} at {f}: {} {}", a.at(f), b.at(f));
            }
        }
        let text = serde_json::to_string(&over).unwrap();
        assert_eq!(serde_json::from_str::<Interp>(&text).unwrap(), over);
    }

    #[test]
    fn a_recorded_movement_needs_few_keys() {
        let mut a = Anim::default();
        let f = |i: i64| if i < 40 { 0.0 } else if i < 60 { (i - 40) as f64 * -0.5 } else { -10.0 };
        (0..=100).for_each(|i| a.set_key(i, f(i)));
        a.set_key(150, 3.0);
        a.simplify(0..=100, 0.2);
        assert!(a.keys.len() <= 6, "{}", a.keys.len());
        assert!((0..=100).all(|i| (a.at(i) - f(i)).abs() <= 0.5));
        assert_eq!(a.at(150), 3.0);
    }

    #[test]
    fn interpolates_and_holds_the_ends() {
        let mut a = Anim::new(5.0);
        assert_eq!(a.at(100), 5.0);
        a.set_key(10, 0.0);
        a.set_key(20, 10.0);
        assert_eq!(a.at(0), 0.0);
        assert_eq!(a.at(15), 5.0);
        assert_eq!(a.at(99), 10.0);
        a.keys[0].interp = Interp::Hold;
        assert_eq!(a.at(19), 0.0);
        assert_eq!(a.at(20), 10.0);
    }

    #[test]
    fn eases_meet_their_ends_and_never_overshoot() {
        for i in Interp::ALL {
            let mut last = 0.0;
            for s in 0..=100 {
                let v = i.at(s as f64 / 100.0);
                assert!((0.0..=1.0 + 1e-12).contains(&v) && v >= last - 1e-12, "{i:?} {s}");
                last = v;
            }
            if i != Interp::Hold {
                assert!((last - 1.0).abs() < 1e-12);
            }
        }
    }

    #[test]
    fn removing_the_last_key_keeps_the_value() {
        let mut a = Anim::new(1.0);
        a.set_key(3, 7.0);
        a.toggle_key(3);
        assert_eq!(a, Anim::new(7.0));
    }
}
