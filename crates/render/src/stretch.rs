// SPDX-License-Identifier: GPL-3.0-or-later
//! Changing speed without changing pitch, and pitch without changing speed: pieces of the
//! sound are laid over each other where they fit best (WSOLA), then read at another rate.

use crate::dsp::Fx;
use std::collections::VecDeque;

/// Length of the overlap, and how far around the wanted place the best fit is looked for.
const HOP: usize = 960;
const SEEK: i64 = 480;
const COARSE: usize = 8;
/// Samples kept before the reading place: enough for a pitch five octaves up.
const MARGIN: usize = WINGS * 33;

/// Zero crossings of the kernel on each side, and steps of its table between two of them.
const WINGS: usize = 12;
const FINE: usize = 256;

/// Windowed sinc from its middle outwards.
fn kernel() -> &'static [f32] {
    static T: std::sync::OnceLock<Vec<f32>> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        (0..=WINGS * FINE + 1)
            .map(|i| {
                let x = i as f64 / FINE as f64 * std::f64::consts::PI;
                let sinc = if i == 0 { 1.0 } else { x.sin() / x };
                let w = (i as f64 / (WINGS * FINE) as f64).min(1.0) * std::f64::consts::PI;
                (sinc * (0.42 + 0.5 * w.cos() + 0.08 * (2.0 * w).cos())) as f32
            })
            .collect()
    })
}

/// Samples needed on each side of a place read at a speed.
pub fn margin(step: f64) -> usize {
    (WINGS as f64 * step.abs().max(1.0)).ceil() as usize + 1
}

/// The sound between two samples. Faster than normal, notes too high to be kept are left out
/// first.
#[inline]
pub fn between(at: impl Fn(usize) -> [f32; 2], x: f64, step: f64) -> [f32; 2] {
    let cut = 1.0 / step.abs().max(1.0);
    if cut == 1.0 && x.fract() == 0.0 {
        return at(x as usize);
    }
    let (k, half) = (kernel(), WINGS as f64 / cut);
    let (a, b) = ((x - half).ceil() as usize, (x + half).floor() as usize);
    let mut o = [0.0f32; 2];
    for i in a..=b {
        let u = ((i as f64 - x).abs() * cut * FINE as f64) as f32;
        let j = u as usize;
        let w = k[j] + (k[(j + 1).min(k.len() - 1)] - k[j]) * (u - j as f32);
        let s = at(i);
        o[0] += s[0] * w;
        o[1] += s[1] * w;
    }
    [o[0] * cut as f32, o[1] * cut as f32]
}

/// A sound whose samples can be asked for at any place: fills interleaved stereo from there.
pub type Read<'a> = &'a mut dyn FnMut(i64, &mut [f32]);

/// Makes a continuous sound out of a source that is run through at any speed.
#[derive(Default)]
pub struct Stretch {
    ready: VecDeque<[f32; 2]>,
    /// Where the piece laid last would go on by itself.
    follow: Option<i64>,
    /// Moment of the output at which the next piece begins to sound.
    moment: f64,
    /// Position between two ready samples, for the pitch.
    phase: f64,
}

impl Stretch {
    /// Fills `n` samples of `out`. `place` tells the wanted source place for each moment of the
    /// output (in samples from the start of this stretch); `pitch` is the factor by which the
    /// sound gets higher.
    pub fn run(&mut self, n: usize, pitch: f64, place: &dyn Fn(f64) -> f64, read: Read, out: &mut [f32]) {
        let wide = margin(pitch);
        let mut at = 0;
        while at < n {
            while self.ready.len() < self.phase as usize + wide + 1 {
                self.piece(pitch, place, read);
            }
            let have = self.ready.len() - wide - 1;
            while at < n && (self.phase as usize) <= have {
                let s = between(|i| self.ready.get(i).copied().unwrap_or([0.0; 2]), self.phase.max(wide as f64), pitch);
                out[at * 2..at * 2 + 2].copy_from_slice(&s);
                self.phase += pitch;
                at += 1;
            }
            let gone = (self.phase as usize).saturating_sub(MARGIN).min(self.ready.len());
            self.ready.drain(..gone);
            self.phase -= gone as f64;
        }
    }

