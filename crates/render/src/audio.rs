// SPDX-License-Identifier: GPL-3.0-or-later
//! The mixer. A block of sound depends only on the timeline and its position, so playback and
//! export hear the same thing.

use yc_core::eval::audible;
use yc_core::{MediaKind, ParamId, Project, Timeline};
use yc_media::PcmStore;

/// Highest sample of each side in the last block.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Levels {
    pub tracks: Vec<[f32; 2]>,
    pub master: [f32; 2],
}

#[derive(Clone)]
pub struct Mixer {
    pub store: PcmStore,
}

fn gain(db: f64) -> f32 {
    if db <= -96.0 { 0.0 } else { 10f64.powf(db / 20.0) as f32 }
}

/// Balance: the middle leaves both sides alone.
fn sides(pan: f64) -> [f32; 2] {
    [(1.0 - pan).min(1.0) as f32, (1.0 + pan).min(1.0) as f32]
}

/// Samples between two evaluations of gains and fades.
const STEP: usize = 64;

impl Mixer {
    pub fn new(store: PcmStore) -> Self {
        Self { store }
    }

    /// Starts reading every sound the timeline uses.
    pub fn prepare(&self, p: &Project, t: &Timeline) -> Vec<std::sync::Arc<yc_media::Pcm>> {
        let mut seen = Vec::new();
        for c in t.audio.iter().flat_map(|t| &t.clips) {
            let Some(m) = c.media_id().filter(|m| !seen.contains(m)) else { continue };
            seen.push(m);
        }
        let items = seen.into_iter().filter_map(|m| p.media_item(m)).filter(|m| m.has_audio);
        items.map(|m| self.store.open(m)).collect()
    }

    /// Whether the sounds under a frame are read far enough to play the next second.
    pub fn is_ready(&self, p: &Project, t: &Timeline, frame: i64) -> bool {
        let soon = frame + t.fps.timecode_base();
        t.audio.iter().flat_map(|t| &t.clips).filter(|c| c.end() > frame && c.start < soon).all(|c| {
            let Some(item) = c.media_id().and_then(|m| p.media_item(m)).filter(|m| m.has_audio) else { return true };
            let far = c.source_us(frame - c.start, t.fps).max(c.source_us(soon - c.start, t.fps));
            self.store.open(item).has(far * 48 / 1000)
        })
    }

