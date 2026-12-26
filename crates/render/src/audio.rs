// SPDX-License-Identifier: GPL-3.0-or-later
//! The mixer. Every part of it is asked for the sound at a position and reads its own input as
//! far ahead as its effects need, so everything stays in time. What the effects keep goes on
//! from block to block; after a jump they are warmed up on the sound before the new position,
//! so playback and export hear the same thing.

use crate::dsp::{self, gain, Fx};
use crate::stretch::{between, margin, Stretch};
use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::sync::Arc;
use yc_core::eval::heard;
use yc_core::{
    Anim, AudioFx, AudioFxKind, Auto, Automation, Clip, ClipKind, Id, MediaKind, ParamId, Project, Rational, Timeline,
    TimelineKind, Track, Transition, TransitionKind,
};
use yc_media::{Pcm, PcmStore};

/// Highest sample of each side in the last block, and what the effects did.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Levels {
    pub tracks: Vec<[f32; 2]>,
    pub buses: Vec<[f32; 2]>,
    pub master: [f32; 2],
    /// Effects that turn the sound down: whose (0 = main mix), which one, and by how many dB.
    pub down: Vec<(Id, usize, f32)>,
    /// The last sound of the strip that is looked at, both sides together.
    pub tapped: Vec<f32>,
}

/// Samples a spectrum is made of.
pub const TAP: usize = 4096;

/// Levels in dB of the frequencies `k * 48000 / TAP`, for drawing.
pub fn spectrum(x: &[f32]) -> Vec<f32> {
    let mut w: Vec<f32> = x.iter().rev().take(TAP).rev().copied().collect();
    w.resize(TAP, 0.0);
    for (i, v) in w.iter_mut().enumerate() {
        *v *= 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / TAP as f32).cos();
    }
    let fft = realfft::RealFftPlanner::<f32>::new().plan_fft_forward(TAP);
    let mut out = fft.make_output_vec();
    let _ = fft.process(&mut w, &mut out);
    out.iter().map(|c| 20.0 * (c.norm() * 4.0 / TAP as f32).max(1e-6).log10()).collect()
}

/// Balance: the middle leaves both sides alone.
fn sides(pan: f64) -> [f32; 2] {
    [(1.0 - pan).clamp(0.0, 1.0) as f32, (1.0 + pan).clamp(0.0, 1.0) as f32]
}

/// Samples between two evaluations of gains and fades.
const STEP: usize = 64;
/// Samples between two evaluations of the settings of effects.
const PIECE: usize = 256;
const WARM: usize = 2048;
/// Length of the pieces of nested sound that is read out of order.
const CHUNK: i64 = 12_000;

fn way(path: u64, id: Id, salt: u64) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (path, id, salt).hash(&mut h);
    h.finish()
}

fn late(fx: &[AudioFx]) -> i64 {
    fx.iter().map(|f| dsp::latency(f) as i64).sum()
}

fn memory(fx: &[AudioFx]) -> i64 {
    fx.iter().map(|f| dsp::memory(f) as i64).sum()
}

struct Slot {
    kind: AudioFxKind,
    /// File and name of a plug-in.
    plugin: Option<(std::path::PathBuf, String)>,
    fx: Box<dyn Fx>,
    on: bool,
}

/// The effects of one strip or clip, at work.
#[derive(Default)]
struct Rack(Vec<Slot>);

/// Asks for the sound a side chain listens to.
type Listen<'a> = &'a mut dyn FnMut(Id, usize, i64, &mut [f32]) -> bool;

