// SPDX-License-Identifier: GPL-3.0-or-later
//! Loudness after ITU-R BS.1770 and EBU R 128: momentary, short-term, integrated, range, and
//! the true peak.

use crate::dsp::RATE;
use std::collections::VecDeque;

#[derive(Clone, Copy, Default)]
struct Filter {
    b: [f64; 3],
    a: [f64; 2],
    z: [[f64; 2]; 2],
}

impl Filter {
    fn step(&mut self, ch: usize, x: f64) -> f64 {
        let z = &mut self.z[ch];
        let y = self.b[0] * x + z[0];
        z[0] = self.b[1] * x - self.a[0] * y + z[1];
        z[1] = self.b[2] * x - self.a[1] * y;
        y
    }
}

/// Coefficients for 48 kHz as printed in BS.1770.
const HEAD: Filter = Filter {
    b: [1.53512485958697, -2.69169618940638, 1.19839281085285],
    a: [-1.69065929318241, 0.73248077421585],
    z: [[0.0; 2]; 2],
};
const LOW_CUT: Filter = Filter { b: [1.0, -2.0, 1.0], a: [-1.99004745483398, 0.99007225036621], z: [[0.0; 2]; 2] };

const STEP: usize = 4800;

pub struct Loudness {
    head: Filter,
    cut: Filter,
    sum: f64,
    n: usize,
    /// Mean square of every tenth of a second.
    parts: Vec<f32>,
    recent: VecDeque<f32>,
    peak: f32,
    last: [[f32; 12]; 2],
}

impl Default for Loudness {
    fn default() -> Self {
        Self { head: HEAD, cut: LOW_CUT, sum: 0.0, n: 0, parts: Vec::new(), recent: VecDeque::new(), peak: 0.0, last: [[0.0; 12]; 2] }
    }
}

fn lufs(mean: f64) -> f64 {
    if mean <= 1e-12 { -120.0 } else { -0.691 + 10.0 * mean.log10() }
}

/// Three samples between two neighbours: a windowed sinc in four phases.
fn between() -> &'static [[f32; 12]; 3] {
    static T: std::sync::OnceLock<[[f32; 12]; 3]> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        std::array::from_fn(|p| {
            let f = (p + 1) as f64 / 4.0;
            let w: [f64; 12] = std::array::from_fn(|i| {
                let x = i as f64 - 5.0 - f;
                let s = if x.abs() < 1e-9 { 1.0 } else { (std::f64::consts::PI * x).sin() / (std::f64::consts::PI * x) };
                s * (0.5 + 0.5 * (std::f64::consts::PI * x / 6.5).cos())
            });
            let sum: f64 = w.iter().sum();
            w.map(|v| (v / sum) as f32)
        })
    })
}

impl Loudness {
    pub fn push(&mut self, buf: &[f32]) {
        let table = between();
        for s in buf.chunks_exact(2) {
            for ch in 0..2 {
                let y = self.cut.step(ch, self.head.step(ch, s[ch] as f64));
                self.sum += y * y;
                let l = &mut self.last[ch];
                l.rotate_left(1);
                l[11] = s[ch];
                self.peak = self.peak.max(s[ch].abs());
                // Only near the top can the curve between two samples be higher than all before.
                if s[ch].abs() > self.peak * 0.6 || l[5].abs() > self.peak * 0.6 {
                    for t in table {
                        let v: f32 = t.iter().zip(l.iter()).map(|(a, b)| a * b).sum();
                        self.peak = self.peak.max(v.abs());
                    }
                }
            }
            self.n += 1;
            if self.n == STEP {
                let m = (self.sum / STEP as f64) as f32;
                self.parts.push(m);
                self.recent.push_back(m);
                if self.recent.len() > 30 {
                    self.recent.pop_front();
                }
                (self.sum, self.n) = (0.0, 0);
            }
        }
    }

