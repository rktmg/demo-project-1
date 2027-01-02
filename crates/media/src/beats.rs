// SPDX-License-Identifier: GPL-3.0-or-later
//! Finding the beat of music: where the sound sets in, the tempo those onsets have in common,
//! and the chain of beats that fits both best.

use crate::pcm::Pcm;
use realfft::RealFftPlanner;

const HOP: usize = 480;
const WINDOW: usize = 1024;
/// Steps per second.
const RATE: f32 = 48_000.0 / HOP as f32;

#[derive(Clone, Debug, PartialEq)]
pub struct Beats {
    pub bpm: f32,
    /// Times in the sound, in microseconds.
    pub at_us: Vec<i64>,
}

/// How much louder each step is than the one before, over all pitches.
fn onsets(read: &mut dyn FnMut(i64, &mut [f32]), steps: usize, stop: &dyn Fn() -> bool, progress: &mut dyn FnMut(f32)) -> Option<Vec<f32>> {
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(WINDOW);
    let shape: Vec<f32> = (0..WINDOW).map(|i| 0.5 - 0.5 * (i as f32 / WINDOW as f32 * std::f32::consts::TAU).cos()).collect();
    let (mut mono, mut spectrum) = (vec![0.0; WINDOW], fft.make_output_vec());
    let mut stereo = vec![0.0; WINDOW * 2];
    let mut before = vec![0.0f32; spectrum.len()];
    let mut out = Vec::with_capacity(steps);
    for s in 0..steps {
        if s % 500 == 0 {
            if stop() {
                return None;
            }
            progress(s as f32 / steps as f32);
        }
        read((s * HOP) as i64 - WINDOW as i64 / 2, &mut stereo);
        for (i, m) in mono.iter_mut().enumerate() {
            *m = (stereo[i * 2] + stereo[i * 2 + 1]) * 0.5 * shape[i];
        }
        fft.process(&mut mono, &mut spectrum).ok()?;
        let mut sum = 0.0;
        for (b, x) in before.iter_mut().zip(&spectrum) {
            let now = (1.0 + 10.0 * x.norm()).ln();
            sum += (now - *b).max(0.0);
            *b = now;
        }
        out.push(if s == 0 { 0.0 } else { sum });
    }
    // What is usual around a step is taken off; only what stands out counts.
    let n = 25;
    let mut total = vec![0.0f64; steps + 1];
    (0..steps).for_each(|i| total[i + 1] = total[i] + out[i] as f64);
    let flat: Vec<f32> = (0..steps)
        .map(|i| {
            let (a, b) = (i.saturating_sub(n), (i + n + 1).min(steps));
            (out[i] - ((total[b] - total[a]) / (b - a) as f64) as f32).max(0.0)
        })
        .collect();
    let power = (flat.iter().map(|x| x * x).sum::<f32>() / steps.max(1) as f32).sqrt();
    (power > 1e-3).then(|| flat.iter().map(|x| x / power).collect())
}

/// Steps between two beats: the distance at which the onsets repeat best. Tempos around 120
/// are likelier than very slow and very fast ones.
fn period(on: &[f32]) -> f32 {
    let score = |lag: usize| -> f32 {
        if lag + 1 >= on.len() {
            return 0.0;
        }
        let n = on.len() - lag;
        (0..n).map(|i| on[i] * on[i + lag]).sum::<f32>() / n as f32
    };
    let (shortest, longest) = ((RATE * 60.0 / 200.0) as usize, (RATE * 60.0 / 50.0) as usize);
    let all: Vec<f32> = (0..=longest * 2 + 2).map(score).collect();
    let value = |lag: usize| {
        let octaves = (lag as f32 / (RATE * 0.5)).log2();
        // A beat repeats after two of them as well.
        (all[lag] + 0.5 * all[lag * 2]) * (-0.5 * (octaves / 0.9).powi(2)).exp()
    };
    let best = (shortest..=longest).max_by(|a, b| value(*a).total_cmp(&value(*b))).unwrap_or(50);
    // Between the steps, by a parabola through the neighbours.
    let (a, b, c) = (all[best - 1], all[best], all[best + 1]);
    let d = a - 2.0 * b + c;
    best as f32 + if d.abs() > 1e-9 { (0.5 * (a - c) / d).clamp(-0.5, 0.5) } else { 0.0 }
}

