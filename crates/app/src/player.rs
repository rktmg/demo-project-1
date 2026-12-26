// SPDX-License-Identifier: GPL-3.0-or-later
//! Plays a timeline: one thread draws the picture that is due, one keeps the sound queue
//! filled. The sound device is the clock when there is one, else the system clock. A picture
//! that comes too late is skipped, the sound never waits.

use crate::audio_out::AudioOut;
use parking_lot::{Condvar, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use std::sync::atomic::AtomicU64;
use yc_core::eval::{print, Print};
use yc_core::Project;
use yc_render::{Engine, Levels, Loudness, Mixer, Picture, Renderer};

/// The picture engine. It is made by the first thread that needs it, so the window does not
/// wait for the graphics card, and made anew when the settings change.
#[derive(Default)]
pub struct EngineCell {
    /// Whether to use the card, and with 32 bits per channel.
    wish: Mutex<(bool, bool)>,
    made: Mutex<Option<Arc<Engine>>>,
    version: AtomicU64,
}

impl EngineCell {
    pub fn new(gpu: bool, precise: bool) -> Arc<Self> {
        Arc::new(Self { wish: Mutex::new((gpu, precise)), ..Self::default() })
    }

    pub fn choose(&self, gpu: bool, precise: bool) {
        if std::mem::replace(&mut *self.wish.lock(), (gpu, precise)) != (gpu, precise) {
            *self.made.lock() = None;
            self.version.fetch_add(1, Ordering::Release);
        }
    }

    pub fn get(&self) -> Arc<Engine> {
        let mut made = self.made.lock();
        let (gpu, precise) = *self.wish.lock();
        made.get_or_insert_with(|| Arc::new(if gpu { Engine::best(precise) } else { Engine::processor() })).clone()
    }

    /// Its name, once it is made.
    pub fn name(&self) -> Option<String> {
        self.made.try_lock()?.as_ref().map(|e| e.name().to_string())
    }
}

/// Finished pictures by frame and size.
#[derive(Default)]
struct Cache {
    pictures: HashMap<(i64, usize, usize), (Print, Arc<Picture>, u64)>,
    bytes: usize,
    clock: u64,
}

impl Cache {
    fn get(&mut self, key: (i64, usize, usize), print: &Print) -> Option<Arc<Picture>> {
        self.clock += 1;
        let hit = self.pictures.get_mut(&key).filter(|p| p.0 == *print)?;
        hit.2 = self.clock;
        Some(hit.1.clone())
    }

    fn put(&mut self, key: (i64, usize, usize), print: Print, p: Arc<Picture>, room: usize) {
        self.clock += 1;
        self.bytes += p.data.len();
        if let Some(old) = self.pictures.insert(key, (print, p, self.clock)) {
            self.bytes -= old.1.data.len();
        }
        while self.bytes > room && self.pictures.len() > 1 {
            let oldest = *self.pictures.iter().min_by_key(|p| p.1 .2).unwrap().0;
            self.bytes -= self.pictures.remove(&oldest).unwrap().1.data.len();
        }
    }
}

struct Run {
    /// Timeline frame at the start of this run and its speed, negative backwards.
    from: f64,
    rate: f64,
    started: Instant,
    /// Play stops here (or starts over with loop).
    range: (i64, i64),
}

struct State {
    project: Arc<Project>,
    frame: i64,
    size: (usize, usize),
    run: Option<Run>,
    looping: bool,
    /// The strip whose sound is looked at.
    tap: Option<yc_core::Id>,
    /// A moment of sound to play while the playhead is dragged.
    scrub: Option<i64>,
    /// Grows with everything that makes the picture on screen out of date.
    wanted: u64,
    forget: bool,
    quit: bool,
}

pub struct Shown {
    pub image: Arc<Picture>,
    #[cfg_attr(not(test), allow(dead_code))]
    pub frame: i64,
    pub serial: u64,
}

/// Loudness of what was played since the last start: momentary, short-term, integrated and
/// range in LUFS and LU, true peak in dBTP.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    pub momentary: f64,
    pub short: f64,
    pub integrated: f64,
    pub range: f64,
    pub peak: f64,
}

impl Default for Reading {
    fn default() -> Self {
        Self { momentary: -120.0, short: -120.0, integrated: -120.0, range: 0.0, peak: -120.0 }
    }
}

