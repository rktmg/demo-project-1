// SPDX-License-Identifier: GPL-3.0-or-later
//! Small pictures that show what the things of the library do. They are made by the same code
//! that makes the film, from a landscape drawn here, beside the window and only when they are
//! looked at.

use crate::app::LibraryItem;
use parking_lot::{Condvar, Mutex};
use std::collections::HashMap;
use std::sync::{Arc, Weak};
use yc_core::*;
use yc_render::{Engine, Image, Pic, Picture, Renderer};

const W: usize = 256;
const H: usize = 144;
/// Pictures of a thing that moves, shown while the pointer is on it.
pub const PHASES: usize = 16;

type Key = (LibraryItem, usize);

#[derive(Default)]
struct State {
    ready: HashMap<Key, Arc<Picture>>,
    queue: Vec<Key>,
    busy: Vec<Key>,
    paused: bool,
}

type Shared = (Mutex<State>, Condvar);

pub struct Previews {
    shared: Arc<Shared>,
    started: bool,
    notify: Arc<dyn Fn() + Send + Sync>,
}

/// Mountains at a time of the day: `t` moves the sun, `dusk` turns the morning into evening.
fn landscape(t: f32, dusk: bool) -> Image {
    let peaks = |x: f32, list: &[(f32, f32, f32)]| list.iter().map(|(at, top, wide)| top + (x - at).abs() * wide).fold(1.0f32, f32::min);
    let mix = |a: [f32; 3], b: [f32; 3], k: f32| [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * k.clamp(0.0, 1.0));
    let (high, low, glow) =
        if dusk { ([0.13, 0.10, 0.30], [0.95, 0.45, 0.35], [1.0, 0.75, 0.45]) } else { ([0.20, 0.45, 0.80], [0.78, 0.88, 0.96], [1.0, 0.96, 0.80]) };
    Image::from_fn(W, H, move |px, py| {
        let (x, y) = (px as f32 / H as f32, py as f32 / H as f32);
        let mut c = mix(high, low, y * 1.5);
        let sun = ((x - 0.35 - t * 0.9).powi(2) + (y - 0.24).powi(2)).sqrt();
        c = mix(c, glow, (1.0 - sun / 0.5).max(0.0).powi(2) * 0.7);
        c = mix(c, [1.0, 1.0, 0.94], ((0.085 - sun) * 70.0).clamp(0.0, 1.0));
        let soft = |d: f32| (d * H as f32 * 0.7 + 0.5).clamp(0.0, 1.0);
        let far = peaks(x, &[(0.25, 0.46, 0.55), (0.85, 0.38, 0.6), (1.45, 0.44, 0.5)]);
        c = mix(c, mix(low, high, 0.55), soft(y - far));
        // The near peaks carry snow on their lit side.
        for (at, top, wide) in [(0.58f32, 0.30f32, 1.05f32), (1.15, 0.36, 0.95)] {
            let edge = top + (x - at).abs() * wide;
            let ragged = ((x * 37.0).sin() * 0.03 + (x * 91.0).sin() * 0.015).abs();
            let snow = soft(top + 0.20 + ragged + (x - at).abs() * 0.35 - y);
            let lit = if x < at { 1.0 } else { 0.62 };
            let rock = mix([0.16, 0.20, 0.32], if dusk { [0.45, 0.22, 0.30] } else { [0.30, 0.38, 0.52] }, lit - 0.4);
            let white = mix([0.55, 0.62, 0.80], if dusk { [1.0, 0.78, 0.68] } else { [0.97, 0.98, 1.0] }, (lit - 0.62) / 0.38);
            c = mix(c, mix(rock, white, snow), soft(y - edge));
        }
        let hill = 0.80 + (x * 2.3 + 0.4).sin() * 0.05;
        let meadow = if dusk { [0.10, 0.13, 0.16] } else { [0.24, 0.42, 0.22] };
        c = mix(c, mix(meadow, meadow.map(|v| v * 0.55), (y - 0.8) * 5.0), soft(y - hill));
        [c[0], c[1], c[2], 1.0]
    })
}