    /// Fills `out` (interleaved stereo) with the sound from sample `start` of the timeline.
    pub fn mix(&self, p: &Project, t: &Timeline, start: i64, out: &mut [f32]) -> Levels {
        out.fill(0.0);
        let len = (out.len() / 2) as i64;
        let fps = t.fps;
        let per_frame = 48_000.0 * fps.den as f64 / fps.num as f64;
        let first = (start as f64 / per_frame).floor() as i64 - 1;
        let last = ((start + len) as f64 / per_frame).ceil() as i64 + 1;
        let on = audible(t);
        let mut levels = Levels { tracks: vec![[0.0; 2]; t.audio.len()], master: [0.0; 2] };
        let mut track_sum = vec![0.0f32; out.len()];
        let mut sound: Vec<f32> = Vec::new();
        for (ti, track) in t.audio.iter().enumerate() {
            if !on[ti] || track.clips.is_empty() {
                continue;
            }
            track_sum.fill(0.0);
            let mut any = false;
            // Clips in the block, and their neighbours, which may reach in by a transition.
            let from = track.clips.partition_point(|c| c.end() < first).saturating_sub(1);
            for (i, c) in track.clips.iter().enumerate().skip(from) {
                let before = i.checked_sub(1).map(|p| &track.clips[p]).filter(|p| p.end() == c.start);
                let after = track.clips.get(i + 1).filter(|n| n.start == c.end());
                // Where the clip sounds and over which frames it rises and falls.
                let rise = c.transition_in.map(|t| match before {
                    Some(_) => (c.start - t.before_cut(), t.duration),
                    None => (c.start, t.duration),
                });
                let fall = match after {
                    Some(n) => n.transition_in.map(|t| (n.start - t.before_cut(), t.duration)),
                    None => c.transition_out.map(|t| (c.end() - t.duration, t.duration)),
                };
                let a = rise.map_or(c.start, |r| r.0);
                let b = fall.map_or(c.end(), |f| f.0 + f.1);
                if a > last {
                    break;
                }
                if b < first || !c.enabled {
                    continue;
                }
                let Some(item) = c.media_id().and_then(|m| p.media_item(m)) else { continue };
                if !item.has_audio || item.kind == MediaKind::Image {
                    continue;
                }
                let s0 = fps.frames_to_samples(a).max(start);
                let s1 = fps.frames_to_samples(b).min(start + len);
                if s0 >= s1 {
                    continue;
                }
                any = true;
                let pcm = self.store.open(item);
                let clip_start = fps.frames_to_samples(c.start);
                let source_in = c.source_in_us as f64 * 0.048;
                let n = (s1 - s0) as usize;
                let speed = c.speed;
                if speed == 1.0 && !c.reverse {
                    sound.resize(n * 2, 0.0);
                    pcm.read(source_in.round() as i64 + s0 - clip_start, &mut sound);
                } else {
                    let total = fps.frames_to_samples(c.end()) - clip_start;
                    let at = |s: i64| {
                        let x = s - clip_start;
                        source_in + if c.reverse { (total - 1 - x) as f64 } else { x as f64 } * speed
                    };
                    resample(&pcm, at(s0), if c.reverse { -speed } else { speed }, n, &mut sound);
                }
                let pan = c.params.anim(ParamId::Pan);
                let volume = c.params.anim(ParamId::Volume);
                // Gains at the ends of each step, a straight line between.
                let level = |s: i64| -> [f32; 2] {
                    let frame = s as f64 / per_frame;
                    let local = frame - c.start as f64;
                    let mut g = volume.map_or(1.0, |v| gain(v.at_f(local)));
                    let curve = |start: i64, len: i64| ((frame - start as f64) / len as f64).clamp(0.0, 1.0);
                    let quarter = std::f64::consts::FRAC_PI_2;
                    if let Some((a, d)) = rise {
                        g *= (curve(a, d) * quarter).sin() as f32;
                    }
                    if let Some((a, d)) = fall {
                        g *= (curve(a, d) * quarter).cos() as f32;
                    }
                    // Handles shown by a transition lie outside the clip and its fades.
                    if (0.0..=c.duration as f64).contains(&local) {
                        g *= c.fade_at(local) as f32;
                    }
                    let s = pan.map_or([1.0; 2], |p| sides(p.at_f(local)));
                    [g * s[0], g * s[1]]
                };
                let dst = &mut track_sum[(s0 - start) as usize * 2..];
                let mut g0 = level(s0);
                for (k, chunk) in sound[..n * 2].chunks(STEP * 2).enumerate() {
                    let m = chunk.len() / 2;
                    let g1 = level(s0 + (k * STEP + m) as i64);
                    for j in 0..m {
                        let f = j as f32 / m as f32;
                        for ch in 0..2 {
                            let g = g0[ch] + (g1[ch] - g0[ch]) * f;
                            dst[(k * STEP + j) * 2 + ch] += chunk[j * 2 + ch] * g;
                        }
                    }
                    g0 = g1;
                }
            }
            if any {
                let (g, s) = (gain(track.gain_db), sides(track.pan));
                for (o, v) in out.chunks_exact_mut(2).zip(track_sum.chunks_exact(2)) {
                    for ch in 0..2 {
                        let v = v[ch] * g * s[ch];
                        levels.tracks[ti][ch] = levels.tracks[ti][ch].max(v.abs());
                        o[ch] += v;
                    }
                }
            }
        }
        let g = gain(t.master_db);
        for o in out.chunks_exact_mut(2) {
            for ch in 0..2 {
                let v = o[ch] * g;
                levels.master[ch] = levels.master[ch].max(v.abs());
                o[ch] = v.clamp(-1.0, 1.0);
            }
        }
        levels
    }
}

/// Reads at another speed with a cubic through four samples. The pitch follows the speed.
fn resample(pcm: &yc_media::Pcm, start: f64, step: f64, n: usize, out: &mut Vec<f32>) {
    let end = start + step * n as f64;
    let low = start.min(end).floor() as i64 - 2;
    let count = (start.max(end).ceil() as i64 + 3 - low) as usize;
    let mut raw = vec![0.0f32; count * 2];
    pcm.read(low, &mut raw);
    out.resize(n * 2, 0.0);
    // Faster than normal: average over the skipped samples, or high notes fold down.
    let wide = step.abs().max(1.0);
    for i in 0..n {
        let x = start + step * i as f64 - low as f64;
        if wide > 1.0 {
            let (a, b) = ((x - wide / 2.0).max(0.0), (x + wide / 2.0).min(count as f64 - 1.0));
            let (i0, i1) = (a.round() as usize, (b.round() as usize).max(a.round() as usize + 1));
            for ch in 0..2 {
                let sum: f32 = (i0..i1.min(count)).map(|k| raw[k * 2 + ch]).sum();
                out[i * 2 + ch] = sum / (i1 - i0) as f32;
            }
            continue;
        }
        let k = x.floor() as usize;
        let t = (x - k as f64) as f32;
        for ch in 0..2 {
            let s = |d: usize| raw.get((k + d - 1) * 2 + ch).copied().unwrap_or(0.0);
            let (p0, p1, p2, p3) = (s(0), s(1), s(2), s(3));
            out[i * 2 + ch] = p1
                + 0.5 * t * (p2 - p0 + t * (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3 + t * (3.0 * (p1 - p2) + p3 - p0)));
        }
    }
}