struct Shared {
    state: Mutex<State>,
    wake: Condvar,
    shown: Mutex<Option<Shown>>,
    levels: Mutex<Levels>,
    reading: Mutex<Reading>,
    /// Pictures drawn and skipped since play started.
    stats: Mutex<(u64, u64)>,
    audio: AudioOut,
    device_clock: AtomicBool,
    engine: Arc<EngineCell>,
    cache: Mutex<Cache>,
    /// Bytes for finished pictures, and whether to fill them while idle.
    room: AtomicU64,
    ahead: AtomicBool,
}

pub struct Player {
    shared: Arc<Shared>,
}

type Notify = Arc<dyn Fn() + Send + Sync>;

impl Run {
    fn frame(&self, s: &Shared, fps: f64) -> f64 {
        // At other speeds the queue holds sound that was already sped up, so its time is the
        // run's time at any rate.
        let time = if s.device_clock.load(Ordering::Acquire) {
            s.audio.position().unwrap_or(0.0)
        } else {
            self.started.elapsed().as_secs_f64()
        };
        self.from + time * self.rate * fps
    }
}

impl Player {
    pub fn new(project: Arc<Project>, audio: AudioOut, mixer: Mixer, engine: Arc<EngineCell>, notify: Notify) -> Self {
        let shared = Arc::new(Shared {
            state: Mutex::new(State {
                project,
                frame: 0,
                size: (640, 360),
                run: None,
                looping: false,
                scrub: None,
                tap: None,
                wanted: 1,
                forget: false,
                quit: false,
            }),
            wake: Condvar::new(),
            shown: Mutex::new(None),
            levels: Default::default(),
            reading: Default::default(),
            stats: Default::default(),
            audio,
            device_clock: AtomicBool::new(false),
            engine,
            cache: Default::default(),
            room: AtomicU64::new(256 << 20),
            ahead: AtomicBool::new(false),
        });
        let s = shared.clone();
        std::thread::Builder::new().name("picture".into()).spawn(move || draw_loop(s, notify)).unwrap();
        let s = shared.clone();
        std::thread::Builder::new().name("sound".into()).spawn(move || sound_loop(s, mixer)).unwrap();
        Self { shared }
    }

    fn change(&self, f: impl FnOnce(&mut State)) {
        let mut s = self.shared.state.lock();
        f(&mut s);
        s.wanted += 1;
        self.shared.wake.notify_all();
    }

    pub fn set_project(&self, p: Arc<Project>) {
        self.change(|s| s.project = p);
    }

    /// Media on disk changed: decoded pictures are out of date.
    pub fn forget_media(&self) {
        self.change(|s| s.forget = true);
    }

    /// Memory for finished pictures, and whether to make them ahead while nothing happens.
    pub fn set_cache(&self, bytes: usize, ahead: bool) {
        self.shared.room.store(bytes as u64, Ordering::Relaxed);
        self.shared.ahead.store(ahead, Ordering::Relaxed);
    }

    /// Frames between `a` and `b` whose picture is ready, as ranges.
    pub fn ready(&self, a: i64, b: i64) -> Vec<(i64, i64)> {
        let (project, size) = {
            let s = self.shared.state.lock();
            (s.project.clone(), s.size)
        };
        let t = project.timeline();
        let cache = self.shared.cache.lock();
        let mut frames: Vec<i64> = cache
            .pictures
            .iter()
            .filter(|(k, _)| (k.1, k.2) == size && (a..b).contains(&k.0))
            .filter(|(k, p)| p.0 == print(&project, t, k.0))
            .map(|(k, _)| k.0)
            .collect();
        frames.sort_unstable();
        let mut out: Vec<(i64, i64)> = Vec::new();
        for f in frames {
            match out.last_mut() {
                Some(r) if r.1 == f => r.1 += 1,
                _ => out.push((f, f + 1)),
            }
        }
        out
    }

    pub fn set_size(&self, w: usize, h: usize) {
        if self.shared.state.lock().size != (w, h) {
            self.change(|s| s.size = (w, h));
        }
    }

    pub fn seek(&self, frame: i64) {
        self.pause();
        if self.shared.state.lock().frame != frame {
            self.change(|s| s.frame = frame.max(0));
        }
    }

