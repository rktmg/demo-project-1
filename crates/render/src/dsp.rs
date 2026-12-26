// SPDX-License-Identifier: GPL-3.0-or-later
//! Sound effects. Everything is 48 kHz interleaved stereo; an effect keeps what it needs from
//! the past in itself, so blocks of any size give the same sound.

use realfft::{num_complex::Complex, ComplexToReal, RealFftPlanner, RealToComplex};
use std::collections::VecDeque;
use std::f32::consts::{PI, TAU};
use std::sync::Arc;
use yc_core::{AudioFx, AudioFxKind};

pub const RATE: f32 = 48_000.0;

pub fn gain(db: f32) -> f32 {
    if db <= -96.0 { 0.0 } else { 10f32.powf(db / 20.0) }
}

fn db(x: f32) -> f32 {
    20.0 * x.max(1e-6).log10()
}

/// One effect at work.
pub trait Fx: Send {
    /// `v` holds the settings, `key` the sound a side chain listens to.
    fn run(&mut self, buf: &mut [f32], v: &[f32], key: Option<&[f32]>);
    /// The settings of a plug-in, by its own numbers.
    fn set(&mut self, _: &std::collections::BTreeMap<u32, f64>) {}
    /// Samples the sound comes out later than it went in.
    fn latency(&self) -> usize {
        0
    }
    /// How much a dynamics effect turns down right now, in dB.
    fn reduction(&self) -> f32 {
        0.0
    }
}

/// An effect ready to run, plug-ins included.
pub fn make_for(f: &AudioFx) -> Box<dyn Fx> {
    match &f.plugin {
        Some(p) => Box::new(crate::clap::Plugin::new(p)),
        None => make(f.kind),
    }
}

/// How much later than its input an effect answers, without making one.
pub fn latency(f: &AudioFx) -> usize {
    match f.kind {
        _ if !f.enabled => 0,
        AudioFxKind::Limiter => AHEAD,
        AudioFxKind::NoiseReduction => N,
        AudioFxKind::VoiceIsolation => FRAME * 2,
        AudioFxKind::PitchShift => crate::stretch::LATE as usize,
        AudioFxKind::Plugin => f.plugin.as_ref().map_or(0, |p| crate::clap::latency(p)),
        _ => 0,
    }
}

/// How much of the sound before a place an effect must have heard to be right there.
pub fn memory(f: &AudioFx) -> usize {
    let v = |i: usize| f.at(i, 0) as f32;
    let ms = match f.kind {
        _ if !f.enabled => 0.0,
        AudioFxKind::Reverb => v(2) * 1000.0 + v(3),
        // Until the echoes are 60 dB down.
        AudioFxKind::Delay => v(1) * (1.0 + 6.9 / -v(2).clamp(0.001, 0.95).ln()),
        AudioFxKind::NoiseReduction | AudioFxKind::Plugin => 1500.0,
        AudioFxKind::VoiceIsolation => 500.0,
        AudioFxKind::Compressor => v(3) * 3.0,
        AudioFxKind::Ducker | AudioFxKind::Gate => v(3) + v(4) * 3.0,
        AudioFxKind::Limiter => v(2) * 3.0,
        _ => 60.0,
    };
    (ms.min(4000.0) * 0.001 * RATE) as usize
}

/// Whether an effect goes on sounding after its input has stopped.
pub fn rings(kind: AudioFxKind) -> bool {
    use AudioFxKind::*;
    matches!(kind, Reverb | Delay | Chorus | Flanger)
}

pub fn make(kind: AudioFxKind) -> Box<dyn Fx> {
    use AudioFxKind::*;
    match kind {
        Equalizer => Box::new(Eq::default()),
        Compressor => Box::new(Comp::default()),
        Limiter => Box::new(Limit::default()),
        Gate => Box::new(Gate_::default()),
        DeEsser => Box::new(Ess::default()),
        Ducker => Box::new(Duck::default()),
        NoiseReduction => Box::new(Denoise::new()),
        VoiceIsolation => Box::new(Voice::new()),
        DeHum => Box::new(Hum::default()),
        Reverb => Box::new(Verb::new()),
        Delay => Box::new(Echo::new()),
        Chorus => Box::new(Mod::new(false)),
        Flanger => Box::new(Mod::new(true)),
        Distortion => Box::new(Drive::default()),
        StereoWidth => Box::new(Width::default()),
        PitchShift => Box::new(crate::stretch::Shifter::new()),
        Utility => Box::new(Tools),
        Plugin => Box::new(Nothing),
    }
}

struct Nothing;
impl Fx for Nothing {
    fn run(&mut self, _: &mut [f32], _: &[f32], _: Option<&[f32]>) {}
}

// ---- filters ------------------------------------------------------------------------------

/// Second-order filter after the cookbook by Robert Bristow-Johnson.
#[derive(Clone, Copy, Debug, Default)]
pub struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
    z: [[f32; 2]; 2],
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Shape {
    Bell(f32),
    LowShelf(f32),
    HighShelf(f32),
    LowCut,
    HighCut,
    Notch,
}