/// The chain of steps that lie on onsets and are about `period` apart.
fn chain(on: &[f32], period: f32) -> Vec<usize> {
    let n = on.len();
    let (near, far) = ((period * 0.5) as usize, (period * 2.0) as usize);
    let (mut score, mut from) = (vec![0.0f32; n], vec![usize::MAX; n]);
    for i in 0..n {
        let mut best = (0.0, usize::MAX);
        for back in near.max(1)..=far.min(i) {
            let off = (back as f32 / period).ln();
            let s = score[i - back] - 100.0 * off * off;
            if s > best.0 {
                best = (s, i - back);
            }
        }
        score[i] = on[i] + best.0;
        from[i] = best.1;
    }
    // The last beat lies within the last stretch of music.
    let tail = n.saturating_sub(far.max(1));
    let Some(mut at) = (tail..n).max_by(|a, b| score[*a].total_cmp(&score[*b])) else { return Vec::new() };
    let mut out = vec![at];
    while from[at] != usize::MAX {
        at = from[at];
        out.push(at);
    }
    out.reverse();
    out
}

pub(crate) fn find(read: &mut dyn FnMut(i64, &mut [f32]), samples: i64, stop: &dyn Fn() -> bool, progress: &mut dyn FnMut(f32)) -> Option<Beats> {
    let steps = (samples / HOP as i64) as usize;
    if steps < RATE as usize * 4 {
        return None;
    }
    let on = onsets(read, steps, stop, progress)?;
    let p = period(&on);
    let at = chain(&on, p);
    if at.len() < 4 {
        return None;
    }
    let bpm = 60.0 * RATE * (at.len() - 1) as f32 / (at[at.len() - 1] - at[0]) as f32;
    Some(Beats { bpm, at_us: at.iter().map(|s| (*s * HOP) as i64 * 1000 / 48).collect() })
}

/// The beats of a stretch of sound. `None` when there is none to find.
pub fn beats(pcm: &Pcm, from_us: i64, to_us: i64, stop: &dyn Fn() -> bool, progress: &mut dyn FnMut(f32)) -> Option<Beats> {
    let from = from_us * 48 / 1000;
    let mut b = find(&mut |at, out| pcm.read(from + at, out), (to_us - from_us) * 48 / 1000, stop, progress)?;
    b.at_us.iter_mut().for_each(|t| *t += from_us);
    Some(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Clicks at a tempo over a tone that swells, as stereo.
    fn music(bpm: f64, first: f64, seconds: usize) -> Vec<f32> {
        let n = seconds * 48_000;
        let mut v: Vec<f32> = (0..n).map(|i| (i as f32 * 0.03).sin() * 0.1 * (1.0 + (i as f32 * 0.00005).sin())).collect();
        let mut k = 0;
        loop {
            let at = ((first + k as f64 * 60.0 / bpm) * 48_000.0) as usize;
            if at + 3000 >= n {
                break;
            }
            let loud = if k % 4 == 0 { 0.8 } else { 0.5 };
            (0..3000).for_each(|i| v[at + i] += loud * (-(i as f32) / 500.0).exp() * (i as f32 * 0.9).sin());
            k += 1;
        }
        v
    }

    fn run(v: &[f32]) -> Option<Beats> {
        let mut read = |at: i64, out: &mut [f32]| {
            for (i, o) in out.chunks_exact_mut(2).enumerate() {
                let x = usize::try_from(at + i as i64).ok().and_then(|k| v.get(k)).copied().unwrap_or(0.0);
                o.fill(x);
            }
        };
        find(&mut read, v.len() as i64, &|| false, &mut |_| ())
    }

    #[test]
    fn beats_are_where_the_clicks_are() {
        for (bpm, first) in [(120.0, 0.3), (96.0, 0.5), (140.0, 0.1)] {
            let b = run(&music(bpm, first, 20)).expect("a beat");
            assert!((b.bpm as f64 - bpm).abs() < 1.5, "{} for {bpm}", b.bpm);
            let inside: Vec<_> = b.at_us.iter().filter(|t| **t > 1_000_000 && **t < 19_000_000).collect();
            assert!(inside.len() as f64 > 17.0 * bpm / 60.0);
            for t in inside {
                let k = (*t as f64 / 1e6 - first) / (60.0 / bpm);
                let off = (k - k.round()).abs() * 60.0 / bpm;
                assert!(off < 0.03, "{t} is {off} s beside a click at {bpm}");
            }
        }
    }

    #[test]
    fn silence_has_no_beat() {
        assert_eq!(run(&vec![0.0; 48_000 * 10]), None);
        assert_eq!(run(&music(120.0, 0.0, 2)), None);
    }
}
