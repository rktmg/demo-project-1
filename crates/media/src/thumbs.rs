// SPDX-License-Identifier: GPL-3.0-or-later
//! Small pictures for the media pool and the filmstrips, made one at a time in the background,
//! newest request first.

use crate::tools::{command, Tool};
use crate::video::Frame;
use parking_lot::{Condvar, Mutex};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use yc_core::{MediaItem, MediaKind};

pub const THUMB_HEIGHT: usize = 72;

type Key = (PathBuf, i64);

#[derive(Default)]
struct State {
    ready: HashMap<Key, Option<Arc<Frame>>>,
    queue: Vec<(Key, usize)>,
    busy: Option<Key>,
    paused: bool,
}

type Notify = Box<dyn Fn() + Send>;

#[derive(Clone)]
pub struct Thumbs {
    shared: Arc<(Mutex<State>, Condvar)>,
}

fn make(key: &Key, width: usize) -> Option<Arc<Frame>> {
    let mut c = command(Tool::Ffmpeg);
    c.args(["-v", "error", "-nostdin"]);
    if key.1 > 0 {
        c.arg("-ss").arg(format!("{:.3}", key.1 as f64 / 1e6));
    }
    let filter = format!("scale={width}:{THUMB_HEIGHT}:flags=area,format=rgba");
    c.arg("-i").arg(&key.0).args(["-map", "0:V:0", "-frames:v", "1", "-an", "-vf", &filter]);
    let out = c.args(["-f", "rawvideo", "-"]).output().ok()?;
    (out.stdout.len() == width * THUMB_HEIGHT * 4)
        .then(|| Arc::new(Frame { w: width, h: THUMB_HEIGHT, data: out.stdout }))
}

impl Thumbs {
    /// `notify` runs whenever a picture is ready.
    pub fn new(notify: Notify) -> Self {
        let shared: Arc<(Mutex<State>, Condvar)> = Default::default();
        let worker = Arc::downgrade(&shared);
        std::thread::spawn(move || loop {
            let Some(shared) = worker.upgrade() else { return };
            let job = {
                let mut s = shared.0.lock();
                if s.queue.is_empty() || s.paused {
                    shared.1.wait_for(&mut s, std::time::Duration::from_millis(300));
                }
                if s.paused { None } else { s.queue.pop() }
            };
            let Some((key, width)) = job else { continue };
            shared.0.lock().busy = Some(key.clone());
            let picture = make(&key, width);
            let mut s = shared.0.lock();
            s.busy = None;
            s.ready.insert(key, picture);
            drop(s);
            notify();
        });
        Self { shared }
    }

    /// Playback keeps the processor for itself.
    pub fn pause(&self, on: bool) {
        self.shared.0.lock().paused = on;
    }

    /// The picture at a time, or `None` until it is ready.
    pub fn get(&self, item: &MediaItem, us: i64) -> Option<Arc<Frame>> {
        if !item.has_video() {
            return None;
        }
        let us = if item.kind == MediaKind::Image { 0 } else { us.clamp(0, (item.duration_us - 200_000).max(0)) };
        let key = (item.path.clone(), us);
        let mut s = self.shared.0.lock();
        if let Some(p) = s.ready.get(&key) {
            return p.clone();
        }
        if s.busy.as_ref() != Some(&key) && !s.queue.iter().any(|q| q.0 == key) {
            let w = (THUMB_HEIGHT as f64 * item.width as f64 / item.height.max(1) as f64).round();
            s.queue.push((key, (w as usize).clamp(8, 400)));
            if s.queue.len() > 200 {
                s.queue.remove(0);
            }
            self.shared.1.notify_one();
        }
        None
    }
}