impl Rack {
    /// Runs the chain over `buf`, whose first sample goes in at position `at`. Effects that
    /// ring do not hear anything before `begin`.
    fn run(&mut self, chain: &[AudioFx], at: i64, begin: i64, frame: &dyn Fn(i64) -> f64, buf: &mut [f32], listen: Listen) {
        self.0.truncate(chain.len());
        for (i, f) in chain.iter().enumerate() {
            let plugin = f.plugin.as_ref().map(|p| (p.path.clone(), p.id.clone()));
            let fits = self.0.get(i).is_some_and(|s| s.kind == f.kind && s.plugin == plugin && (s.on || !f.enabled));
            if !fits {
                let slot = Slot { kind: f.kind, plugin, fx: dsp::make_for(f), on: f.enabled };
                if i < self.0.len() { self.0[i] = slot } else { self.0.push(slot) }
            }
            self.0[i].on = f.enabled;
            if let Some(p) = &f.plugin {
                self.0[i].fx.set(&p.values);
            }
        }
        let mut key = [0.0f32; PIECE * 2];
        for (k, piece) in buf.chunks_mut(PIECE * 2).enumerate() {
            let mut at = at + (k * PIECE) as i64;
            let n = piece.len() / 2;
            for (i, f) in chain.iter().enumerate().filter(|f| f.1.enabled) {
                let x = frame(at);
                let v: Vec<f32> = f.values.iter().map(|a| a.at_f(x) as f32).collect();
                if dsp::rings(f.kind) && at < begin {
                    let silent = ((begin - at) as usize).min(n);
                    piece[..silent * 2].fill(0.0);
                }
                let heard = f.key.is_some_and(|id| listen(id, i, at, &mut key[..n * 2]));
                self.0[i].fx.run(piece, &v, heard.then_some(&key[..n * 2]));
                at -= dsp::latency(f) as i64;
            }
        }
    }

    fn reductions(&self, id: Id, out: &mut Vec<(Id, usize, f32)>) {
        let on = self.0.iter().enumerate().filter(|s| s.1.on);
        out.extend(on.map(|(i, s)| (id, i, s.fx.reduction())).filter(|r| r.2 > 0.05));
    }
}

/// A clip that is playing.
#[derive(Default)]
struct Voice {
    /// Position after the last sample given out, and after the last one read.
    next: i64,
    read: i64,
    late: i64,
    stretch: Option<(Stretch, i64)>,
    rack: Rack,
    gain: Option<[f32; 2]>,
    used: u64,
}

/// The last sound of a strip, for ways out that wait for slower ones.
#[derive(Default)]
struct Past(Vec<f32>);

impl Past {
    fn feed(&mut self, buf: &[f32], keep: usize) {
        self.0.extend(buf);
        let want = keep * 2 + buf.len();
        if self.0.len() < want {
            self.0.splice(0..0, std::iter::repeat_n(0.0, want - self.0.len()));
        } else {
            self.0.drain(..self.0.len() - want);
        }
    }
    /// `n` samples that end `back` samples before the newest.
    fn read(&self, back: usize, n: usize) -> &[f32] {
        let end = self.0.len() - back * 2;
        &self.0[end - n * 2..end]
    }
}

/// A track, a bus or the main mix.
#[derive(Default)]
struct Strip {
    next: i64,
    rack: Rack,
    gain: Option<[f32; 2]>,
    past: Past,
    before: Past,
    used: u64,
}

/// How far ahead the parts of a timeline work.
#[derive(Clone, Debug, Default, PartialEq)]
struct Plan {
    master: i64,
    buses: Vec<i64>,
    tracks: Vec<i64>,
}

impl Plan {
    fn of(t: &Timeline) -> Self {
        Self {
            master: late(&t.master_fx),
            buses: t.buses.iter().map(|b| late(&b.fx)).collect(),
            tracks: t.audio.iter().map(|t| late(&t.fx)).collect(),
        }
    }
    fn most(&self) -> i64 {
        self.buses.iter().copied().max().unwrap_or(0)
    }
    fn total(&self) -> i64 {
        self.master + self.most() + self.tracks.iter().copied().max().unwrap_or(0)
    }
}

struct Run {
    next: i64,
    plan: Plan,
    used: u64,
}

pub struct Mixer {
    pub store: PcmStore,
    /// Warms effects up after a jump. Without it echoes start empty, but every jump is cheap.
    pub warm: bool,
    /// The strip or clip whose sound after its effects is kept for a look at its spectrum.
    pub tap: Option<Id>,
    tapped: Vec<f32>,
    clock: u64,
    project: Option<Arc<Project>>,
    runs: HashMap<u64, Run>,
    voices: HashMap<(u64, Id), Voice>,
    strips: HashMap<(u64, Id), Strip>,
    tapes: HashMap<u64, BTreeMap<i64, Vec<f32>>>,
}

