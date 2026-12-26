// SPDX-License-Identifier: GPL-3.0-or-later
//! Frame-exact picture decoding. A pool keeps a few running decoders and recently shown frames;
//! playing on reads the next frame of a decoder, jumping elsewhere starts a new one.

use crate::tools::{command, decoding, Tool};
use std::collections::HashMap;
use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Stdio};
use std::sync::mpsc::{sync_channel, Receiver};
use std::sync::Arc;
use yc_core::{MediaItem, MediaKind};

/// Straight (not premultiplied) RGBA, 8 bits per channel or, when `deep`, 16 (little endian).
pub struct Frame {
    pub w: usize,
    pub h: usize,
    pub deep: bool,
    pub data: Vec<u8>,
}

#[derive(Clone, PartialEq, Eq, Hash)]
struct Source {
    path: PathBuf,
    w: usize,
    h: usize,
}

struct Decoder {
    source: Source,
    child: Child,
    /// Filled by a thread that stays a few frames ahead.
    out: Receiver<Arc<Frame>>,
    /// Source frame the next read returns.
    next: i64,
    used: u64,
}

impl Drop for Decoder {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Decoder {
    fn start(item: &MediaItem, source: Source, from: i64) -> Option<Self> {
        let mut c = command(Tool::Ffmpeg);
        c.args(["-v", "error", "-nostdin"]);
        // Starting the graphics card's decoder takes a moment, so small pictures go without.
        if decoding().hardware && item.kind == MediaKind::Video && item.width * item.height > 1920 * 1200 {
            c.args(["-hwaccel", "auto"]);
        }
        let deep = item.depth > 8;
        let mut filter = String::new();
        if item.kind == MediaKind::Video {
            if from > 0 {
                // A quarter frame early: rounding of timestamps can then never skip the frame.
                let t = (from as f64 - 0.25) / item.fps.as_f64();
                c.arg("-ss").arg(format!("{t:.6}"));
            }
            filter = format!("fps={}/{}:start_time=0,", item.fps.num, item.fps.den);
        }
        let matrix = match (item.bt601, item.space) {
            (true, _) => "bt601",
            (_, 3 | 4) => "bt2020",
            _ => "bt709",
        };
        let format = if deep { "rgba64le" } else { "rgba" };
        filter += &format!(
            "scale={}:{}:flags=bicubic+accurate_rnd+full_chroma_int:in_color_matrix={matrix},format={format}",
            source.w, source.h
        );
        c.arg("-i").arg(&source.path).args(["-map", "0:V:0", "-an", "-sn", "-dn", "-vf", &filter]);
        if item.kind == MediaKind::Image {
            c.args(["-frames:v", "1"]);
        }
        c.args(["-f", "rawvideo", "-"]).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = c.spawn().ok()?;
        let mut pipe = child.stdout.take()?;
        let (w, h) = (source.w, source.h);
        let (tx, out) = sync_channel(READY_FRAMES);
        std::thread::spawn(move || loop {
            let mut data = vec![0u8; w * h * if deep { 8 } else { 4 }];
            if pipe.read_exact(&mut data).is_err() || tx.send(Arc::new(Frame { w, h, deep, data })).is_err() {
                break;
            }
        });
        Some(Self { source, child, out, next: from, used: 0 })
    }

    fn read(&mut self) -> Option<Arc<Frame>> {
        let frame = self.out.recv().ok()?;
        self.next += 1;
        Some(frame)
    }
}

struct Cached {
    frame: Arc<Frame>,
    used: u64,
}

pub struct FramePool {
    decoders: Vec<Decoder>,
    max_decoders: usize,
    cache: HashMap<(Source, i64), Cached>,
    bytes: usize,
    max_bytes: usize,
    clock: u64,
    /// Number of frames a file really has, once its end was seen.
    ends: HashMap<PathBuf, i64>,
    last: HashMap<PathBuf, i64>,
    /// Small copies may stand in.
    pub proxies: bool,
}

/// Source times are sums of values rounded to microseconds; a time this close before a frame
/// means that frame.
const ROUNDING_US: i64 = 50;
/// Frames a running decoder keeps ready.
const READY_FRAMES: usize = 4;
/// Reading on this many frames is cheaper than starting a decoder.
const READ_AHEAD: i64 = 40;
/// Frames decoded before the one asked for when going backwards.
const BACK_RUN: i64 = 11;

impl FramePool {
    pub fn new(max_decoders: usize, max_bytes: usize) -> Self {
        Self {
            decoders: Vec::new(),
            max_decoders,
            cache: HashMap::new(),
            bytes: 0,
            max_bytes,
            clock: 0,
            ends: HashMap::new(),
            last: HashMap::new(),
            proxies: true,
        }
    }

