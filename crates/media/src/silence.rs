// SPDX-License-Identifier: GPL-3.0-or-later
//! Finding pauses in speech.

use crate::pcm::Pcm;

/// Loudness of a stretch of sound in dB, from the mean power of both channels.
pub fn level(pcm: &Pcm, from_us: i64, to_us: i64) -> f32 {
    let (a, b) = (from_us * 48 / 1000, to_us * 48 / 1000);
    let n = (b - a).clamp(1, 48_000);
    let mut buf = vec![0.0; n as usize * 2];
    pcm.read(a, &mut buf);
    let mean = buf.iter().map(|x| (x * x) as f64).sum::<f64>() / buf.len() as f64;
    if mean < 1e-10 { -100.0 } else { 10.0 * mean.log10() as f32 }
}

/// What counts as a pause. Lengths are in steps of the levels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pauses {
    pub below_db: f32,
    /// Shorter ones belong to the speech.
    pub shortest: usize,
    /// Left standing at both ends, so words are not clipped.
    pub keep: usize,
}

/// The stretches of `levels` that are pauses, as first step and the one after the last.
pub fn pauses(levels: &[f32], p: &Pauses) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < levels.len() {
        if levels[i] >= p.below_db {
            i += 1;
            continue;
        }
        let a = i;
        while i < levels.len() && levels[i] < p.below_db {
            i += 1;
        }
        // Nothing needs to be kept beside the ends of the clip.
        let from = if a == 0 { 0 } else { a + p.keep };
        let to = if i == levels.len() { i } else { i.saturating_sub(p.keep) };
        if i - a >= p.shortest.max(1) && from < to {
            out.push((from, to));
        }
    }
    out
}

/// A level between the noise of the room and the voice.
pub fn suggest(levels: &[f32]) -> f32 {
    let mut v: Vec<f32> = levels.iter().copied().filter(|x| *x > -99.0).collect();
    if v.is_empty() {
        return -40.0;
    }
    v.sort_by(f32::total_cmp);
    let at = |k: f32| v[((v.len() - 1) as f32 * k) as usize];
    let (quiet, loud) = (at(0.1), at(0.9));
    // Sound without pauses has nothing to tell apart.
    if loud - quiet < 8.0 { (quiet - 6.0).clamp(-70.0, -20.0) } else { (quiet + (loud - quiet) * 0.35).clamp(-70.0, -20.0) }.round()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pauses_leave_room_around_the_words() {
        let mut v = vec![-60.0; 10];
        v.extend([-20.0; 10]);
        v.extend([-58.0; 12]);
        v.extend([-18.0; 10]);
        v.extend([-61.0; 3]);
        v.extend([-18.0; 5]);
        v.extend([-61.0; 9]);
        let db = suggest(&v);
        assert!((-58.0..-20.0).contains(&db), "{db}");
        let p = Pauses { below_db: db, shortest: 5, keep: 2 };
        assert_eq!(pauses(&v, &p), [(0, 8), (22, 30), (52, 59)]);
        assert!(pauses(&[-10.0; 20], &p).is_empty());
        // Even noise is left alone.
        assert!(pauses(&[-30.0; 50], &Pauses { below_db: suggest(&[-30.0; 50]), ..p }).is_empty());
    }
}
