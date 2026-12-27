// SPDX-License-Identifier: GPL-3.0-or-later
//! Sound as 48 kHz stereo 16-bit PCM in a cache file. The mixer reads any sample at any time;
//! the file fills in the background and is kept for the next session.

use crate::tools::{cache_dir, command, Tool};
use parking_lot::{Mutex, RwLock};
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::fs::File;
use std::hash::{Hash, Hasher};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime};
use yc_core::MediaItem;

/// Samples per waveform value.
pub const PEAK_SAMPLES: usize = 480;
const FRAME: usize = 4; // two 16-bit channels
const CACHE_LIMIT: u64 = 8 << 30;

pub struct Pcm {
    file: Mutex<Option<File>>,
    /// Samples ready to read.
    ready: AtomicI64,
    done: AtomicBool,
    failed: AtomicBool,
    /// Lowest and highest value of each stretch of `PEAK_SAMPLES`, both channels together.
    peaks: RwLock<Vec<(i8, i8)>>,
}

#[cfg(unix)]
fn read_at(f: &File, buf: &mut [u8], at: u64) -> std::io::Result<usize> {
    std::os::unix::fs::FileExt::read_at(f, buf, at)
}
#[cfg(windows)]
fn read_at(f: &File, buf: &mut [u8], at: u64) -> std::io::Result<usize> {
    std::os::windows::fs::FileExt::seek_read(f, buf, at)
}

impl Pcm {
    pub fn is_done(&self) -> bool {
        self.done.load(Ordering::Acquire)
    }

    pub fn has_failed(&self) -> bool {
        self.failed.load(Ordering::Acquire)
    }

    /// Whether everything before a sample is there to read.
    pub fn has(&self, sample: i64) -> bool {
        self.is_done() || self.ready.load(Ordering::Acquire) >= sample
    }