/// A face-like shape before a green wall, for the keys.
fn before_green() -> Image {
    Image::from_fn(W, H, |x, y| {
        let (x, y) = ((x as f32 - W as f32 / 2.0) / H as f32, y as f32 / H as f32);
        let head = (x * x + (y - 0.42).powi(2)).sqrt() < 0.2;
        let body = (x / 0.42).powi(2) + ((y - 1.02) / 0.42).powi(2) < 1.0;
        match (head, body) {
            (true, _) => [0.86, 0.64, 0.50, 1.0],
            (_, true) => [0.25, 0.32, 0.55, 1.0],
            _ => [0.10, 0.78, 0.18, 1.0],
        }
    })
}

/// A chequered ground under what is see-through.
fn on_ground(img: &Image) -> Picture {
    let mut i = img.clone();
    i.map(|x, y, p| {
        let g = if (x / 12 + y / 12) % 2 == 0 { 0.16 } else { 0.23 };
        [p[0] + g * (1.0 - p[3]), p[1] + g * (1.0 - p[3]), p[2] + g * (1.0 - p[3]), 1.0]
    });
    i.to_picture()
}

fn effect(engine: &Engine, kind: EffectKind, phase: usize) -> Picture {
    let mut e = Effect::new(kind);
    let params = kind.params();
    // What is right for a large picture is hardly seen on a small one.
    if kind.group() == EffectGroup::Blur && kind != EffectKind::TiltShift {
        e.values[0].base = (params[0].default * 2.5).min(params[0].max);
    }
    let base = if kind.group() == EffectGroup::Key { before_green() } else { landscape(phase as f32 / PHASES as f32, false) };
    let frame = phase as i64 * 3;
    let mut other = |d: i64| Some(landscape((phase as f32 + d as f32 * 0.9) / PHASES as f32, false).into());
    let out = engine.effect(Pic::from(base), &e, frame, 24.0, &mut other);
    on_ground(&engine.cpu(&out))
}

/// A short film of a few clips, made as any film is.
fn film(r: &mut Renderer, clips: Vec<(usize, Clip)>, frame: i64) -> Picture {
    let mut p = Project::new("sample");
    let t = p.timeline_mut();
    for (track, c) in clips {
        while t.video.len() <= track {
            t.add_track(TrackKind::Video, None);
        }
        let _ = t.overwrite(vec![(TrackRef::video(track), c)]);
    }
    r.render(&p, p.timeline(), frame, W, H)
}

fn make(r: &mut Renderer, engine: &Arc<Engine>, (sample, phase): Key) -> Picture {
    let long = 48;
    let at = phase as i64 * long / PHASES as i64;
    match sample {
        LibraryItem::Look(i) => {
            let mut img = landscape(0.0, false);
            if let Some(p) = grade::looks().get(i).and_then(|l| yc_render::Program::of(&l.1, 0, W, H)) {
                p.apply(&mut img);
            }
            img.to_picture()
        }
        LibraryItem::Effect(k) => effect(engine, k, phase),
        LibraryItem::Transition(k) => {
            let out = engine.transition(k, (phase as f32 + 0.5) / PHASES as f32, landscape(0.0, false).into(), landscape(0.55, true).into());
            engine.cpu(&out).to_picture()
        }
        LibraryItem::Title(i) => {
            let mut t = Title::presets().into_iter().nth(i).map(|p| p.1).unwrap_or_default();
            if !matches!(t.motion, TitleMotion::Roll) {
                t.size *= 2.2;
            }
            t.motion_frames = t.motion_frames.min(30);
            film(r, vec![(0, Clip::new(ClipKind::Solid([38, 44, 58]), "", 0, long)), (1, Clip::new(ClipKind::Title(t), "", 0, long))], at)
        }
        LibraryItem::Generator(g) => film(r, vec![(0, Clip::new(ClipKind::Generator(Generator::new(g)), "", 0, long))], at),
        LibraryItem::Solid => film(r, vec![(0, Clip::new(ClipKind::Solid([40, 60, 110]), "", 0, long))], 0),
        _ => landscape(0.0, false).to_picture(),
    }
}