/// Media below a timeline, also inside nested ones.
fn sounds<'a>(p: &'a Project, t: &'a Timeline, depth: usize, out: &mut Vec<Id>) {
    for c in t.audio.iter().flat_map(|t| &t.clips) {
        match c.kind {
            ClipKind::Media { media } if !out.contains(&media) => out.push(media),
            ClipKind::Nested { timeline } if depth < 8 => {
                if let Some(n) = p.timeline_by_id(timeline) {
                    sounds(p, n, depth + 1, out);
                }
            }
            _ => {}
        }
    }
}

fn per_frame(fps: Rational) -> f64 {
    48_000.0 * fps.den as f64 / fps.num as f64
}

impl Mixer {
    pub fn new(store: PcmStore) -> Self {
        Self {
            store,
            warm: true,
            tap: None,
            tapped: Vec::new(),
            clock: 0,
            project: None,
            runs: HashMap::new(),
            voices: HashMap::new(),
            strips: HashMap::new(),
            tapes: HashMap::new(),
        }
    }

    /// Starts reading every sound the timeline uses.
    pub fn prepare(&self, p: &Project, t: &Timeline) -> Vec<Arc<Pcm>> {
        let mut seen = Vec::new();
        sounds(p, t, 0, &mut seen);
        let items = seen.into_iter().filter_map(|m| p.media_item(m)).filter(|m| m.has_audio);
        items.map(|m| self.store.open(m)).collect()
    }

    /// Whether the sounds under a frame are read far enough to play the next second.
    pub fn is_ready(&self, p: &Project, t: &Timeline, frame: i64) -> bool {
        let soon = frame + t.fps.timecode_base();
        t.audio.iter().flat_map(|t| &t.clips).filter(|c| c.end() > frame && c.start < soon).all(|c| {
            let (a, b) = (c.source_us(frame - c.start, t.fps), c.source_us(soon - c.start, t.fps));
            if let Some(n) = c.nested_id().and_then(|n| p.timeline_by_id(n)) {
                return self.is_ready(p, n, n.fps.us_to_frames(a.min(b)));
            }
            let Some(item) = c.media_id().and_then(|m| p.media_item(m)).filter(|m| m.has_audio) else { return true };
            self.store.open(item).has(a.max(b) * 48 / 1000)
        })
    }

    /// Fills `out` (interleaved stereo) with the sound from sample `start` of the timeline. The
    /// sum may go beyond ±1.
    pub fn mix(&mut self, p: &Arc<Project>, t: &Timeline, start: i64, out: &mut [f32]) -> Levels {
        self.clock += 1;
        if !self.project.as_ref().is_some_and(|o| Arc::ptr_eq(o, p)) {
            self.project = Some(p.clone());
            self.tapes.clear();
        }
        let mut levels = Levels::default();
        self.timeline(p, t, way(0, t.id, 0), None, start, out, Some(&mut levels));
        if self.clock.is_multiple_of(256) {
            // What was not heard for some seconds is let go.
            let old = self.clock.saturating_sub(512);
            self.runs.retain(|_, r| r.used >= old);
            self.voices.retain(|_, v| v.used >= old);
            self.strips.retain(|_, s| s.used >= old);
        }
        levels.tapped = self.tapped.clone();
        levels
    }

    fn look(&mut self, id: Id, buf: &[f32]) {
        if self.tap == Some(id) {
            self.tapped.extend(buf.chunks_exact(2).map(|s| (s[0] + s[1]) * 0.5));
            let over = self.tapped.len().saturating_sub(TAP);
            self.tapped.drain(..over);
        }
    }