    pub fn wait(&self) {
        while !self.is_done() {
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Reads interleaved stereo starting at a sample; everything outside the sound is silence.
    pub fn read(&self, start: i64, out: &mut [f32]) {
        out.fill(0.0);
        let count = (out.len() / 2) as i64;
        let from = start.max(0);
        let to = (start + count).min(self.ready.load(Ordering::Acquire));
        if from >= to {
            return;
        }
        let mut bytes = vec![0u8; (to - from) as usize * FRAME];
        let guard = self.file.lock();
        let Some(f) = guard.as_ref() else { return };
        let mut got = 0;
        while got < bytes.len() {
            match read_at(f, &mut bytes[got..], from as u64 * FRAME as u64 + got as u64) {
                Ok(n) if n > 0 => got += n,
                _ => break,
            }
        }
        let offset = (from - start) as usize * 2;
        for (o, b) in out[offset..].iter_mut().zip(bytes[..got].chunks_exact(2)) {
            *o = i16::from_le_bytes([b[0], b[1]]) as f32 / 32768.0;
        }
    }

    /// Loudness of each stretch of `PEAK_SAMPLES`, 0..1.
    pub fn envelope(&self) -> Vec<f32> {
        self.peaks.read().iter().map(|p| (p.1 as f32 - p.0 as f32) / 254.0).collect()
    }

    /// Length in samples, as far as it is read.
    pub fn len(&self) -> i64 {
        self.ready.load(Ordering::Acquire)
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Loudest range between two times, -1..1.
    pub fn peak(&self, from_us: i64, to_us: i64) -> (f32, f32) {
        let index = |us: i64| (us.max(0) * 48 / 1000) as usize / PEAK_SAMPLES;
        let peaks = self.peaks.read();
        let a = index(from_us).min(peaks.len());
        let b = (index(to_us) + 1).clamp(a, peaks.len());
        let m = peaks[a..b].iter().fold((0i8, 0i8), |m, p| (m.0.min(p.0), m.1.max(p.1)));
        (m.0 as f32 / 127.0, m.1 as f32 / 127.0)
    }
}

/// Collects waveform values from PCM bytes that arrive in pieces of any size.
#[derive(Default)]
struct PeakMeter {
    low: i16,
    high: i16,
    count: usize,
}

impl PeakMeter {
    fn feed(&mut self, bytes: &[u8], out: &mut Vec<(i8, i8)>) {
        for s in bytes.chunks_exact(2) {
            let v = i16::from_le_bytes([s[0], s[1]]);
            self.low = self.low.min(v);
            self.high = self.high.max(v);
            self.count += 1;
            if self.count == PEAK_SAMPLES * 2 {
                self.flush(out);
            }
        }
    }
    fn flush(&mut self, out: &mut Vec<(i8, i8)>) {
        if self.count > 0 {
            out.push(((self.low / 258) as i8, (self.high / 258) as i8));
        }
        *self = Self::default();
    }
}

fn cache_file(path: &Path, mono: bool) -> PathBuf {
    let mut h = DefaultHasher::new();
    // The number is the version of the conversion below.
    (1, mono).hash(&mut h);
    path.hash(&mut h);
    if let Ok(m) = path.metadata() {
        m.len().hash(&mut h);
        m.modified().ok().hash(&mut h);
    }
    cache_dir().join("sound").join(format!("{:016x}.pcm", h.finish()))
}

fn fill(pcm: &Pcm, source: &Path, mono: bool) -> std::io::Result<()> {
    let target = cache_file(source, mono);
    std::fs::create_dir_all(target.parent().unwrap())?;
    let mut meter = PeakMeter::default();
    let mut buf = vec![0u8; 1 << 18];
    let mut held = 0; // bytes of an unfinished sample at the start of buf
    let mut total = 0i64;
    let mut take = |data: &[u8]| {
        meter.feed(data, &mut pcm.peaks.write());
        total += (data.len() / FRAME) as i64;
        pcm.ready.store(total, Ordering::Release);
    };
    if let Ok(mut f) = File::open(&target) {
        *pcm.file.lock() = Some(f.try_clone()?);
        // Two handles share one position, so the reader works by offset and this loop by read().
        loop {
            let n = f.read(&mut buf[held..])?;
            if n == 0 {
                break;
            }
            let whole = (held + n) / FRAME * FRAME;
            take(&buf[..whole]);
            buf.copy_within(whole..held + n, 0);
            held = held + n - whole;
        }
        meter.flush(&mut pcm.peaks.write());
        // Marks the file as recently used for the cache limit.
        let _ = File::options().append(true).open(&target).and_then(|f| f.set_modified(SystemTime::now()));
        return Ok(());
    }
    // Every decoder writes its own file: two of them may work on the same sound at once.
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let part = target.with_extension(format!("part{}-{}", std::process::id(), NEXT.fetch_add(1, Ordering::Relaxed)));
    let mut out = File::create(&part)?;
    *pcm.file.lock() = Some(File::open(&part)?);
    // Sound that starts late gets silence in front, so it stays in sync with the picture. Mono
    // goes to both sides at full level; ffmpeg's own upmix would make it 3 dB quieter.
    let filter = format!(
        "aresample=48000:async=1:first_pts=0{}",
        if mono { ",pan=stereo|c0=c0|c1=c0" } else { "" }
    );
    let mut child = command(Tool::Ffmpeg)
        .args(["-v", "error", "-nostdin", "-i"])
        .arg(source)
        .args(["-map", "0:a:0", "-vn", "-sn", "-dn"])
        .args(["-af", &filter, "-ac", "2", "-f", "s16le", "-"])
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let mut pipe = child.stdout.take().unwrap();
    let result = loop {
        let n = match pipe.read(&mut buf[held..]) {
            Ok(0) => break Ok(()),
            Ok(n) => n,
            Err(e) => break Err(e),
        };
        let whole = (held + n) / FRAME * FRAME;
        if let Err(e) = out.write_all(&buf[..whole]) {
            break Err(e);
        }
        take(&buf[..whole]);
        buf.copy_within(whole..held + n, 0);
        held = held + n - whole;
    };
    drop(pipe);
    let _ = child.kill();
    let status = child.wait()?;
    meter.flush(&mut pcm.peaks.write());
    if result.is_ok() && (status.success() || total > 0) {
        drop(out);
        // Windows cannot rename a file that is open: close, rename, open again.
        let mut open = pcm.file.lock();
        *open = None;
        match std::fs::rename(&part, &target) {
            Ok(()) => *open = Some(File::open(&target)?),
            // Another decoder was quicker, and its file is in use: ours stays where it is.
            Err(_) => *open = Some(File::open(&part)?),
        }
    } else {
        let _ = std::fs::remove_file(&part);
    }
    if total == 0 {
        return Err(std::io::Error::other("no sound"));
    }
    result
}

/// All sounds in use, shared by every mixer.
#[derive(Clone, Default)]
pub struct PcmStore(Arc<Mutex<HashMap<PathBuf, Arc<Pcm>>>>);

impl PcmStore {
    pub fn new() -> Self {
        std::thread::spawn(trim_cache);
        Self::default()
    }

    /// The sound of a file; decoding starts at the first call.
    pub fn open(&self, item: &MediaItem) -> Arc<Pcm> {
        let path = item.path.as_path();
        let mut map = self.0.lock();
        if let Some(p) = map.get(path) {
            return p.clone();
        }
        let pcm = Arc::new(Pcm {
            file: Mutex::new(None),
            ready: AtomicI64::new(0),
            done: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            peaks: RwLock::new(Vec::new()),
        });
        map.insert(path.to_path_buf(), pcm.clone());
        let (worker, source, mono) = (pcm.clone(), path.to_path_buf(), item.channels == 1);
        std::thread::spawn(move || {
            if fill(&worker, &source, mono).is_err() {
                worker.failed.store(true, Ordering::Release);
            }
            worker.done.store(true, Ordering::Release);
        });
        pcm
    }

    pub fn forget(&self, path: &Path) {
        self.0.lock().remove(path);
    }
}

/// Deletes the sounds that were not used for the longest time beyond the limit, and what a
/// crashed session left behind.
fn trim_cache() {
    let Ok(dir) = std::fs::read_dir(cache_dir().join("sound")) else { return };
    let old = Duration::from_secs(24 * 3600);
    let mut files: Vec<(SystemTime, u64, PathBuf)> = Vec::new();
    for e in dir.flatten() {
        let Ok(m) = e.metadata() else { continue };
        let time = m.modified().unwrap_or(SystemTime::UNIX_EPOCH);
        if e.path().extension().is_some_and(|x| x == "pcm") {
            files.push((time, m.len(), e.path()));
        } else if time.elapsed().is_ok_and(|a| a > old) {
            let _ = std::fs::remove_file(e.path());
        }
    }
    files.sort();
    let mut total: u64 = files.iter().map(|f| f.1).sum();
    for (time, len, path) in files {
        if total <= CACHE_LIMIT || time.elapsed().is_ok_and(|a| a < old) {
            break;
        }
        if std::fs::remove_file(path).is_ok() {
            total -= len;
        }
    }
}
