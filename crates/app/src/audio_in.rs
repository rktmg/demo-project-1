// SPDX-License-Identifier: GPL-3.0-or-later
//! Recording from a microphone into a WAV file. The time the first sample was taken is kept, so
//! the recording can be laid under the picture it was spoken to.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use parking_lot::Mutex;
use std::io::{BufWriter, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
const HOSTS: [cpal::HostId; 2] = [cpal::HostId::Alsa, cpal::HostId::PulseAudio];

fn hosts() -> Vec<cpal::Host> {
    #[cfg(target_os = "linux")]
    return HOSTS.iter().filter_map(|h| cpal::host_from_id(*h).ok()).collect();
    #[cfg(not(target_os = "linux"))]
    vec![cpal::default_host()]
}

fn name_of(d: &cpal::Device) -> String {
    d.description().map(|n| n.name().to_string()).unwrap_or_default()
}

/// Names of the inputs of this computer.
pub fn microphones() -> Vec<String> {
    let mut v: Vec<String> = hosts().iter().filter_map(|h| h.input_devices().ok()).flatten().map(|d| name_of(&d)).filter(|n| !n.is_empty()).collect();
    v.sort();
    v.dedup();
    v
}

/// What the device hands over.
struct Heard {
    first: Mutex<Option<Instant>>,
    peak: AtomicU32,
    failed: AtomicBool,
}

pub struct Recorder {
    heard: Arc<Heard>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<Result<u64, String>>>,
    pub file: PathBuf,
}

/// A finished recording.
pub struct Take {
    pub file: PathBuf,
    /// When its first sample was taken.
    pub first: Instant,
    pub seconds: f64,
}

impl Recorder {
    /// Opens the input with that name, or the system's own, and writes what it hears.
    pub fn start(name: &str, file: &Path) -> Result<Self, String> {
        let heard = Arc::new(Heard { first: Mutex::new(None), peak: AtomicU32::new(0), failed: AtomicBool::new(false) });
        let stop = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = channel::<Result<(), String>>();
        let (name, h, end, path) = (name.to_string(), heard.clone(), stop.clone(), file.to_path_buf());
        // The stream has to live on the thread that opened it.
        let thread = std::thread::spawn(move || {
            let (tx, rx) = channel::<Vec<f32>>();
            let (stream, rate, channels) = match open(&name, &h, tx) {
                Ok(s) => s,
                Err(e) => {
                    let _ = ready_tx.send(Err(e.clone()));
                    return Err(e);
                }
            };
            let out = Wav::create(&path, rate, channels);
            let _ = ready_tx.send(out.as_ref().map(|_| ()).map_err(|e| e.to_string()));
            let mut out = out.map_err(|e| e.to_string())?;
            let r = write(&mut out, &rx, &end, &h);
            drop(stream);
            // What was still on its way.
            while let Ok(v) = rx.try_recv() {
                out.put(&v).map_err(|e| e.to_string())?;
            }
            r.map_err(|e| e.to_string())?;
            out.finish().map_err(|e| e.to_string())
        });
        ready_rx.recv_timeout(Duration::from_secs(5)).map_err(|_| "The microphone does not answer".to_string())??;
        Ok(Self { heard, stop, thread: Some(thread), file: file.to_path_buf() })
    }

    /// Highest sample since the last call.
    pub fn level(&self) -> f32 {
        f32::from_bits(self.heard.peak.swap(0, Ordering::AcqRel))
    }

    pub fn has_failed(&self) -> bool {
        self.heard.failed.load(Ordering::Acquire)
    }

    pub fn stop(mut self) -> Result<Take, String> {
        self.stop.store(true, Ordering::Release);
        let r = self.thread.take().unwrap().join().map_err(|_| "Recording failed".to_string())?;
        let samples = r?;
        let first = self.heard.first.lock().ok_or("Nothing came from the microphone")?;
        let seconds = samples as f64 / 1e6;
        Ok(Take { file: self.file.clone(), first, seconds })
    }
}

impl Drop for Recorder {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

fn write(out: &mut Wav, rx: &Receiver<Vec<f32>>, stop: &AtomicBool, h: &Heard) -> std::io::Result<()> {
    while !stop.load(Ordering::Acquire) && !h.failed.load(Ordering::Acquire) {
        if let Ok(v) = rx.recv_timeout(Duration::from_millis(50)) {
            out.put(&v)?;
        }
    }
    Ok(())
}

fn open(name: &str, h: &Arc<Heard>, tx: Sender<Vec<f32>>) -> Result<(cpal::Stream, u32, u16), String> {
    let mut last = "There is no microphone".to_string();
    for host in hosts() {
        let named = host.input_devices().ok().and_then(|mut d| d.find(|d| !name.is_empty() && name_of(d) == name));
        let Some(device) = named.or_else(|| host.default_input_device()) else { continue };
        let config = match device.default_input_config() {
            Ok(c) => c,
            Err(e) => {
                last = e.to_string();
                continue;
            }
        };
        let (rate, channels) = (config.sample_rate(), config.channels());
        let c = cpal::StreamConfig { channels, sample_rate: rate, buffer_size: cpal::BufferSize::Default };
        let (a, b, tx) = (h.clone(), h.clone(), tx.clone());
        let stream = device.build_input_stream::<f32, _, _>(
            c,
            move |data: &[f32], info| {
                let mut first = a.first.lock();
                if first.is_none() {
                    // The samples were taken a little before they arrive here.
                    let t = info.timestamp();
                    let late = t.callback.duration_since(t.capture);
                    let late = late.max(Duration::from_secs_f64((data.len() / channels as usize) as f64 / rate as f64));
                    *first = Instant::now().checked_sub(late.min(Duration::from_millis(500)));
                }
                drop(first);
                let peak = data.iter().fold(0.0f32, |m, v| m.max(v.abs()));
                let old = f32::from_bits(a.peak.load(Ordering::Acquire));
                a.peak.store(old.max(peak).to_bits(), Ordering::Release);
                let _ = tx.send(data.to_vec());
            },
            move |e| {
                if !matches!(e.kind(), cpal::ErrorKind::Xrun) {
                    b.failed.store(true, Ordering::Release);
                }
            },
            None,
        );
        match stream.map_err(|e| e.to_string()).and_then(|s| s.play().map(|_| s).map_err(|e| e.to_string())) {
            Ok(s) => return Ok((s, rate, channels)),
            Err(e) => last = e,
        }
    }
    Err(last)
}

/// 24-bit WAV, mono or stereo. The header is brought up to date every second, so a crash
/// loses nothing.
struct Wav {
    f: BufWriter<std::fs::File>,
    rate: u32,
    input: usize,
    channels: usize,
    samples: u64,
    marked: u64,
}

impl Wav {
    fn create(path: &Path, rate: u32, input: u16) -> std::io::Result<Self> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let f = BufWriter::new(std::fs::File::create(path)?);
        let mut w = Self { f, rate, input: input as usize, channels: (input as usize).min(2), samples: 0, marked: 0 };
        w.header()?;
        Ok(w)
    }

    fn header(&mut self) -> std::io::Result<()> {
        let block = self.channels as u32 * 3;
        let data = (self.samples * block as u64).min(u32::MAX as u64 - 64) as u32;
        let mut b = Vec::with_capacity(44);
        b.extend(b"RIFF");
        b.extend((36 + data).to_le_bytes());
        b.extend(b"WAVEfmt ");
        b.extend(16u32.to_le_bytes());
        b.extend(1u16.to_le_bytes());
        b.extend((self.channels as u16).to_le_bytes());
        b.extend(self.rate.to_le_bytes());
        b.extend((self.rate * block).to_le_bytes());
        b.extend((block as u16).to_le_bytes());
        b.extend(24u16.to_le_bytes());
        b.extend(b"data");
        b.extend(data.to_le_bytes());
        self.f.seek(SeekFrom::Start(0))?;
        self.f.write_all(&b)?;
        self.f.seek(SeekFrom::End(0))?;
        self.f.flush()
    }

    fn put(&mut self, data: &[f32]) -> std::io::Result<()> {
        for s in data.chunks_exact(self.input) {
            for v in &s[..self.channels] {
                let v = (v.clamp(-1.0, 1.0) * 8_388_607.0).round() as i32;
                self.f.write_all(&v.to_le_bytes()[..3])?;
            }
            self.samples += 1;
        }
        if self.samples - self.marked > self.rate as u64 {
            self.marked = self.samples;
            self.header()?;
        }
        Ok(())
    }

    /// Returns the length in microseconds.
    fn finish(mut self) -> std::io::Result<u64> {
        self.header()?;
        Ok(self.samples * 1_000_000 / self.rate as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recordings_are_files_others_can_read() {
        let f = std::env::temp_dir().join(format!("yc-rec-{}.wav", std::process::id()));
        let mut w = Wav::create(&f, 44_100, 4).unwrap();
        for _ in 0..100 {
            w.put(&[0.5, -0.25, 1.0, 1.0].repeat(882)).unwrap();
        }
        assert_eq!(w.finish().unwrap(), 2_000_000);
        let m = yc_media::probe(&f).unwrap();
        assert_eq!((m.channels, m.sample_rate, m.duration_us), (2, 44_100, 2_000_000));
        let p = yc_media::PcmStore::new().open(&m);
        p.wait();
        let mut s = [0.0; 200];
        p.read(48_000, &mut s);
        assert!((s[100] - 0.5).abs() < 0.001 && (s[101] + 0.25).abs() < 0.001);
        std::fs::remove_file(f).unwrap();
    }
}