    /// The mix of a timeline, or of one of its tracks. Warms up after a jump.
    #[allow(clippy::too_many_arguments)]
    fn timeline(&mut self, p: &Project, t: &Timeline, path: u64, only: Option<usize>, start: i64, out: &mut [f32], levels: Option<&mut Levels>) {
        let plan = Plan::of(t);
        if !self.runs.get(&path).is_some_and(|r| r.next == start && r.plan == plan) {
            self.voices.retain(|k, _| k.0 != path);
            self.strips.retain(|k, _| k.0 != path);
            let mut before = plan.total();
            if self.warm {
                let tracks = t.audio.iter().map(|t| memory(&t.fx)).max().unwrap_or(0);
                let buses = t.buses.iter().map(|b| memory(&b.fx)).max().unwrap_or(0);
                before += (tracks + buses + memory(&t.master_fx)).min(6 * 48_000);
            }
            // Before its beginning a timeline is silent.
            let mut at = start - before.min(start.max(0) + plan.total());
            let mut scrap = vec![0.0f32; WARM * 2];
            while at < start {
                let n = ((start - at) as usize).min(WARM);
                self.part(p, t, path, &plan, only, at, &mut scrap[..n * 2], None);
                at += n as i64;
            }
        }
        self.part(p, t, path, &plan, only, start, out, levels);
        let next = start + (out.len() / 2) as i64;
        self.runs.insert(path, Run { next, plan, used: self.clock });
    }