    pub fn set_loop(&self, on: bool) {
        self.shared.state.lock().looping = on;
    }

    pub fn is_playing(&self) -> bool {
        self.shared.state.lock().run.is_some()
    }

    pub fn rate(&self) -> f64 {
        self.shared.state.lock().run.as_ref().map_or(0.0, |r| r.rate)
    }

    /// Plays inside `range`; from its last frame it starts over at the beginning.
    pub fn play(&self, rate: f64, range: Option<(i64, i64)>) {
        self.pause();
        let audio = &self.shared.audio;
        audio.clear();
        self.shared.device_clock.store(audio.is_working(), Ordering::Release);
        *self.shared.stats.lock() = (0, 0);
        self.change(|s| {
            let (a, b) = range.unwrap_or((0, s.project.timeline().duration()));
            if b <= a {
                return;
            }
            if rate > 0.0 && (s.frame >= b - 1 || s.frame < a) {
                s.frame = a;
            } else if rate < 0.0 && s.frame <= a {
                s.frame = b - 1;
            }
            s.run = Some(Run { from: s.frame as f64, rate, started: Instant::now(), range: (a, b) });
        });
    }

    pub fn pause(&self) {
        let mut s = self.shared.state.lock();
        if s.run.is_some() {
            s.frame = current(&self.shared, &s);
            s.run = None;
            s.wanted += 1;
            self.shared.audio.clear();
            *self.shared.levels.lock() = Levels::default();
            self.shared.wake.notify_all();
        }
    }

    /// The frame under the playhead now.
    pub fn frame(&self) -> i64 {
        current(&self.shared, &self.shared.state.lock())
    }

    pub fn with_shown<R>(&self, f: impl FnOnce(&Shown) -> R) -> Option<R> {
        self.shared.shown.lock().as_ref().map(f)
    }

    pub fn levels(&self) -> Levels {
        self.shared.levels.lock().clone()
    }

    pub fn set_tap(&self, id: Option<yc_core::Id>) {
        self.shared.state.lock().tap = id;
    }

    pub fn loudness(&self) -> Reading {
        *self.shared.reading.lock()
    }

    /// Plays a short moment of the sound under a frame, as when tape is moved by hand.
    pub fn scrub(&self, frame: i64) {
        let mut s = self.shared.state.lock();
        if s.run.is_none() && self.shared.audio.is_working() {
            s.scrub = Some(frame);
            self.shared.wake.notify_all();
        }
    }

    /// When the first frame of this run was heard, and that frame.
    pub fn began(&self) -> Option<(Instant, f64)> {
        let s = self.shared.state.lock();
        let r = s.run.as_ref()?;
        if !self.shared.device_clock.load(Ordering::Acquire) {
            return Some((r.started, r.from));
        }
        let at = self.shared.audio.position().filter(|p| *p > 0.05)?;
        Some((Instant::now().checked_sub(Duration::from_secs_f64(at / r.rate.abs()))?, r.from))
    }

    pub fn stats(&self) -> (u64, u64) {
        *self.shared.stats.lock()
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        self.pause();
        self.change(|s| s.quit = true);
    }
}

fn current(shared: &Shared, s: &State) -> i64 {
    match &s.run {
        None => s.frame,
        Some(r) => {
            let f = r.frame(shared, s.project.timeline().fps.as_f64()).floor() as i64;
            f.clamp(r.range.0, r.range.1 - 1)
        }
    }
}