impl Biquad {
    pub fn set(&mut self, shape: Shape, freq: f32, q: f32) {
        let w = TAU * (freq / RATE).clamp(0.0001, 0.49);
        let (s, c) = w.sin_cos();
        let alpha = s / (2.0 * q.max(0.05));
        let (b, a) = match shape {
            Shape::Bell(g) => {
                let k = 10f32.powf(g / 40.0);
                ([1.0 + alpha * k, -2.0 * c, 1.0 - alpha * k], [1.0 + alpha / k, -2.0 * c, 1.0 - alpha / k])
            }
            Shape::LowShelf(g) | Shape::HighShelf(g) => {
                let k = 10f32.powf(g / 40.0);
                let r = 2.0 * k.sqrt() * alpha;
                let c = if matches!(shape, Shape::LowShelf(_)) { c } else { -c };
                let sign = if matches!(shape, Shape::LowShelf(_)) { 1.0 } else { -1.0 };
                (
                    [
                        k * ((k + 1.0) - (k - 1.0) * c + r),
                        sign * 2.0 * k * ((k - 1.0) - (k + 1.0) * c),
                        k * ((k + 1.0) - (k - 1.0) * c - r),
                    ],
                    [
                        (k + 1.0) + (k - 1.0) * c + r,
                        sign * -2.0 * ((k - 1.0) + (k + 1.0) * c),
                        (k + 1.0) + (k - 1.0) * c - r,
                    ],
                )
            }
            Shape::LowCut => ([(1.0 + c) / 2.0, -(1.0 + c), (1.0 + c) / 2.0], [1.0 + alpha, -2.0 * c, 1.0 - alpha]),
            Shape::HighCut => ([(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0], [1.0 + alpha, -2.0 * c, 1.0 - alpha]),
            Shape::Notch => ([1.0, -2.0 * c, 1.0], [1.0 + alpha, -2.0 * c, 1.0 - alpha]),
        };
        self.b = b.map(|v| v / a[0]);
        self.a = [a[1] / a[0], a[2] / a[0]];
    }

    #[inline]
    pub fn step(&mut self, ch: usize, x: f32) -> f32 {
        let z = &mut self.z[ch];
        let y = self.b[0] * x + z[0];
        z[0] = self.b[1] * x - self.a[0] * y + z[1];
        z[1] = self.b[2] * x - self.a[1] * y;
        // Very small numbers slow the processor down.
        if z[0].abs() < 1e-20 {
            z[0] = 0.0;
        }
        y
    }

    /// Level the filter gives a frequency, in dB; for drawing.
    pub fn response(&self, freq: f32) -> f32 {
        let w = TAU * freq / RATE;
        let e = |k: f32| Complex::new((w * k).cos(), -(w * k).sin());
        let n = e(0.0) * self.b[0] + e(1.0) * self.b[1] + e(2.0) * self.b[2];
        let d = e(0.0) + e(1.0) * self.a[0] + e(2.0) * self.a[1];
        20.0 * (n.norm() / d.norm().max(1e-9)).max(1e-6).log10()
    }
}

/// The filters of an equalizer's settings; `None` for bands that do nothing.
pub fn bands(v: &[f32]) -> [Option<(Shape, f32, f32)>; 6] {
    std::array::from_fn(|i| {
        let [kind, freq, g, q] = [0, 1, 2, 3].map(|k| v.get(i * 4 + k).copied().unwrap_or(0.0));
        let shape = match kind as usize {
            1 if g != 0.0 => Shape::Bell(g),
            2 if g != 0.0 => Shape::LowShelf(g),
            3 if g != 0.0 => Shape::HighShelf(g),
            4 => Shape::LowCut,
            5 => Shape::HighCut,
            6 => Shape::Notch,
            _ => return None,
        };
        Some((shape, freq, q))
    })
}

#[derive(Default)]
struct Eq {
    set: [Option<(Shape, f32, f32)>; 6],
    f: [Biquad; 6],
}

impl Fx for Eq {
    fn run(&mut self, buf: &mut [f32], v: &[f32], _: Option<&[f32]>) {
        let new = bands(v);
        for i in 0..6 {
            if new[i] != self.set[i] {
                if let Some((s, f, q)) = new[i] {
                    self.f[i].set(s, f, q);
                }
                self.set[i] = new[i];
            }
        }
        let g = gain(v.get(24).copied().unwrap_or(0.0));
        for s in buf.chunks_exact_mut(2) {
            for (ch, x) in s.iter_mut().enumerate() {
                for i in 0..6 {
                    if new[i].is_some() {
                        *x = self.f[i].step(ch, *x);
                    }
                }
                *x *= g;
            }
        }
    }
}

#[derive(Default)]
struct Hum {
    set: (f32, usize),
    f: Vec<Biquad>,
}

impl Fx for Hum {
    fn run(&mut self, buf: &mut [f32], v: &[f32], _: Option<&[f32]>) {
        let base = if v[0] > 0.5 { 60.0 } else { 50.0 };
        let set = (base, v[1].round().max(1.0) as usize);
        if set != self.set {
            self.set = set;
            self.f = (1..=set.1)
                .map(|i| {
                    let mut b = Biquad::default();
                    b.set(Shape::Notch, base * i as f32, 18.0 + i as f32 * 5.0);
                    b
                })
                .collect();
        }
        for s in buf.chunks_exact_mut(2) {
            for (ch, x) in s.iter_mut().enumerate() {
                let y = self.f.iter_mut().fold(*x, |y, f| f.step(ch, y));
                *x += (y - *x) * v[2];
            }
        }
    }
}

// ---- dynamics -----------------------------------------------------------------------------

fn slope(ms: f32) -> f32 {
    (-1.0 / (ms.max(0.01) * 0.001 * RATE)).exp()
}

#[derive(Default)]
struct Comp {
    level: f32,
    down: f32,
}

impl Fx for Comp {
    fn run(&mut self, buf: &mut [f32], v: &[f32], key: Option<&[f32]>) {
        let (threshold, ratio, knee, make_up, mix) = (v[0], v[1].max(1.0), v[4], gain(v[5]), v[6]);
        // The level is held over the zero crossings of low notes.
        let (attack, release, fall) = (slope(v[2]), slope(v[3]), slope(25.0));
        for (i, s) in buf.chunks_exact_mut(2).enumerate() {
            let k = key.map_or([s[0], s[1]], |k| [k[i * 2], k[i * 2 + 1]]);
            self.level = k[0].abs().max(k[1].abs()).max(self.level * fall);
            let level = db(self.level);
            let over = level - threshold;
            // Soft knee: between half a knee below and above the ratio comes in gradually.
            let want = if over <= -knee / 2.0 {
                0.0
            } else if over < knee / 2.0 {
                (over + knee / 2.0).powi(2) / (2.0 * knee.max(1e-3)) * (1.0 - 1.0 / ratio)
            } else {
                over * (1.0 - 1.0 / ratio)
            };
            let k = if want > self.down { attack } else { release };
            self.down = want + (self.down - want) * k;
            let g = gain(-self.down) * make_up;
            s.iter_mut().for_each(|x| *x *= 1.0 + (g - 1.0) * mix);
        }
    }
    fn reduction(&self) -> f32 {
        self.down
    }
}

const AHEAD: usize = 240;

/// Looks 5 ms ahead, so no peak gets through and nothing is bent.
#[derive(Default)]
struct Limit {
    line: VecDeque<[f32; 2]>,
    /// Gains needed for the samples in the line, smallest first from the front.
    need: VecDeque<(usize, f32)>,
    at: usize,
    g: f32,
    started: bool,
}

impl Fx for Limit {
    fn run(&mut self, buf: &mut [f32], v: &[f32], _: Option<&[f32]>) {
        if !self.started {
            self.started = true;
            self.g = 1.0;
            self.line = vec![[0.0; 2]; AHEAD].into();
        }
        let (push, top, release) = (gain(v[0]), gain(v[1]), slope(v[2]));
        // Reaches the needed gain by the time the peak comes out.
        let attack = slope(1.0);
        for s in buf.chunks_exact_mut(2) {
            let x = [s[0] * push, s[1] * push];
            let peak = x[0].abs().max(x[1].abs());
            let want = if peak > top { top / peak } else { 1.0 };
            while self.need.back().is_some_and(|n| n.1 >= want) {
                self.need.pop_back();
            }
            self.need.push_back((self.at, want));
            while self.need.front().is_some_and(|n| n.0 + AHEAD < self.at) {
                self.need.pop_front();
            }
            self.at += 1;
            let low = self.need.front().map_or(1.0, |n| n.1);
            let k = if low < self.g { attack } else { release };
            self.g = low + (self.g - low) * k;
            self.line.push_back(x);
            let o = self.line.pop_front().unwrap();
            for ch in 0..2 {
                // What little the smooth gain lets through is cut.
                s[ch] = (o[ch] * self.g).clamp(-top, top);
            }
        }
    }
    fn latency(&self) -> usize {
        AHEAD
    }
    fn reduction(&self) -> f32 {
        -db(self.g.max(1e-3))
    }
}

#[derive(Default)]
struct Gate_ {
    open: f32,
    hold: f32,
    level: f32,
}

impl Fx for Gate_ {
    fn run(&mut self, buf: &mut [f32], v: &[f32], _: Option<&[f32]>) {
        let (attack, release, floor) = (slope(v[2]), slope(v[4]), gain(v[1]));
        let fall = slope(8.0);
        for s in buf.chunks_exact_mut(2) {
            self.level = s[0].abs().max(s[1].abs()).max(self.level * fall);
            let over = db(self.level) > v[0];
            if over {
                self.hold = v[3] * 0.001 * RATE;
            } else {
                self.hold = (self.hold - 1.0).max(0.0);
            }
            let want = if over || self.hold > 0.0 { 1.0 } else { 0.0 };
            let k = if want > self.open { attack } else { release };
            self.open = want + (self.open - want) * k;
            let g = floor + (1.0 - floor) * self.open;
            s.iter_mut().for_each(|x| *x *= g);
        }
    }
    fn reduction(&self) -> f32 {
        (1.0 - self.open) * 30.0
    }
}

#[derive(Default)]
struct Ess {
    freq: f32,
    split: Biquad,
    down: f32,
}

impl Fx for Ess {
    fn run(&mut self, buf: &mut [f32], v: &[f32], _: Option<&[f32]>) {
        if v[0] != self.freq {
            self.freq = v[0];
            self.split.set(Shape::LowCut, v[0], 0.71);
        }
        let (attack, release) = (slope(0.8), slope(60.0));
        for s in buf.chunks_exact_mut(2) {
            let h = [self.split.step(0, s[0]), self.split.step(1, s[1])];
            let over = (db(h[0].abs().max(h[1].abs())) - v[1]).max(0.0);
            let want = over.min(v[2]);
            let k = if want > self.down { attack } else { release };
            self.down = want + (self.down - want) * k;
            let g = 1.0 - gain(-self.down);
            (0..2).for_each(|ch| s[ch] -= h[ch] * g);
        }
    }
    fn reduction(&self) -> f32 {
        self.down
    }
}

#[derive(Default)]
struct Duck {
    level: f32,
    hold: f32,
    down: f32,
}

impl Fx for Duck {
    fn run(&mut self, buf: &mut [f32], v: &[f32], key: Option<&[f32]>) {
        let Some(key) = key else { return };
        let (attack, release, fall) = (slope(v[2]), slope(v[4]), slope(30.0));
        for (s, k) in buf.chunks_exact_mut(2).zip(key.chunks_exact(2)) {
            self.level = k[0].abs().max(k[1].abs()).max(self.level * fall);
            if db(self.level) > v[0] {
                self.hold = v[3] * 0.001 * RATE;
            } else {
                self.hold = (self.hold - 1.0).max(0.0);
            }
            let want = if self.hold > 0.0 { v[1] } else { 0.0 };
            let k = if want > self.down { attack } else { release };
            self.down = want + (self.down - want) * k;
            let g = gain(-self.down.min(95.0));
            s.iter_mut().for_each(|x| *x *= g);
        }
    }
    fn reduction(&self) -> f32 {
        self.down
    }
}

// ---- cleaning -----------------------------------------------------------------------------

const N: usize = 2048;
const HOP: usize = 512;

/// One side of the noise reduction: short pieces are taken apart into frequencies, and what is
/// not louder than the noise that was always there is turned down.
struct Side {
    input: VecDeque<f32>,
    output: VecDeque<f32>,
    add: Vec<f32>,
    noise: Vec<f32>,
    smooth: Vec<f32>,
    low: Vec<f32>,
    keep: Vec<f32>,
    count: usize,
}

struct Denoise {
    sides: [Side; 2],
    window: Vec<f32>,
    fft: Arc<dyn RealToComplex<f32>>,
    back: Arc<dyn ComplexToReal<f32>>,
}

impl Denoise {
    fn new() -> Self {
        let mut p = RealFftPlanner::new();
        let side = || Side {
            input: vec![0.0; N - HOP].into(),
            output: vec![0.0; HOP].into(),
            add: vec![0.0; N],
            noise: vec![0.0; N / 2 + 1],
            smooth: vec![0.0; N / 2 + 1],
            low: vec![f32::MAX; N / 2 + 1],
            keep: vec![1.0; N / 2 + 1],
            count: 0,
        };
        Self {
            sides: [side(), side()],
            // A root of Hann on both ways adds up to a constant.
            window: (0..N).map(|i| (0.5 - 0.5 * (TAU * i as f32 / N as f32).cos()).sqrt()).collect(),
            fft: p.plan_fft_forward(N),
            back: p.plan_fft_inverse(N),
        }
    }
}

impl Fx for Denoise {
    fn run(&mut self, buf: &mut [f32], v: &[f32], _: Option<&[f32]>) {
        let floor = gain(-v[0] * 40.0);
        let over = 1.0 + v[1] * 4.0;
        for (ch, side) in self.sides.iter_mut().enumerate() {
            for s in buf.chunks_exact_mut(2) {
                side.input.push_back(s[ch]);
                if side.input.len() == N {
                    // Digital silence says nothing about the noise.
                    let heard = side.input.iter().filter(|v| **v == 0.0).count() < N / 16;
                    let mut x: Vec<f32> = side.input.iter().zip(&self.window).map(|(a, w)| a * w).collect();
                    let mut spec = self.fft.make_output_vec();
                    let _ = self.fft.process(&mut x, &mut spec);
                    // Averages over neighbours swing far less than single frequencies.
                    let power: Vec<f32> = spec.iter().map(|c| c.norm_sqr()).collect();
                    for i in 0..power.len() {
                        let near = &power[i.saturating_sub(2)..(i + 3).min(power.len())];
                        let p = near.iter().sum::<f32>() / near.len() as f32;
                        if heard {
                            side.smooth[i] = if side.count == 0 { p } else { side.smooth[i] * 0.85 + p * 0.15 };
                            // The quietest moment of the last seconds is the noise; the lowest of
                            // many averages lies well under its mean.
                            side.low[i] = side.low[i].min(side.smooth[i]);
                            let guess = side.low[i] * 2.0;
                            side.noise[i] = if side.count == 0 { guess } else { side.noise[i] * 0.94 + guess * 0.06 };
                            side.low[i] *= 1.003;
                        }
                        let q = p * 0.4 + side.smooth[i] * 0.6;
                        let want = (1.0 - over * side.noise[i] / q.max(1e-12)).max(0.0).sqrt().max(floor);
                        // Opens fast and closes slowly, or single tones would chirp.
                        let k = if want > side.keep[i] { 0.35 } else { 0.8 };
                        side.keep[i] = want + (side.keep[i] - want) * k;
                    }
                    side.count += heard as usize;
                    for i in 0..spec.len() {
                        let near = (side.keep[i.saturating_sub(1)] + side.keep[i] + side.keep[(i + 1).min(N / 2)]) / 3.0;
                        spec[i] *= near;
                    }
                    (spec[0].im, spec[N / 2].im) = (0.0, 0.0);
                    let mut y = self.back.make_output_vec();
                    let _ = self.back.process(&mut spec, &mut y);
                    // Four pieces overlap; the root windows add up to two.
                    for i in 0..N {
                        side.add[i] += y[i] * self.window[i] / N as f32 / 2.0;
                    }
                    side.output.extend(&side.add[..HOP]);
                    side.add.copy_within(HOP.., 0);
                    side.add[N - HOP..].fill(0.0);
                    side.input.drain(..HOP);
                }
                s[ch] = side.output.pop_front().unwrap_or(0.0);
            }
        }
    }
    fn latency(&self) -> usize {
        N
    }
}

const FRAME: usize = nnnoiseless::DenoiseState::FRAME_SIZE;

/// Keeps speech and removes everything else, with the network of RNNoise.
struct Voice {
    net: [Box<nnnoiseless::DenoiseState<'static>>; 2],
    input: [Vec<f32>; 2],
    output: [VecDeque<f32>; 2],
    dry: VecDeque<[f32; 2]>,
}

impl Voice {
    fn new() -> Self {
        Self {
            net: [nnnoiseless::DenoiseState::new(), nnnoiseless::DenoiseState::new()],
            input: Default::default(),
            output: [vec![0.0; FRAME].into(), vec![0.0; FRAME].into()],
            // The network answers one frame later on top.
            dry: vec![[0.0; 2]; FRAME * 2].into(),
        }
    }
}

impl Fx for Voice {
    fn run(&mut self, buf: &mut [f32], v: &[f32], _: Option<&[f32]>) {
        for s in buf.chunks_exact_mut(2) {
            self.dry.push_back([s[0], s[1]]);
            let dry = self.dry.pop_front().unwrap();
            for ch in 0..2 {
                self.input[ch].push(s[ch] * 32768.0);
                if self.input[ch].len() == FRAME {
                    let mut out = [0.0f32; FRAME];
                    self.net[ch].process_frame(&mut out, &self.input[ch]);
                    self.output[ch].extend(out.iter().map(|x| x / 32768.0));
                    self.input[ch].clear();
                }
                let wet = self.output[ch].pop_front().unwrap_or(0.0);
                s[ch] = dry[ch] + (wet - dry[ch]) * v[0];
            }
        }
    }
    fn latency(&self) -> usize {
        FRAME * 2
    }
}

// ---- space and time -----------------------------------------------------------------------

/// A ring of samples that can be read between two of them.
struct Line {
    d: Vec<f32>,
    at: usize,
}

impl Line {
    fn new(n: usize) -> Self {
        Self { d: vec![0.0; n], at: 0 }
    }
    fn push(&mut self, x: f32) {
        self.d[self.at] = x;
        self.at = (self.at + 1) % self.d.len();
    }
    /// The sample from `back` samples ago.
    fn read(&self, back: f32) -> f32 {
        let n = self.d.len();
        let back = back.clamp(1.0, n as f32 - 2.0);
        let (i, f) = (back as usize, back.fract());
        let a = self.d[(self.at + n - i) % n];
        let b = self.d[(self.at + n - i - 1) % n];
        a + (b - a) * f
    }
}

/// Eight lines that feed each other through a Hadamard matrix.
struct Verb {
    pre: [Line; 2],
    lines: Vec<Line>,
    damp: [f32; 8],
    spread: [Vec<Line>; 2],
    t: f32,
}

const LENGTHS: [f32; 8] = [1423.0, 1637.0, 1871.0, 2087.0, 2293.0, 2579.0, 2861.0, 3163.0];
const SPREAD: [usize; 4] = [142, 379, 107, 277];

impl Verb {
    fn new() -> Self {
        let spread = || SPREAD.iter().map(|n| Line::new(n * 2)).collect();
        Self {
            pre: [Line::new(13_000), Line::new(13_000)],
            lines: LENGTHS.iter().map(|n| Line::new((*n * 2.6) as usize)).collect(),
            damp: [0.0; 8],
            spread: [spread(), spread()],
            t: 0.0,
        }
    }
}

impl Fx for Verb {
    fn run(&mut self, buf: &mut [f32], v: &[f32], _: Option<&[f32]>) {
        let (mix, decay, damp, width) = (v[0], v[2].max(0.05), v[4] * 0.75, v[5]);
        let size = 0.35 + v[1] * 2.0;
        let pre = (v[3] * 0.001 * RATE).max(1.0);
        let keep: [f32; 8] = std::array::from_fn(|i| 10f32.powf(-3.0 * LENGTHS[i] * size / RATE / decay));
        for s in buf.chunks_exact_mut(2) {
            self.t += 1.0;
            let mut input = [0.0; 2];
            for ch in 0..2 {
                self.pre[ch].push(s[ch]);
                let mut x = self.pre[ch].read(pre);
                // Short all-pass filters blur the first echoes.
                for (k, l) in self.spread[ch].iter_mut().enumerate() {
                    let d = l.read(SPREAD[k] as f32 + ch as f32 * 7.0);
                    let y = x * -0.62 + d;
                    l.push(x + y * 0.62);
                    x = y;
                }
                input[ch] = x;
            }
            let mut o: [f32; 8] = std::array::from_fn(|i| {
                // A slow drift keeps single tones from ringing.
                let drift = (self.t * (0.31 + i as f32 * 0.07) * TAU / RATE).sin() * 4.0;
                self.lines[i].read(LENGTHS[i] * size + drift)
            });
            let (l, r) = (o[0] - o[2] + o[4] - o[6], o[1] - o[3] + o[5] - o[7]);
            for step in [1, 2, 4] {
                for i in (0..8).filter(|i| i & step == 0) {
                    (o[i], o[i + step]) = (o[i] + o[i + step], o[i] - o[i + step]);
                }
            }
            for i in 0..8 {
                let x = o[i] * keep[i] * 0.353_553_4;
                self.damp[i] = x + (self.damp[i] - x) * damp;
                self.lines[i].push(self.damp[i] + input[i % 2] * 0.5);
            }
            let (m, d) = ((l + r) * 0.5, (l - r) * 0.5 * width);
            s[0] = s[0] * (1.0 - mix) + (m + d) * 0.7 * mix;
            s[1] = s[1] * (1.0 - mix) + (m - d) * 0.7 * mix;
        }
    }
}

struct Echo {
    lines: [Line; 2],
    tone: [f32; 2],
}

impl Echo {
    fn new() -> Self {
        Self { lines: [Line::new(97_000), Line::new(97_000)], tone: [0.0; 2] }
    }
}

impl Fx for Echo {
    fn run(&mut self, buf: &mut [f32], v: &[f32], _: Option<&[f32]>) {
        let (mix, time, back) = (v[0], v[1] * 0.001 * RATE, v[2]);
        let k = 1.0 - (-TAU * v[3] / RATE).exp();
        for s in buf.chunks_exact_mut(2) {
            let d = [self.lines[0].read(time), self.lines[1].read(time)];
            for ch in 0..2 {
                self.tone[ch] += (d[ch] - self.tone[ch]) * k;
            }
            if v[4] > 0.5 {
                // The echo jumps from side to side.
                self.lines[0].push((s[0] + s[1]) * 0.5 + self.tone[1] * back);
                self.lines[1].push(self.tone[0] * if back > 0.0 { back.max(0.35) } else { 1.0 });
            } else {
                (0..2).for_each(|ch| self.lines[ch].push(s[ch] + self.tone[ch] * back));
            }
            (0..2).for_each(|ch| s[ch] = s[ch] * (1.0 - mix * 0.5) + self.tone[ch] * mix);
        }
    }
}

struct Mod {
    lines: [Line; 2],
    t: f32,
    flanger: bool,
}

impl Mod {
    fn new(flanger: bool) -> Self {
        Self { lines: [Line::new(4096), Line::new(4096)], t: 0.0, flanger }
    }
}

impl Fx for Mod {
    fn run(&mut self, buf: &mut [f32], v: &[f32], _: Option<&[f32]>) {
        let (mix, depth) = (v[0], v[2] * 0.001 * RATE);
        let back = if self.flanger { v[3] } else { 0.0 };
        let base = if self.flanger { 24.0 } else { 620.0 };
        for s in buf.chunks_exact_mut(2) {
            self.t = (self.t + v[1] / RATE).fract();
            for ch in 0..2 {
                let voices = if self.flanger { 1 } else { 3 };
                let mut wet = 0.0;
                for k in 0..voices {
                    let phase = self.t + ch as f32 * 0.25 + k as f32 / voices as f32;
                    let d = base * (1.0 + k as f32 * 0.21) + depth * (0.5 + 0.5 * (phase * TAU).sin());
                    wet += self.lines[ch].read(d) / (voices as f32).sqrt();
                }
                self.lines[ch].push(s[ch] + wet * back);
                s[ch] = s[ch] * (1.0 - mix * 0.5) + wet * mix;
            }
        }
    }
}

// ---- colour -------------------------------------------------------------------------------

/// Works at double rate, so the new overtones do not fold back.
#[derive(Default)]
struct Drive {
    last: [[f32; 8]; 2],
    out: [[f32; 8]; 2],
    tone: [f32; 2],
    dc: [f32; 2],
    crush: [f32; 2],
    n: u32,
}

/// Half-band filter: the odd taps; the middle one is a half.
const HALF: [f32; 4] = [-0.013_9, 0.061_5, 0.299_1, 0.0];

impl Fx for Drive {
    fn run(&mut self, buf: &mut [f32], v: &[f32], _: Option<&[f32]>) {
        let (g, mix, level) = (gain(v[1]), v[3], gain(v[4]));
        let k = 1.0 - (-TAU * v[2] / RATE).exp();
        let shape = |x: f32| match v[0] as i32 {
            0 => x.tanh(),
            1 => x.clamp(-0.8, 0.8) * 1.2,
            2 => {
                let x = x + 0.18;
                (if x > 0.0 { 1.0 - (-x).exp() } else { x.tanh() * 0.9 }) - 0.165
            }
            _ => x,
        };
        for s in buf.chunks_exact_mut(2) {
            self.n = self.n.wrapping_add(1);
            for ch in 0..2 {
                let dry = s[ch];
                let mut wet;
                if v[0] as i32 == 3 {
                    // Fewer steps in level and time.
                    let every = 1 + (v[1] / 6.0) as u32;
                    if self.n.is_multiple_of(every) {
                        let steps = 2f32.powf((14.0 - v[1] / 4.0).max(2.0));
                        self.crush[ch] = (dry * steps).round() / steps;
                    }
                    wet = self.crush[ch];
                } else {
                    let h = &mut self.last[ch];
                    h.rotate_right(1);
                    h[0] = dry * g;
                    // The sample between, from its neighbours.
                    let between = HALF[2] * 2.0 * (h[2] + h[3]) + HALF[1] * 0.0 * (h[1] + h[4]) - 0.098_2 * (h[1] + h[4]);
                    let (a, b) = (shape(h[3]), shape(between));
                    let o = &mut self.out[ch];
                    o.rotate_right(2);
                    (o[1], o[0]) = (a, b);
                    wet = o[3] * 0.5 + (o[2] + o[4]) * 0.31 - (o[0] + o[6]) * 0.06;
                    // The lopsided tube shape makes a constant part.
                    self.dc[ch] += (wet - self.dc[ch]) * 0.0006;
                    wet -= self.dc[ch];
                }
                self.tone[ch] += (wet - self.tone[ch]) * k;
                s[ch] = (dry + (self.tone[ch] - dry) * mix) * level;
            }
        }
    }
}

#[derive(Default)]
struct Width {
    freq: f32,
    cut: Biquad,
}

impl Fx for Width {
    fn run(&mut self, buf: &mut [f32], v: &[f32], _: Option<&[f32]>) {
        if v[1] != self.freq {
            self.freq = v[1];
            self.cut.set(Shape::LowCut, v[1].max(1.0), 0.71);
        }
        for s in buf.chunks_exact_mut(2) {
            let m = (s[0] + s[1]) * 0.5;
            let mut d = (s[0] - s[1]) * 0.5 * v[0];
            if v[1] > 0.0 {
                d = self.cut.step(0, d);
            }
            (s[0], s[1]) = (m + d, m - d);
        }
    }
}

struct Tools;
impl Fx for Tools {
    fn run(&mut self, buf: &mut [f32], v: &[f32], _: Option<&[f32]>) {
        let g = gain(v[0]);
        for s in buf.chunks_exact_mut(2) {
            if v[1] > 0.5 {
                s[0] = -s[0];
            }
            if v[2] > 0.5 {
                s[1] = -s[1];
            }
            if v[3] > 0.5 {
                s.swap(0, 1);
            }
            if v[4] > 0.5 {
                let m = (s[0] + s[1]) * 0.5;
                (s[0], s[1]) = (m, m);
            }
            s.iter_mut().for_each(|x| *x *= g);
        }
    }
}

/// A steady tone, for tests and the test signal of the device.
pub fn tone(freq: f32, level: f32, n: usize) -> Vec<f32> {
    (0..n).flat_map(|i| [(i as f32 * freq * 2.0 * PI / RATE).sin() * level; 2]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn values(kind: AudioFxKind, set: &[(usize, f64)]) -> Vec<f32> {
        let f = AudioFx::with(kind, set);
        (0..f.values.len()).map(|i| f.at(i, 0) as f32).collect()
    }

    fn run(kind: AudioFxKind, set: &[(usize, f64)], x: &[f32]) -> Vec<f32> {
        let mut o = x.to_vec();
        make(kind).run(&mut o, &values(kind, set), None);
        o
    }

    /// Level of a stretch, in dB, against a full sine.
    fn level(x: &[f32]) -> f32 {
        let e = x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32;
        10.0 * (e * 2.0).max(1e-12).log10()
    }

    fn noise(n: usize) -> Vec<f32> {
        let mut x = 1u32;
        (0..n * 2)
            .map(|_| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (x >> 8) as f32 / 8_388_608.0 - 1.0
            })
            .collect()
    }

    #[test]
    fn blocks_of_any_size_sound_the_same() {
        let x: Vec<f32> = noise(9600).iter().map(|v| v * 0.3).collect();
        for k in AudioFxKind::ALL {
            let v = values(*k, &[]);
            let mut whole = x.clone();
            make(*k).run(&mut whole, &v, Some(&x));
            assert!(whole.iter().all(|v| v.is_finite() && v.abs() < 8.0), "{k:?}");
            let (mut parts, mut fx, mut at) = (x.clone(), make(*k), 0);
            for n in [2, 14, 1000, 3000, 600, 5000, 9584] {
                let end = (at + n).min(parts.len());
                fx.run(&mut parts[at..end], &v, Some(&x[at..end]));
                at = end;
            }
            let far = whole.iter().zip(&parts).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
            assert!(far < 1e-5, "{k:?}: {far}");
        }
    }

    #[test]
    fn latencies_are_what_they_say() {
        // A click must come out exactly that much later.
        for k in [AudioFxKind::Limiter, AudioFxKind::NoiseReduction, AudioFxKind::Equalizer] {
            let mut x = vec![0.0; 9000 * 2];
            (x[2000], x[2001]) = (0.5, 0.5);
            let late = make(k).latency();
            assert_eq!(late, latency(&AudioFx::new(k)), "{k:?}");
            let o = run(k, &[(0, 0.0)], &x);
            let at = o.iter().step_by(2).enumerate().max_by(|a, b| a.1.abs().total_cmp(&b.1.abs())).unwrap().0;
            assert_eq!(at, 1000 + late, "{k:?}");
        }
        // Speech-like bursts through the voice network line up with the dry sound.
        let mut x = vec![0.0; 48_000 * 2];
        for (i, s) in x.chunks_exact_mut(2).enumerate() {
            let on = (i / 4800) % 2 == 1;
            let v: f32 = (1..12).map(|h| (i as f32 * 130.0 * h as f32 * TAU / RATE).sin() / h as f32).sum();
            s.fill(if on { v * 0.15 } else { 0.0 });
        }
        let mut wet = x.clone();
        let mut f = make(AudioFxKind::VoiceIsolation);
        f.run(&mut wet, &[1.0], None);
        let score = |d: usize| (24_000..40_000).map(|i| x[i * 2] * wet[(i + d) * 2]).sum::<f32>();
        let best = (0..2400).max_by(|a, b| score(*a).total_cmp(&score(*b))).unwrap();
        assert!(best.abs_diff(f.latency()) < 6, "{best} instead of {}", f.latency());
    }

    #[test]
    fn dynamics_hold_their_levels() {
        // 12 dB over the threshold at 4:1 leaves 3 dB.
        let x = tone(1000.0, gain(-8.0), 48_000);
        let o = run(AudioFxKind::Compressor, &[(0, -20.0), (1, 4.0), (4, 0.0)], &x);
        assert!((level(&o[48_000..]) + 17.0).abs() < 0.7, "{}", level(&o[48_000..]));
        let o = run(AudioFxKind::Limiter, &[(0, 18.0), (1, -1.0)], &x);
        let peak = o.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(peak <= gain(-1.0) + 1e-6 && peak > gain(-1.3), "{peak}");
        let quiet = tone(1000.0, gain(-60.0), 48_000);
        assert!(level(&run(AudioFxKind::Gate, &[], &quiet)[48_000..]) < -110.0);
        assert!((level(&run(AudioFxKind::Gate, &[], &x)[48_000..]) + 8.0).abs() < 0.1);
        // A ducker turns down while the other sound is there.
        let mut o = x.clone();
        let mut d = make(AudioFxKind::Ducker);
        d.run(&mut o, &values(AudioFxKind::Ducker, &[]), Some(&x));
        assert!((level(&o[60_000..]) + 20.0).abs() < 0.5, "{}", level(&o[60_000..]));
    }

    #[test]
    fn filters_change_what_they_should() {
        let at = |kind, set: &[(usize, f64)], f: f32| level(&run(kind, set, &tone(f, 0.5, 48_000))[48_000..]) - level(&tone(f, 0.5, 48_000));
        use AudioFxKind::*;
        assert!((at(Equalizer, &[(0, 0.0), (9, 1000.0), (10, 6.0)], 1000.0) - 6.0).abs() < 0.1);
        assert!(at(Equalizer, &[(0, 0.0), (9, 1000.0), (10, 6.0)], 60.0).abs() < 0.1);
        assert!(at(Equalizer, &[(0, 0.0), (17, 8000.0), (18, -9.0)], 16_000.0) < -7.5);
        assert!(at(Equalizer, &[(0, 0.0), (5, 120.0), (6, 6.0)], 30.0) > 5.0);
        assert!(at(Equalizer, &[(1, 200.0)], 50.0) < -20.0);
        assert!(at(DeHum, &[], 50.0) < -30.0 && at(DeHum, &[], 1000.0).abs() < 0.2);
        // The drawing tells the same as the sound.
        let mut b = Biquad::default();
        b.set(Shape::HighShelf(-9.0), 8000.0, 0.71);
        assert!((b.response(16_000.0) - at(Equalizer, &[(0, 0.0), (17, 8000.0), (18, -9.0)], 16_000.0)).abs() < 0.1);
    }

    #[test]
    fn noise_goes_and_tones_stay() {
        let n = 48_000 * 4;
        let hiss: Vec<f32> = noise(n).iter().map(|v| v * 0.01).collect();
        let o = run(AudioFxKind::NoiseReduction, &[(0, 1.0)], &hiss);
        let less = level(&o[n..]) - level(&hiss[n..]);
        assert!(less < -15.0, "{less}");
        let through = run(AudioFxKind::NoiseReduction, &[(0, 0.0)], &tone(700.0, 0.3, n));
        assert!((level(&through[n..]) - db(0.3)).abs() < 0.05, "at zero it changes nothing");
        let mut mixed = hiss.clone();
        // A tone that comes and goes, as speech does.
        for (i, s) in mixed.chunks_exact_mut(2).enumerate() {
            if (i / 24_000) % 2 == 1 {
                let v = (i as f32 * 700.0 * TAU / RATE).sin() * 0.3;
                s.iter_mut().for_each(|x| *x += v);
            }
        }
        let o = run(AudioFxKind::NoiseReduction, &[(0, 1.0)], &mixed);
        let on = &o[(5 * 24_000 + 6000) * 2..(6 * 24_000 - 1000) * 2];
        assert!((level(on) - db(0.3)).abs() < 1.0, "{}", level(on));
    }

    #[test]
    fn a_reverb_dies_away_in_its_time() {
        let mut x = vec![0.0; 48_000 * 3 * 2];
        (x[0], x[1]) = (1.0, 1.0);
        let o = run(AudioFxKind::Reverb, &[(0, 1.0), (2, 1.0), (4, 0.0)], &x);
        let part = |a: f32| {
            let i = (a * RATE) as usize * 2;
            level(&o[i..i + 9600])
        };
        // 60 dB in one second.
        let fall = part(0.3) - part(0.8);
        assert!((fall - 30.0).abs() < 4.0, "{fall}");
    }
}