    #[allow(clippy::too_many_arguments)]
    fn part(&mut self, p: &Project, t: &Timeline, path: u64, plan: &Plan, only: Option<usize>, start: i64, out: &mut [f32], mut levels: Option<&mut Levels>) {
        out.fill(0.0);
        let n = out.len() / 2;
        let step = per_frame(t.fps);
        let frame = |s: i64| s as f64 / step;
        let sum_at = start + plan.master;
        let most = plan.most();
        let ahead = sum_at + most;
        let open = heard(t);
        if let Some(l) = &mut levels {
            (l.tracks, l.buses) = (vec![[0.0; 2]; t.audio.len()], vec![[0.0; 2]; t.buses.len()]);
        }
        let mut buses = vec![Vec::new(); t.buses.len()];
        let mut buf = vec![0.0f32; out.len()];
        for (i, track) in t.audio.iter().enumerate().filter(|t| only.is_none_or(|o| o == t.0)) {
            // An angle of a multicam clip is heard even when its track is off.
            let main = open[i].main || only.is_some();
            if !main && !open[i].sends.contains(&true) || track.clips.is_empty() {
                continue;
            }
            let key = (path, track.id);
            let mut strip = self.strips.remove(&key).filter(|s| s.next == ahead).unwrap_or_default();
            let at = ahead + plan.tracks[i];
            buf.fill(0.0);
            let any = self.clips(p, t, track, path, at, &mut buf, true);
            if !any && track.fx.is_empty() && most == 0 {
                continue;
            }
            if !track.fx.is_empty() {
                let mut listen = |id: Id, k: usize, at: i64, o: &mut [f32]| self.listen(p, t, id, way(path, track.id, 1 + k as u64), at, o);
                strip.rack.run(&track.fx, at, i64::MIN, &frame, &mut buf, &mut listen);
            }
            if levels.is_some() {
                self.look(track.id, &buf);
            }
            if track.sends.iter().any(|s| s.pre) {
                strip.before.feed(&buf, most as usize);
            }
            fade(&mut buf, ahead, &frame, track.gain_db, track.pan, &track.automation, &mut strip.gain);
            strip.past.feed(&buf, most as usize);
            if let Some(l) = &mut levels {
                l.tracks[i] = if main { peak(&buf) } else { [0.0; 2] };
                strip.rack.reductions(track.id, &mut l.down);
            }
            let mut ways = Vec::new();
            if main {
                ways.push((track.output, 1.0, false));
            }
            ways.extend(track.sends.iter().zip(&open[i].sends).filter(|s| *s.1).map(|(s, _)| (Some(s.bus), gain(s.db as f32), s.pre)));
            for (bus, g, pre) in ways {
                let bus = bus.and_then(|id| t.buses.iter().position(|b| b.id == id));
                let wait = most - bus.map_or(0, |b| plan.buses[b]);
                let from = if pre { &strip.before } else { &strip.past };
                let to = match bus {
                    Some(b) => {
                        buses[b].resize(n * 2, 0.0);
                        &mut buses[b][..]
                    }
                    None => &mut *out,
                };
                to.iter_mut().zip(from.read(wait as usize, n)).for_each(|(o, v)| *o += v * g);
            }
            (strip.next, strip.used) = (ahead + n as i64, self.clock);
            self.strips.insert(key, strip);
        }
        for (b, bus) in t.buses.iter().enumerate() {
            let key = (path, bus.id);
            // A bus nobody plays into is still heard as long as its effects ring.
            if buses[b].is_empty() && (bus.fx.is_empty() || !self.strips.contains_key(&key)) {
                continue;
            }
            buses[b].resize(n * 2, 0.0);
            let mut strip = self.strips.remove(&key).filter(|s| s.next == sum_at).unwrap_or_default();
            let at = sum_at + plan.buses[b];
            let mut listen = |id: Id, k: usize, at: i64, o: &mut [f32]| self.listen(p, t, id, way(path, bus.id, 1 + k as u64), at, o);
            strip.rack.run(&bus.fx, at, i64::MIN, &frame, &mut buses[b], &mut listen);
            if levels.is_some() {
                self.look(bus.id, &buses[b]);
            }
            fade(&mut buses[b], sum_at, &frame, bus.gain_db, bus.pan, &bus.automation, &mut strip.gain);
            if let Some(l) = &mut levels {
                l.buses[b] = peak(&buses[b]);
                strip.rack.reductions(bus.id, &mut l.down);
            }
            out.iter_mut().zip(&buses[b]).for_each(|(o, v)| *o += v);
            (strip.next, strip.used) = (sum_at + n as i64, self.clock);
            self.strips.insert(key, strip);
        }
        let key = (path, 0);
        let mut strip = self.strips.remove(&key).filter(|s| s.next == start).unwrap_or_default();
        let mut listen = |id: Id, k: usize, at: i64, o: &mut [f32]| self.listen(p, t, id, way(path, 0, 1 + k as u64), at, o);
        strip.rack.run(&t.master_fx, sum_at, i64::MIN, &frame, out, &mut listen);
        if levels.is_some() {
            self.look(0, out);
        }
        fade(out, start, &frame, t.master_db, 0.0, &t.master_automation, &mut strip.gain);
        if let Some(l) = &mut levels {
            l.master = peak(out);
            strip.rack.reductions(0, &mut l.down);
        }
        (strip.next, strip.used) = (start + n as i64, self.clock);
        self.strips.insert(key, strip);
    }

    /// The sound of a track's clips, for a side chain.
    fn listen(&mut self, p: &Project, t: &Timeline, track: Id, path: u64, at: i64, out: &mut [f32]) -> bool {
        let Some(i) = t.audio.iter().position(|x| x.id == track) else { return false };
        let h = &heard(t)[i];
        if !h.main && !h.sends.contains(&true) {
            return false;
        }
        out.fill(0.0);
        self.clips(p, t, &t.audio[i], path, at, out, false);
        true
    }