    /// The picture on screen at `source_us`, scaled to `w` x `h`. `None` when the file cannot be
    /// read.
    pub fn get(&mut self, item: &MediaItem, source_us: i64, w: usize, h: usize) -> Option<Arc<Frame>> {
        let index = match item.kind {
            MediaKind::Image => 0,
            _ => item.fps.us_to_frames(source_us + ROUNDING_US).max(0),
        };
        let proxy = item.proxy.as_ref().filter(|p| self.proxies && decoding().proxies && p.exists());
        let path = proxy.unwrap_or(&item.path).clone();
        let source = Source { path, w: w.max(1), h: h.max(1) };
        let end = self.ends.get(&item.path).copied().unwrap_or(i64::MAX);
        let index = index.min(end - 1);
        let before = self.last.insert(item.path.clone(), index);
        self.clock += 1;
        if let Some(c) = self.cache.get_mut(&(source.clone(), index)) {
            c.used = self.clock;
            return Some(c.frame.clone());
        }
        let backwards = before.is_some_and(|b| index < b && b - index <= BACK_RUN);
        let ready = self
            .decoders
            .iter()
            .enumerate()
            .filter(|(_, d)| d.source == source && d.next <= index && index - d.next <= READ_AHEAD)
            .max_by_key(|(_, d)| d.next)
            .map(|(i, _)| i);
        let slot = match ready {
            Some(i) => i,
            None => {
                let from = if backwards { (index - BACK_RUN).max(0) } else { index };
                if self.decoders.len() >= self.max_decoders {
                    let old = (0..self.decoders.len()).min_by_key(|i| self.decoders[*i].used)?;
                    self.decoders.swap_remove(old);
                }
                self.decoders.push(Decoder::start(item, source.clone(), from)?);
                self.decoders.len() - 1
            }
        };
        self.decoders[slot].used = self.clock;
        let mut shown = None;
        while self.decoders[slot].next <= index {
            let at = self.decoders[slot].next;
            match self.decoders[slot].read() {
                Some(f) => {
                    self.store(source.clone(), at, f.clone());
                    shown = Some(f);
                }
                None => {
                    self.decoders.swap_remove(slot);
                    if at > 0 && shown.is_none() && at + 200 > index {
                        // Started past the end: go back until there is a frame.
                        return self.last_frame(item, source, at);
                    }
                    if at > 0 {
                        self.ends.insert(item.path.clone(), at);
                    }
                    break;
                }
            }
        }
        shown
    }

    fn last_frame(&mut self, item: &MediaItem, source: Source, end: i64) -> Option<Arc<Frame>> {
        let mut step = 12;
        loop {
            let from = (end - step).max(0);
            let mut d = Decoder::start(item, source.clone(), from)?;
            let mut last = None;
            while d.next < end {
                let at = d.next;
                match d.read() {
                    Some(f) => last = Some((at, f)),
                    None => break,
                }
            }
            if let Some((at, f)) = last {
                self.ends.insert(item.path.clone(), at + 1);
                self.store(source, at, f.clone());
                return Some(f);
            }
            if from == 0 {
                break;
            }
            step *= 4;
        }
        None
    }

    fn store(&mut self, source: Source, index: i64, frame: Arc<Frame>) {
        let size = frame.data.len();
        while self.bytes + size > self.max_bytes && !self.cache.is_empty() {
            let old = self.cache.iter().min_by_key(|(_, c)| c.used).map(|(k, _)| k.clone()).unwrap();
            self.bytes -= self.cache.remove(&old).unwrap().frame.data.len();
        }
        let new = Cached { frame, used: self.clock };
        self.bytes += size;
        if let Some(old) = self.cache.insert((source, index), new) {
            self.bytes -= old.frame.data.len();
        }
    }

    /// Forgets a file that changed on disk or was relinked.
    pub fn forget_all(&mut self) {
        self.decoders.clear();
        self.cache.clear();
        self.bytes = 0;
        self.ends.clear();
    }
}
