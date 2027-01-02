// SPDX-License-Identifier: GPL-3.0-or-later
//! Finding the beat of music: where the sound sets in, the tempo those onsets have in common,
//! and the chain of beats that fits both best. Sound whose onsets do not repeat has no beat.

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

/// Steps of the spectrum below about 1 kHz. Drums and notes have a body there, hats have none.
const BODY: usize = 22;

/// How much louder each step is than the one before: over all pitches, and over the low ones.
fn onsets(read: &mut dyn FnMut(i64, &mut [f32]), steps: usize, stop: &dyn Fn() -> bool, progress: &mut dyn FnMut(f32)) -> Option<(Vec<f32>, Vec<f32>)> {
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(WINDOW);
    let shape: Vec<f32> = (0..WINDOW).map(|i| 0.5 - 0.5 * (i as f32 / WINDOW as f32 * std::f32::consts::TAU).cos()).collect();
    let (mut mono, mut spectrum) = (vec![0.0; WINDOW], fft.make_output_vec());
    let mut stereo = vec![0.0; WINDOW * 2];
    let mut before = vec![0.0f32; spectrum.len()];
    let (mut out, mut low) = (Vec::with_capacity(steps), Vec::with_capacity(steps));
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
        let (mut sum, mut body) = (0.0, 0.0);
        for (i, (b, x)) in before.iter_mut().zip(&spectrum).enumerate() {
            let now = (1.0 + 10.0 * x.norm()).ln();
            let up = (now - *b).max(0.0);
            sum += up;
            body += if i < BODY { up } else { 0.0 };
            *b = now;
        }
        out.push(if s == 0 { 0.0 } else { sum });
        low.push(if s == 0 { 0.0 } else { body });
    }
    Some((stand_out(&out)?, stand_out(&low).unwrap_or_else(|| vec![0.0; steps])))
}