    /// Adds the clips of a track. `whole` runs their effects as well.
    #[allow(clippy::too_many_arguments)]
    fn clips(&mut self, p: &Project, t: &Timeline, track: &Track, path: u64, start: i64, out: &mut [f32], whole: bool) -> bool {
        let len = (out.len() / 2) as i64;
        let fps = t.fps;
        let step = per_frame(fps);
        let first = (start as f64 / step).floor() as i64 - 1;
        let last = ((start + len) as f64 / step).ceil() as i64 + 1;
        let mut any = false;
        // Clips in the block, and their neighbours, which may reach in by a transition.
        let from = track.clips.partition_point(|c| c.end() < first).saturating_sub(1);
        for (i, c) in track.clips.iter().enumerate().skip(from) {
            let before = i.checked_sub(1).map(|p| &track.clips[p]).filter(|p| p.end() == c.start);
            let after = track.clips.get(i + 1).filter(|n| n.start == c.end());
            // Where the clip sounds and over which frames it rises and falls.
            let over = |t: Transition, cut: i64| (cut - t.before_cut(), t.duration, t.kind);
            let rise = c.transition_in.map(|t| if before.is_some() { over(t, c.start) } else { (c.start, t.duration, t.kind) });
            let fall = match after {
                Some(n) => n.transition_in.map(|t| over(t, n.start)),
                None => c.transition_out.map(|t| (c.end() - t.duration, t.duration, t.kind)),
            };
            let a = rise.map_or(c.start, |r| r.0);
            let b = fall.map_or(c.end(), |f| f.0 + f.1);
            if a > last {
                break;
            }
            if b < first || !c.enabled || !sounds_at_all(p, c) {
                continue;
            }
            let (s0, s1) = (fps.frames_to_samples(a).max(start), fps.frames_to_samples(b).min(start + len));
            if s0 >= s1 {
                continue;
            }
            any = true;
            let key = (path, c.id);
            let late = if whole { late(&c.audio_fx) } else { 0 };
            let mut v = self.voices.remove(&key).filter(|v| v.next == s0 && v.late == late).unwrap_or_default();
            let mut sound = vec![0.0f32; (s1 - s0) as usize * 2];
            if whole && !c.audio_fx.is_empty() {
                let frame = |s: i64| s as f64 / step - c.start as f64;
                let begin = fps.frames_to_samples(a);
                // A side chain inside a clip hears the same moment of the other track.
                let fill = |m: &mut Self, v: &mut Voice, at: i64, o: &mut [f32]| {
                    m.source(p, t, c, path, v, at, o);
                    let mut rack = std::mem::take(&mut v.rack);
                    let mut listen = |id: Id, k: usize, at: i64, o: &mut [f32]| m.listen(p, t, id, way(path, c.id, 1 + k as u64), at, o);
                    rack.run(&c.audio_fx, at, begin, &frame, o, &mut listen);
                    v.rack = rack;
                };
                if v.used == 0 {
                    // The first sound: let the effects hear what comes before.
                    let mut at = s0 - if self.warm { memory(&c.audio_fx) } else { 0 };
                    let mut scrap = vec![0.0f32; WARM * 2];
                    while at < s0 + late {
                        let n = ((s0 + late - at) as usize).min(WARM);
                        fill(self, &mut v, at, &mut scrap[..n * 2]);
                        at += n as i64;
                    }
                }
                fill(self, &mut v, s0 + late, &mut sound);
                self.look(c.id, &sound);
            } else {
                self.source(p, t, c, path, &mut v, s0, &mut sound);
            }
            let (volume, pan) = (c.params.anim(ParamId::Volume), c.params.anim(ParamId::Pan));
            // Gains at the ends of each step, a straight line between.
            let level = |s: i64| -> [f32; 2] {
                let frame = s as f64 / step;
                let local = frame - c.start as f64;
                let mut g = volume.map_or(1.0, |v| gain(v.at_f(local) as f32));
                let part = |r: (i64, i64, TransitionKind), up: bool| {
                    let x = ((frame - r.0 as f64) / r.1 as f64).clamp(0.0, 1.0);
                    let x = if up { x } else { 1.0 - x };
                    // Equal power for different sounds, a straight line for the same one.
                    if r.2 == TransitionKind::LinearFade { x as f32 } else { (x * std::f64::consts::FRAC_PI_2).sin() as f32 }
                };
                g *= rise.map_or(1.0, |r| part(r, true)) * fall.map_or(1.0, |r| part(r, false));
                // Handles shown by a transition lie outside the clip and its fades.
                if (0.0..=c.duration as f64).contains(&local) {
                    g *= c.fade_at(local) as f32;
                }
                let s = pan.map_or([1.0; 2], |p| sides(p.at_f(local)));
                [g * s[0], g * s[1]]
            };
            let to = &mut out[(s0 - start) as usize * 2..];
            let mut g0 = v.gain.unwrap_or_else(|| level(s0));
            for (k, piece) in sound.chunks(STEP * 2).enumerate() {
                let m = piece.len() / 2;
                let g1 = level(s0 + (k * STEP + m) as i64);
                for j in 0..m {
                    let f = j as f32 / m as f32;
                    for ch in 0..2 {
                        to[(k * STEP + j) * 2 + ch] += piece[j * 2 + ch] * (g0[ch] + (g1[ch] - g0[ch]) * f);
                    }
                }
                g0 = g1;
            }
            (v.gain, v.next, v.late, v.used) = (Some(g0), s1, late, self.clock);
            self.voices.insert(key, v);
        }
        any
    }