fn draw_loop(shared: Arc<Shared>, notify: Notify) {
    let mut version = shared.engine.version.load(Ordering::Acquire);
    let mut renderer = Renderer::new(384 << 20, shared.engine.get());
    let (mut drawn, mut serial) = ((0u64, i64::MIN), 0);
    // While idle: the next frame to make ahead.
    let mut ahead = 0i64;
    let mut idle_since = Instant::now();
    loop {
        let (project, frame, size, playing, wanted, show) = {
            let mut s = shared.state.lock();
            loop {
                if s.quit {
                    return;
                }
                if std::mem::take(&mut s.forget) {
                    renderer.forget_media();
                    *shared.cache.lock() = Cache::default();
                }
                let now = shared.engine.version.load(Ordering::Acquire);
                if now != version {
                    version = now;
                    renderer = Renderer::new(384 << 20, shared.engine.get());
                    s.wanted += 1;
                }
                let playing = s.run.is_some();
                if playing && shared.device_clock.load(Ordering::Acquire) && !shared.audio.is_working() {
                    // The device went away: go on by the system clock from here.
                    let from = current(&shared, &s) as f64;
                    shared.device_clock.store(false, Ordering::Release);
                    let r = s.run.as_mut().unwrap();
                    (r.from, r.started) = (from, Instant::now());
                }
                if let Some(r) = &s.run {
                    let at = r.frame(&shared, s.project.timeline().fps.as_f64());
                    let over = if r.rate > 0.0 { at >= r.range.1 as f64 } else { at < r.range.0 as f64 };
                    if over {
                        let (range, rate) = (r.range, r.rate);
                        shared.audio.clear();
                        if s.looping {
                            let from = if rate > 0.0 { range.0 } else { range.1 - 1 } as f64;
                            s.run = Some(Run { from, rate, started: Instant::now(), range });
                        } else {
                            s.frame = if rate > 0.0 { range.1 - 1 } else { range.0 };
                            s.run = None;
                            s.wanted += 1;
                            *shared.levels.lock() = Levels::default();
                            notify();
                        }
                        shared.wake.notify_all();
                        continue;
                    }
                }
                let frame = current(&shared, &s);
                // While playing an edit shows with the next frame.
                if (playing && frame != drawn.1) || (!playing && drawn != (s.wanted, frame)) {
                    ahead = frame + 1;
                    idle_since = Instant::now();
                    break (s.project.clone(), frame, s.size, playing, s.wanted, true);
                }
                let calm = !playing && idle_since.elapsed() > Duration::from_millis(1200);
                if calm && shared.ahead.load(Ordering::Relaxed) && ahead < s.project.timeline().duration() {
                    let count = shared.room.load(Ordering::Relaxed) as i64 / (s.size.0 * s.size.1 * 4).max(1) as i64;
                    // Not further than the cache holds, or it would push out what it just made.
                    if ahead < frame + (count * 9 / 10) {
                        break (s.project.clone(), ahead, s.size, false, s.wanted, false);
                    }
                }
                let nap = Duration::from_millis(if playing { 2 } else { 400 });
                shared.wake.wait_for(&mut s, nap);
            }
        };
        let t = project.timeline();
        let room = shared.room.load(Ordering::Relaxed) as usize;
        let key = (frame, size.0, size.1);
        let p = print(&project, t, frame);
        let known = shared.cache.lock().get(key, &p);
        let image = known.unwrap_or_else(|| {
            let mut draw = || renderer.render(&project, t, frame, size.0, size.1);
            let Ok(i) = std::panic::catch_unwind(std::panic::AssertUnwindSafe(&mut draw)) else {
                // One frame that cannot be drawn must not end the pictures: it stays black.
                renderer = Renderer::new(384 << 20, shared.engine.get());
                return Arc::new(yc_render::Picture { w: size.0, h: size.1, data: [0, 0, 0, 255].repeat(size.0 * size.1) });
            };
            let i = Arc::new(i);
            shared.cache.lock().put(key, p, i.clone(), room);
            i
        });
        if !show {
            ahead += 1;
            // The line above the timeline grows along.
            if ahead % 12 == 0 || ahead >= t.duration() {
                notify();
            }
            continue;
        }
        if playing {
            let mut st = shared.stats.lock();
            st.0 += 1;
            if drawn.1 != i64::MIN && st.0 > 1 {
                st.1 += ((frame - drawn.1).unsigned_abs()).saturating_sub(1).min(100);
            }
        }
        drawn = (wanted, frame);
        serial += 1;
        *shared.shown.lock() = Some(Shown { image, frame, serial });
        notify();
    }
}

const BLOCK: usize = 1024;