    fn over(&self, n: usize) -> f64 {
        let k = self.recent.len().min(n);
        let sum: f64 = self.recent.iter().rev().take(k).map(|v| *v as f64).sum();
        lufs(sum / n as f64)
    }

    /// Over 400 ms.
    pub fn momentary(&self) -> f64 {
        self.over(4)
    }

    /// Over 3 s.
    pub fn short_term(&self) -> f64 {
        self.over(30)
    }

    /// Over everything so far, without the silent parts.
    pub fn integrated(&self) -> f64 {
        let blocks: Vec<f64> = self.parts.windows(4).map(|w| w.iter().map(|v| *v as f64).sum::<f64>() / 4.0).collect();
        let mean = |low: f64| {
            let v: Vec<f64> = blocks.iter().copied().filter(|b| lufs(*b) > low).collect();
            if v.is_empty() { 0.0 } else { v.iter().sum::<f64>() / v.len() as f64 }
        };
        let first = mean(-70.0);
        if first <= 0.0 {
            return -120.0;
        }
        lufs(mean((lufs(first) - 10.0).max(-70.0)))
    }

    /// Spread between quiet and loud parts, in LU.
    pub fn range(&self) -> f64 {
        let mut v: Vec<f64> = self.parts.windows(30).step_by(10).map(|w| w.iter().map(|v| *v as f64).sum::<f64>() / 30.0).collect();
        v.retain(|b| lufs(*b) > -70.0);
        if v.is_empty() {
            return 0.0;
        }
        let low = lufs(v.iter().sum::<f64>() / v.len() as f64) - 20.0;
        let mut l: Vec<f64> = v.into_iter().map(lufs).filter(|b| *b > low).collect();
        if l.is_empty() {
            return 0.0;
        }
        l.sort_by(f64::total_cmp);
        let at = |p: f64| l[((l.len() - 1) as f64 * p).round() as usize];
        at(0.95) - at(0.10)
    }

    /// Highest point of the curve, in dBTP.
    pub fn true_peak(&self) -> f64 {
        20.0 * (self.peak.max(1e-6) as f64).log10()
    }

    pub fn seconds(&self) -> f64 {
        self.parts.len() as f64 * STEP as f64 / RATE as f64
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::dsp::{gain, tone};

    #[test]
    fn the_test_signals_of_the_ebu_read_right() {
        // Tech 3341: a stereo sine of 1000 Hz at -23 dBFS reads -23 LUFS.
        let read = |parts: &[(f32, usize)]| {
            let mut l = Loudness::default();
            for (db, seconds) in parts {
                l.push(&tone(1000.0, gain(*db), seconds * 48_000));
            }
            l
        };
        let l = read(&[(-23.0, 20)]);
        assert!((l.integrated() + 23.0).abs() < 0.1 && (l.momentary() + 23.0).abs() < 0.1 && (l.short_term() + 23.0).abs() < 0.1);
        assert!((read(&[(-33.0, 20)]).integrated() + 33.0).abs() < 0.1);
        // Case 3: quiet parts around it do not count.
        assert!((read(&[(-36.0, 10), (-23.0, 60), (-36.0, 10)]).integrated() + 23.0).abs() < 0.1);
        // Tech 3342: 20 s at -20 and 20 s at -30 make a range of 10 LU.
        assert!((read(&[(-20.0, 20), (-30.0, 20)]).range() - 10.0).abs() < 1.0);
    }

    #[test]
    fn peaks_between_samples_are_found() {
        // A quarter of the sample rate, a phase of 45 degrees: samples reach only 0.707.
        let x: Vec<f32> = (0..4800).flat_map(|i| [((i as f32 * 0.25 + 0.125) * std::f32::consts::TAU).sin() * 0.5; 2]).collect();
        let mut l = Loudness::default();
        l.push(&x);
        assert!((l.true_peak() + 6.02).abs() < 0.3, "{}", l.true_peak());
    }
}