    /// The sound of a clip at timeline samples, before its effects and volume.
    #[allow(clippy::too_many_arguments)]
    fn source(&mut self, p: &Project, t: &Timeline, c: &Clip, path: u64, v: &mut Voice, at: i64, out: &mut [f32]) {
        let n = out.len() / 2;
        let (fps, step) = (t.fps, per_frame(t.fps));
        let begin = fps.frames_to_samples(c.start);
        let from = c.source_in_us as f64 * 0.048;
        let local = at - begin;
        let pitch = c.params.anim(ParamId::Pitch).map_or(0.0, |a| a.at_f(local as f64 / step));
        let plain = c.speed == 1.0 && c.ramp().is_none();
        if plain && pitch == 0.0 {
            v.stretch = None;
            if c.reverse {
                let total = fps.frames_to_samples(c.end()) - begin;
                self.raw(p, c, path, true, from.round() as i64 + total - local - n as i64, out);
                turn(out);
            } else {
                self.raw(p, c, path, false, from.round() as i64 + local, out);
            }
            return;
        }
        // Place in the source for a sample of the timeline.
        let place = |s: f64| {
            let x = (s - begin as f64) / step;
            from + c.span_us_f(if c.reverse { c.duration as f64 - x } else { x }, fps) * 0.048
        };
        if c.tape && pitch == 0.0 {
            v.stretch = None;
            // The way through the source is a straight line over a short piece.
            let mut raw = Vec::new();
            for (k, piece) in out.chunks_mut(PIECE * 2).enumerate() {
                let (s, m) = ((at + (k * PIECE) as i64) as f64, (piece.len() / 2) as f64);
                let (x0, x1) = (place(s), place(s + m));
                let rate = (x1 - x0) / m;
                let wide = margin(rate) as i64 + 1;
                let low = x0.min(x1).floor() as i64 - wide;
                let count = x0.max(x1).ceil() as i64 + wide + 1 - low;
                raw.resize(count as usize * 2, 0.0);
                self.raw(p, c, path, true, low, &mut raw);
                for (i, o) in piece.chunks_exact_mut(2).enumerate() {
                    let x = x0 + rate * i as f64 - low as f64;
                    o.copy_from_slice(&between(|k| [raw[k * 2], raw[k * 2 + 1]], x, rate));
                }
            }
            return;
        }
        let mut factor = 2f64.powf(pitch / 12.0);
        if c.tape {
            factor *= c.speed_at(local as f64 / step);
        }
        let (mut s, base) = v.stretch.take().filter(|_| v.read == at).unwrap_or_else(|| (Stretch::default(), at));
        let back = c.reverse;
        let place = |m: f64| if back { -place(base as f64 + m) } else { place(base as f64 + m) };
        let mut read = |at: i64, o: &mut [f32]| {
            if back {
                // The sound turned around: its sample -k is the source's sample k - 1.
                self.raw(p, c, path, true, -at - (o.len() / 2) as i64, o);
                turn(o);
            } else {
                self.raw(p, c, path, true, at, o);
            }
        };
        s.run(n, factor, &place, &mut read, out);
        v.stretch = Some((s, base));
        v.read = at + n as i64;
    }