fn sound_loop(shared: Arc<Shared>, mut mixer: Mixer) {
    let mut out = vec![0.0f32; BLOCK * 2];
    let mut raw = Vec::new();
    // Start of the run being fed, and samples made for it.
    let (mut run, mut made): (Option<Instant>, i64) = (None, 0);
    let mut meter = Loudness::default();
    loop {
        let (project, from, rate, range) = {
            let mut s = shared.state.lock();
            if s.quit {
                return;
            }
            mixer.tap = s.tap;
            let device = shared.device_clock.load(Ordering::Acquire);
            match &s.run {
                Some(r) if !device || shared.audio.queued() < shared.audio.wanted() => {
                    if run != Some(r.started) {
                        run = Some(r.started);
                        made = 0;
                    }
                    (s.project.clone(), r.from, r.rate, r.range)
                }
                None if s.scrub.is_some() => {
                    let (project, frame) = (s.project.clone(), s.scrub.take().unwrap());
                    drop(s);
                    scrub(&shared, &mut mixer, &project, frame);
                    continue;
                }
                other => {
                    let nap = if other.is_some() { 5 } else { 300 };
                    shared.wake.wait_for(&mut s, Duration::from_millis(nap));
                    continue;
                }
            }
        };
        let t = project.timeline();
        if made == 0 {
            meter = Loudness::default();
            // Sound that is still being read gets a moment. The device's clock starts with the
            // first sound, so the picture waits along.
            let patience = Instant::now() + Duration::from_millis(800);
            while !mixer.is_ready(&project, t, from as i64) && Instant::now() < patience {
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        // Backwards every block is a jump; warming up each time would take too long.
        mixer.warm = rate > 0.0;
        let base = (from * 48_000.0 / t.fps.as_f64()).round() as i64;
        let k = rate.abs();
        let n = (BLOCK as f64 * k) as usize;
        raw.resize(n * 2, 0.0);
        let done = (made as f64 * k) as i64;
        let start = if rate > 0.0 { base + done } else { base - done - n as i64 };
        let levels = mixer.mix(&project, t, start, &mut raw);
        // Nothing sounds past the end of the range, or the end of a loop would stutter.
        let (a, b) = (t.fps.frames_to_samples(range.0), t.fps.frames_to_samples(range.1));
        let outside = |s: i64| s < a || s >= b;
        for i in 0..BLOCK {
            let (x0, x1) = ((i as f64 * k) as usize, (((i + 1) as f64 * k) as usize).min(n));
            let count = (x1 - x0).max(1) as f32;
            for ch in 0..2 {
                let sum: f32 = (x0..x1)
                    .map(|x| if rate > 0.0 { x } else { n - 1 - x })
                    .filter(|x| !outside(start + *x as i64))
                    .map(|x| raw[x * 2 + ch])
                    .sum();
                out[i * 2 + ch] = sum / count;
            }
        }
        meter.push(&out);
        out.iter_mut().for_each(|v| *v = v.clamp(-1.0, 1.0));
        made += BLOCK as i64;
        let s = shared.state.lock();
        if s.run.as_ref().map(|r| r.started) == run {
            shared.audio.push(&out);
            *shared.levels.lock() = levels;
            // The integrated value looks at everything so far; a few times a second is enough.
            let whole = made / BLOCK as i64 % 8 == 1;
            let mut r = shared.reading.lock();
            let (integrated, range) = if whole { (meter.integrated(), meter.range()) } else { (r.integrated, r.range) };
            *r = Reading { momentary: meter.momentary(), short: meter.short_term(), integrated, range, peak: meter.true_peak() };
        }
        if !shared.device_clock.load(Ordering::Acquire) {
            // Nobody takes the sound: keep the meters moving at the right pace.
            shared.audio.clear();
            drop(s);
            std::thread::sleep(Duration::from_secs_f64(BLOCK as f64 / 48_000.0));
        }
    }
}

/// Plays 60 ms from a frame on, with soft ends.
fn scrub(shared: &Shared, mixer: &mut Mixer, project: &Arc<Project>, frame: i64) {
    const N: usize = 2880;
    const SOFT: usize = 240;
    if shared.audio.queued() > N {
        return;
    }
    let t = project.timeline();
    let mut buf = vec![0.0f32; N * 2];
    mixer.warm = false;
    mixer.mix(project, t, t.fps.frames_to_samples(frame), &mut buf);
    for i in 0..SOFT {
        let g = i as f32 / SOFT as f32;
        for ch in 0..2 {
            buf[i * 2 + ch] *= g;
            buf[(N - 1 - i) * 2 + ch] *= g;
        }
    }
    buf.iter_mut().for_each(|v| *v = v.clamp(-1.0, 1.0));
    let s = shared.state.lock();
    if s.run.is_none() {
        shared.audio.push(&buf);
    }
}