    fn piece(&mut self, pitch: f64, place: &dyn Fn(f64) -> f64, read: Read) {
        let want = place(self.moment).round() as i64;
        let mut start = want;
        if let Some(f) = self.follow {
            if want != f {
                start = Self::fit(f, want, read);
            }
            let (mut a, mut b) = (vec![0.0f32; HOP * 2], vec![0.0f32; HOP * 2]);
            read(f, &mut a);
            if start == f {
                self.ready.extend(a.chunks_exact(2).map(|s| [s[0], s[1]]));
            } else {
                read(start, &mut b);
                for i in 0..HOP {
                    let k = 0.5 - 0.5 * ((i as f32 + 0.5) / HOP as f32 * std::f32::consts::PI).cos();
                    self.ready.push_back([a[i * 2] * (1.0 - k) + b[i * 2] * k, a[i * 2 + 1] * (1.0 - k) + b[i * 2 + 1] * k]);
                }
            }
        } else {
            // A little of what comes before, for reading between samples.
            let mut b = vec![0.0f32; (HOP + MARGIN) * 2];
            read(start - MARGIN as i64, &mut b);
            self.ready.extend(b.chunks_exact(2).map(|s| [s[0], s[1]]));
            self.phase = MARGIN as f64;
        }
        self.follow = Some(start + HOP as i64);
        self.moment += HOP as f64 / pitch;
    }

    /// The place near `want` whose sound is most like what follows at `follow`.
    fn fit(follow: i64, want: i64, read: Read) -> i64 {
        let mono = |v: &[f32]| v.chunks_exact(2).map(|s| s[0] + s[1]).collect::<Vec<f32>>();
        let mut a = vec![0.0f32; HOP * 2];
        read(follow, &mut a);
        let mut b = vec![0.0f32; (HOP + 2 * SEEK as usize) * 2];
        read(want - SEEK, &mut b);
        let (a, b) = (mono(&a), mono(&b));
        let score = |d: usize, every: usize| {
            let (mut c, mut e) = (0.0f32, 1e-9f32);
            for i in (0..HOP).step_by(every) {
                c += a[i] * b[d + i];
                e += b[d + i] * b[d + i];
            }
            c / e.sqrt()
        };
        // First a rough look at few samples, then the exact place around the best one.
        let best = (0..=2 * SEEK as usize).step_by(3).max_by(|x, y| score(*x, COARSE).total_cmp(&score(*y, COARSE))).unwrap();
        let (lo, hi) = (best.saturating_sub(4), (best + 4).min(2 * SEEK as usize));
        let best = (lo..=hi).max_by(|x, y| score(*x, 1).total_cmp(&score(*y, 1))).unwrap();
        want - SEEK + best as i64
    }
}

/// The pitch effect for tracks and buses, where the sound comes as a stream.
pub struct Shifter {
    past: VecDeque<[f32; 2]>,
    /// Place of `past[0]` in the stream, and samples given out.
    first: i64,
    given: i64,
    s: Stretch,
}

/// Enough for a piece, the search around it, and reading ahead at a pitch two octaves up.
pub const LATE: i64 = (HOP as i64 + SEEK) * 5;

impl Shifter {
    pub fn new() -> Self {
        Self { past: vec![[0.0; 2]; LATE as usize + MARGIN].into(), first: -LATE - MARGIN as i64, given: 0, s: Stretch::default() }
    }
}