    /// Samples of a clip's media or nested timeline. `anywhere`: the reads do not follow each
    /// other.
    fn raw(&mut self, p: &Project, c: &Clip, path: u64, anywhere: bool, at: i64, out: &mut [f32]) {
        match c.kind {
            ClipKind::Media { media } => match p.media_item(media) {
                Some(item) => self.store.open(item).read(at, out),
                None => out.fill(0.0),
            },
            ClipKind::Nested { timeline } => {
                let Some(t) = p.timeline_by_id(timeline) else { return out.fill(0.0) };
                let only = (t.kind == TimelineKind::Multicam).then(|| c.angle.unwrap_or(0).min(t.audio.len().max(1) - 1));
                let path = way(path, c.id, 0);
                if !anywhere {
                    return self.timeline(p, t, path, only, at, out, None);
                }
                let n = (out.len() / 2) as i64;
                for k in at.div_euclid(CHUNK)..=(at + n - 1).div_euclid(CHUNK) {
                    if !self.tapes.get(&path).is_some_and(|t| t.contains_key(&k)) {
                        let mut piece = vec![0.0f32; CHUNK as usize * 2];
                        self.timeline(p, t, path, only, k * CHUNK, &mut piece, None);
                        let tape = self.tapes.entry(path).or_default();
                        tape.insert(k, piece);
                        tape.retain(|i, _| (i - k).abs() < 8);
                    }
                    let piece = &self.tapes[&path][&k];
                    let (a, b) = ((k * CHUNK).max(at), ((k + 1) * CHUNK).min(at + n));
                    out[(a - at) as usize * 2..(b - at) as usize * 2]
                        .copy_from_slice(&piece[(a - k * CHUNK) as usize * 2..(b - k * CHUNK) as usize * 2]);
                }
            }
            _ => out.fill(0.0),
        }
    }
}

fn sounds_at_all(p: &Project, c: &Clip) -> bool {
    match c.kind {
        ClipKind::Media { media } => p.media_item(media).is_some_and(|m| m.has_audio && m.kind != MediaKind::Image),
        ClipKind::Nested { timeline } => p.timeline_by_id(timeline).is_some(),
        _ => false,
    }
}

/// Plays a piece backwards.
fn turn(buf: &mut [f32]) {
    let n = buf.len() / 2;
    for i in 0..n / 2 {
        for ch in 0..2 {
            buf.swap(i * 2 + ch, (n - 1 - i) * 2 + ch);
        }
    }
}

fn peak(buf: &[f32]) -> [f32; 2] {
    buf.chunks_exact(2).fold([0.0f32; 2], |m, s| [m[0].max(s[0].abs()), m[1].max(s[1].abs())])
}

/// The fader and pan of a strip. A change glides over a step, or it would click.
fn fade(buf: &mut [f32], at: i64, frame: &dyn Fn(i64) -> f64, db: f64, pan: f64, auto: &Automation, last: &mut Option<[f32; 2]>) {
    let level = |s: i64| {
        let add = |k: Auto| auto.get(&k).map_or(0.0, |a: &Anim| a.at_f(frame(s)));
        let g = gain((db + add(Auto::Volume)) as f32);
        sides((pan + add(Auto::Pan)).clamp(-1.0, 1.0)).map(|s| s * g)
    };
    let still = auto.is_empty();
    let to = level(at);
    let mut g0 = last.unwrap_or(to);
    if still && g0 == to {
        if to != [1.0; 2] {
            buf.chunks_exact_mut(2).for_each(|s| (s[0], s[1]) = (s[0] * to[0], s[1] * to[1]));
        }
        *last = Some(to);
        return;
    }
    for (k, piece) in buf.chunks_mut(STEP * 2).enumerate() {
        let m = piece.len() / 2;
        let g1 = if still { to } else { level(at + (k * STEP + m) as i64) };
        for (j, s) in piece.chunks_exact_mut(2).enumerate() {
            let f = j as f32 / m as f32;
            (0..2).for_each(|ch| s[ch] *= g0[ch] + (g1[ch] - g0[ch]) * f);
        }
        g0 = g1;
    }
    *last = Some(g0);
}
