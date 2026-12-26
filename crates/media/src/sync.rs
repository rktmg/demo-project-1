// SPDX-License-Identifier: GPL-3.0-or-later
//! Lining up recordings of the same event by their sound.

use crate::pcm::{Pcm, PEAK_SAMPLES};
use realfft::RealFftPlanner;

/// Takes the slow part out and scales to unit energy, so only the rhythm of the sound counts.
fn prepare(v: &[f32]) -> Vec<f32> {
    let n = 50;
    let mut sums = vec![0.0f64; v.len() + 1];
    v.iter().enumerate().for_each(|(i, x)| sums[i + 1] = sums[i] + *x as f64);
    let mut out: Vec<f32> = (0..v.len())
        .map(|i| {
            let (a, b) = (i.saturating_sub(n), (i + n + 1).min(v.len()));
            v[i] - ((sums[b] - sums[a]) / (b - a) as f64) as f32
        })
        .collect();
    let e = out.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
    out.iter_mut().for_each(|x| *x /= e);
    out
}

/// Shift of `b` against `a` with the best match, and how good it is.
fn correlate(a: &[f32], b: &[f32]) -> Option<(i64, f32)> {
    if a.len() < 16 || b.len() < 16 {
        return None;
    }
    let n = (a.len() + b.len()).next_power_of_two();
    let mut planner = RealFftPlanner::<f32>::new();
    let (forward, back) = (planner.plan_fft_forward(n), planner.plan_fft_inverse(n));
    let spectrum = |v: &[f32]| {
        let mut x = prepare(v);
        x.resize(n, 0.0);
        let mut s = forward.make_output_vec();
        forward.process(&mut x, &mut s).ok().map(|_| s)
    };
    let (mut sa, sb) = (spectrum(a)?, spectrum(b)?);
    sa.iter_mut().zip(&sb).for_each(|(x, y)| *x *= y.conj());
    // The ends of a real spectrum have no imaginary part.
    sa[0].im = 0.0;
    sa.last_mut()?.im = 0.0;
    let mut out = back.make_output_vec();
    back.process(&mut sa, &mut out).ok()?;
    let (i, best) = out.iter().enumerate().max_by(|x, y| x.1.total_cmp(y.1))?;
    let shift = if i < n / 2 { i as i64 } else { i as i64 - n as i64 };
    Some((shift, best / n as f32))
}

/// How much later `b` started than `a`, in microseconds, and a confidence from 0 to 1. Both
/// sounds must be read completely.
pub fn offset_between(a: &Pcm, b: &Pcm) -> Option<(i64, f32)> {
    let (rough, sure) = correlate(&a.envelope(), &b.envelope())?;
    let coarse = rough * PEAK_SAMPLES as i64;
    // Then to the sample, on ten seconds around the loudest common place.
    let len = 48_000 * 10;
    let (from, to) = (coarse.max(0), a.len().min(b.len() + coarse));
    if to - from < 48_000 {
        return Some((coarse * 1000 / 48, sure));
    }
    let env = a.envelope();
    let at = (from / PEAK_SAMPLES as i64..to / PEAK_SAMPLES as i64)
        .max_by(|x, y| env[*x as usize].total_cmp(&env[*y as usize]))
        .unwrap_or(0)
        * PEAK_SAMPLES as i64;
    let start = (at - len / 2).clamp(from, (to - len).max(from));
    let read = |p: &Pcm, s: i64| {
        let mut v = vec![0.0; (len * 2) as usize];
        p.read(s, &mut v);
        v.chunks_exact(2).map(|x| x[0] + x[1]).collect::<Vec<f32>>()
    };
    let fine = correlate(&read(a, start), &read(b, start - coarse));
    let samples = match fine {
        Some((d, k)) if d.abs() <= 2 * PEAK_SAMPLES as i64 && k > 0.2 => coarse + d,
        _ => coarse,
    };
    Some((samples * 1000 / 48, sure))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_a_known_shift() {
        // Bursts at uneven times, seen from two starting points.
        let mut x = 7u32;
        let mut noise = || {
            x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (x >> 16) as f32 / 65536.0
        };
        let event: Vec<f32> = (0..4000).map(|_| if noise() > 0.93 { noise() } else { 0.02 }).collect();
        let (a, b) = (&event[..3000], &event[700..3900]);
        let (shift, sure) = correlate(a, b).unwrap();
        assert_eq!(shift, 700);
        assert!(sure > 0.5, "{sure}");
        assert_eq!(correlate(b, a).unwrap().0, -700);
    }
}