/// What is usual around a step is taken off; only what stands out counts. The mean power is 1.
fn stand_out(out: &[f32]) -> Option<Vec<f32>> {
    let steps = out.len();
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

/// How well onsets repeat after `period`, 0 for chance and 1 for a machine.
fn repeats(on: &[f32], period: f32) -> f32 {
    let mean = on.iter().sum::<f32>() / on.len() as f32;
    let at = |lag: usize| (0..on.len().saturating_sub(lag)).map(|i| (on[i] - mean) * (on[i + lag] - mean)).sum::<f32>() / (on.len() - lag.min(on.len() - 1)) as f32;
    let whole = at(0).max(1e-9);
    // The period lies between two steps, and nobody plays like a clock.
    let lag = period.round() as usize;
    (lag.saturating_sub(1)..=lag + 1).map(|l| at(l) / whole).fold(0.0, f32::max)
}

/// The strongest onset beside each of these steps, on average.
fn strength(on: &[f32], at: impl Iterator<Item = usize>) -> f32 {
    let v: Vec<f32> = at.map(|k| on[k.saturating_sub(2)..(k + 3).min(on.len())].iter().copied().fold(0.0, f32::max)).collect();
    v.iter().sum::<f32>() / v.len().max(1) as f32
}

/// Below this, onsets repeat no better than those of talk and noise.
const CLEAR: f32 = 0.2;

pub(crate) fn find(read: &mut dyn FnMut(i64, &mut [f32]), samples: i64, stop: &dyn Fn() -> bool, progress: &mut dyn FnMut(f32)) -> Option<Beats> {
    let steps = (samples / HOP as i64) as usize;
    if steps < RATE as usize * 4 {
        return None;
    }
    let (on, low) = onsets(read, steps, stop, progress)?;
    let p = period(&on);
    if repeats(&on, p) < CLEAR {
        return None;
    }
    let mut at = chain(&on, p);
    if at.len() < 4 {
        return None;
    }
    // Hats often play twice as fast as the beat, and a fast beat can pass for half of it. The
    // body of the sound decides: beats have one, what lies between them has none.
    let pick = |from: usize| at.iter().copied().skip(from).step_by(2);
    let (even, odd) = (strength(&low, pick(0)), strength(&low, pick(1)));
    let between = strength(&low, at.windows(2).map(|w| (w[0] + w[1]) / 2));
    let bpm = 60.0 * RATE / p;
    if even.min(odd) < 0.5 * even.max(odd) && bpm >= 100.0 {
        at = pick(if even > odd { 0 } else { 1 }).collect();
    } else if between > 0.6 * (even + odd) / 2.0 && bpm <= 100.0 {
        at = chain(&on, p / 2.0);
    }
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

    fn rnd(s: &mut u64) -> f32 {
        *s ^= *s << 13;
        *s ^= *s >> 7;
        *s ^= *s << 17;
        (*s >> 40) as f32 / (1u64 << 24) as f32
    }

    /// Kick, snare and hats with a held tone, as stereo is read from it.
    fn drums(bpm: f64, swing: f64, hiss: f32, style: usize) -> Vec<f32> {
        let n = 24 * 48_000;
        let (mut v, mut seed) = (vec![0.0f32; n], 7u64);
        let mut hit = |t: f64, hz: f32, fall: f32, loud: f32, rough: f32| {
            let at = (t * 48_000.0) as usize;
            for i in 0..14_000.min(n.saturating_sub(at)) {
                let x = i as f32 / 48_000.0;
                let tone = (x * hz * std::f32::consts::TAU).sin() * (1.0 - rough) + (rnd(&mut seed) * 2.0 - 1.0) * rough;
                v[at + i] += loud * (-x * fall).exp() * tone;
            }
        };
        let b = 60.0 / bpm;
        for k in 0..(23.0 / b) as usize {
            let t = 0.37 + k as f64 * b;
            match style {
                // Rock: kick on one and three, snare on two and four.
                0 if k % 2 == 0 => hit(t, 60.0, 14.0, 0.6, 0.02),
                0 => hit(t, 190.0, 20.0, 0.4, 0.5),
                // House: a kick on every beat.
                1 => {
                    hit(t, 55.0, 14.0, 0.7, 0.02);
                    if k % 2 == 1 {
                        hit(t, 400.0, 24.0, 0.2, 0.8);
                    }
                }
                // A plucked string, one note a beat.
                _ => hit(t, [220.0, 277.0, 330.0, 440.0][k % 4], 6.0, 0.4, 0.0),
            }
            if style < 2 {
                hit(t, 8000.0, 70.0, 0.08, 0.9);
                hit(t + b * (0.5 + swing), 8000.0, 80.0, 0.07, 0.9);
            }
        }
        for (i, x) in v.iter_mut().enumerate() {
            *x += (i as f32 * 0.0288).sin() * 0.05 + (rnd(&mut seed) - 0.5) * hiss;
        }
        v
    }

    /// Syllables of uneven length and pitch with pauses, like talk.
    fn talk(seed: u64) -> Vec<f32> {
        let (mut s, mut v) = (seed, vec![0.0f32; 20 * 48_000]);
        let mut at = 0usize;
        while at + 24_000 < v.len() {
            let len = (4_000.0 + 9_000.0 * rnd(&mut s)) as usize;
            let (hz, loud) = (100.0 + 80.0 * rnd(&mut s), 0.1 + 0.25 * rnd(&mut s));
            for i in 0..len {
                let x = i as f32 / 48_000.0;
                let shape = (i as f32 / len as f32 * std::f32::consts::PI).sin();
                v[at + i] += (1..9).map(|h| (x * hz * h as f32 * std::f32::consts::TAU).sin() / h as f32).sum::<f32>() * loud * shape;
            }
            at += len + (800.0 + 3_000.0 * rnd(&mut s)) as usize + if rnd(&mut s) < 0.15 { 20_000 } else { 0 };
        }
        v
    }

    #[test]
    fn slow_and_fast_music_keeps_its_own_tempo() {
        for style in 0..3 {
            for bpm in [60.0, 72.0, 88.0, 100.0, 120.0, 140.0, 174.0, 190.0] {
                let b = run(&drums(bpm, if bpm == 88.0 { 0.1 } else { 0.0 }, 0.02, style)).unwrap_or_else(|| panic!("no beat at {bpm}, {style}"));
                assert!((b.bpm as f64 / bpm - 1.0).abs() < 0.02, "{} for {bpm}, {style}", b.bpm);
                let inside: Vec<f64> = b.at_us.iter().map(|t| *t as f64 / 1e6).filter(|t| (1.0..22.0).contains(t)).collect();
                assert!(inside.len() as f64 > 20.0 * bpm / 60.0);
                let off = |t: &&f64| ((**t - 0.37) / (60.0 / bpm) + 0.5).rem_euclid(1.0) - 0.5;
                let beside = inside.iter().filter(|t| off(t).abs() * 60.0 / bpm > 0.05).count();
                assert!(beside * 20 <= inside.len(), "{beside} of {} beside the beat at {bpm}, {style}", inside.len());
            }
        }
    }

    #[test]
    fn noise_and_talk_have_no_beat() {
        let mut s = 99u64;
        assert_eq!(run(&(0..20 * 48_000).map(|_| (rnd(&mut s) - 0.5) * 0.3).collect::<Vec<_>>()), None);
        for seed in 1..9 {
            assert_eq!(run(&talk(seed * 7919)), None, "talk {seed}");
        }
    }
}