impl Fx for Shifter {
    fn run(&mut self, buf: &mut [f32], v: &[f32], _: Option<&[f32]>) {
        self.past.extend(buf.chunks_exact(2).map(|s| [s[0], s[1]]));
        let n = buf.len() / 2;
        let pitch = 2f64.powf((v[0] + v[1] / 100.0) as f64 / 12.0);
        let (past, first) = (&self.past, self.first);
        let mut read = |at: i64, out: &mut [f32]| {
            for (i, o) in out.chunks_exact_mut(2).enumerate() {
                let s = usize::try_from(at + i as i64 - first).ok().and_then(|k| past.get(k)).copied().unwrap_or([0.0; 2]);
                o.copy_from_slice(&s);
            }
        };
        self.s.run(n, pitch, &|m| m - LATE as f64, &mut read, buf);
        self.given += n as i64;
        // Older than the search ever goes back.
        while self.first < self.given - LATE - 4 * HOP as i64 && self.past.len() > 1 {
            self.past.pop_front();
            self.first += 1;
        }
    }
    fn latency(&self) -> usize {
        LATE as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    /// Frequency by counting zero crossings.
    fn pitch_of(x: &[f32]) -> f32 {
        let m: Vec<f32> = x.iter().step_by(2).copied().collect();
        let up: Vec<f32> = m.windows(2).enumerate().filter(|(_, w)| w[0] < 0.0 && w[1] >= 0.0).map(|(i, w)| i as f32 + w[0] / (w[0] - w[1])).collect();
        (up.len() - 1) as f32 * 48_000.0 / (up[up.len() - 1] - up[0])
    }

    fn tone(at: i64, out: &mut [f32]) {
        for (i, o) in out.chunks_exact_mut(2).enumerate() {
            let v = ((at + i as i64) as f32 * 440.0 * TAU / 48_000.0).sin() * 0.5;
            o.fill(v);
        }
    }

    #[test]
    fn speed_changes_and_the_pitch_stays() {
        for speed in [0.5, 0.8, 1.0, 1.5, 2.0] {
            let mut s = Stretch::default();
            let mut out = vec![0.0; 48_000 * 2];
            s.run(48_000, 1.0, &|m| m * speed, &mut |a, o| tone(a, o), &mut out);
            assert!((pitch_of(&out) - 440.0).abs() < 1.5, "{} at {speed}", pitch_of(&out));
            // No holes and no clicks.
            let jump = out.chunks_exact(2).map(|s| s[0]).collect::<Vec<_>>().windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
            assert!(jump < 0.5 * 440.0 * TAU / 48_000.0 * 1.3, "{jump} at {speed}");
            let quiet = out.chunks(960).map(|c| c.iter().fold(0.0f32, |m, v| m.max(v.abs()))).fold(1.0, f32::min);
            assert!(quiet > 0.42, "{quiet} at {speed}");
        }
    }

    #[test]
    fn reading_faster_keeps_what_fits_and_drops_the_rest() {
        let level = |f: f32, step: f64| {
            let src: Vec<[f32; 2]> = (0..40_000).map(|i| [(i as f32 * f * TAU / 48_000.0).sin(); 2]).collect();
            let o: Vec<f32> = (0..4000).map(|i| between(|k| src[k], 2000.3 + i as f64 * step, step)[0]).collect();
            (o.iter().map(|v| v * v).sum::<f32>() / 2000.0).sqrt()
        };
        for step in [0.37, 1.0, 2.0, 4.0] {
            assert!((level(1000.0, step) - 1.0).abs() < 0.01, "{step}: {}", level(1000.0, step));
        }
        // 16 kHz at double speed would be 32 kHz, which 48 kHz sound cannot hold.
        assert!(level(16_000.0, 2.0) < 0.002 && level(16_000.0, 1.3) > 0.9);
    }

    #[test]
    fn the_pitch_changes_and_the_speed_stays() {
        for (st, want) in [(12.0, 880.0), (-12.0, 220.0), (7.0, 659.26), (0.0, 440.0)] {
            let mut s = Stretch::default();
            let mut out = vec![0.0; 48_000 * 2];
            s.run(48_000, 2f64.powf(st / 12.0), &|m| m, &mut |a, o| tone(a, o), &mut out);
            assert!((pitch_of(&out) - want).abs() < want * 0.004, "{} for {want}", pitch_of(&out));
        }
        let mut x = vec![0.0; 48_000 * 2 * 2];
        tone(0, &mut x);
        let mut f = Shifter::new();
        x.chunks_mut(1026).for_each(|c| f.run(c, &[5.0, 0.0], None));
        assert!((pitch_of(&x[60_000..]) - 587.33).abs() < 3.0, "{}", pitch_of(&x[60_000..]));
        // The sound comes out as much later as it says.
        let mut x = vec![0.0; 48_000 * 2];
        x[20_000..20_400].fill(0.5);
        let mut f = Shifter::new();
        x.chunks_mut(770).for_each(|c| f.run(c, &[0.0, 0.0], None));
        assert_eq!(x.iter().position(|v| *v > 0.25).unwrap(), 20_000 + f.latency() * 2);
    }
}