fn work(shared: Weak<Shared>, notify: Arc<dyn Fn() + Send + Sync>) {
    let engine = Arc::new(Engine::processor());
    let mut renderer = Renderer::new(8 << 20, engine.clone());
    while let Some(shared) = shared.upgrade() {
        let job = {
            let mut s = shared.0.lock();
            if s.queue.is_empty() || s.paused {
                shared.1.wait_for(&mut s, std::time::Duration::from_millis(300));
            }
            let job = if s.paused { None } else { s.queue.pop() };
            s.busy.extend(job);
            job
        };
        let Some(key) = job else { continue };
        let picture = Arc::new(make(&mut renderer, &engine, key));
        let mut s = shared.0.lock();
        s.busy.retain(|b| *b != key);
        s.ready.insert(key, picture);
        drop(s);
        notify();
    }
}

impl Previews {
    pub fn new(notify: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self { shared: Default::default(), started: false, notify }
    }

    /// Playback keeps the processor for itself.
    pub fn pause(&self, on: bool) {
        self.shared.0.lock().paused = on;
    }

    /// The picture of a phase, or `None` until it is ready.
    pub fn get(&mut self, sample: LibraryItem, phase: usize) -> Option<Arc<Picture>> {
        if !std::mem::replace(&mut self.started, true) {
            let (w, n) = (Arc::downgrade(&self.shared), self.notify.clone());
            std::thread::spawn(move || work(w, n));
        }
        let key = (sample, phase);
        let mut s = self.shared.0.lock();
        if let Some(p) = s.ready.get(&key) {
            return Some(p.clone());
        }
        if !s.busy.contains(&key) && !s.queue.contains(&key) {
            s.queue.push(key);
            if s.queue.len() > 120 {
                s.queue.remove(0);
            }
            self.shared.1.notify_one();
        }
        None
    }

    /// Whether a thing looks different from moment to moment.
    pub fn moves(sample: LibraryItem) -> bool {
        match sample {
            LibraryItem::Look(_) => false,
            LibraryItem::Transition(k) => !k.is_audio(),
            LibraryItem::Title(i) => Title::presets().get(i).is_some_and(|t| t.1.motion != TitleMotion::None),
            LibraryItem::Effect(k) => {
                use EffectKind::*;
                k.group() == EffectGroup::Time || matches!(k, FilmGrain | Vhs | Glitch | FilmDamage | Wave | Ripple | CameraShake)
            }
            _ => false,
        }
    }

    /// The moment that says most when nothing moves.
    pub fn rest(sample: LibraryItem) -> usize {
        match sample {
            LibraryItem::Title(i) if Title::presets().get(i).is_some_and(|t| t.1.motion == TitleMotion::Roll) => PHASES / 2,
            LibraryItem::Title(_) => PHASES - 3,
            LibraryItem::Transition(TransitionKind::DipToBlack | TransitionKind::DipToWhite) => PHASES / 4,
            LibraryItem::Transition(_) => PHASES / 2 - 1,
            _ => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_thing_has_a_picture_of_its_own() {
        let engine = Arc::new(Engine::processor());
        let mut r = Renderer::new(8 << 20, engine.clone());
        let plain = landscape(0.0, false).to_picture();
        for k in EffectKind::ALL {
            let p = make(&mut r, &engine, (LibraryItem::Effect(*k), 5));
            assert_eq!((p.w, p.h), (W, H), "{k:?}");
        }
        for k in TransitionKind::VIDEO {
            let p = make(&mut r, &engine, (LibraryItem::Transition(*k), 7));
            assert_ne!(p.data, plain.data, "{k:?}");
        }
        let t = make(&mut r, &engine, (LibraryItem::Title(0), 10));
        assert!(t.data.chunks_exact(4).any(|p| p[0] > 200), "the text is there");
        for i in 0..grade::looks().len() {
            assert_ne!(make(&mut r, &engine, (LibraryItem::Look(i), 0)).data, plain.data);
        }
    }
}
