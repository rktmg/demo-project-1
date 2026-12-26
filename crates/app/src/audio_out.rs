// SPDX-License-Identifier: GPL-3.0-or-later
//! The sound device. Players put 48 kHz stereo into a queue; the device takes it out and tells
//! how far it is, which makes it the clock of playback.

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use parking_lot::Mutex;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[derive(Default)]
struct Queue {
    samples: VecDeque<[f32; 2]>,
    clock: Clock,
    /// Samples asked for since the stream was opened, and the most in one call.
    asked: u64,
    largest: usize,
    /// Position between two samples when the device runs at another rate.
    phase: f64,
}

/// How far the sound is. Devices fetch it in bursts, so counting what they took jumps about.
/// This is the system's clock from the first burst on, corrected slowly by the count: the two
/// drift apart over a long play, and the picture has to stay with the sound.
#[derive(Default)]
struct Clock {
    start: Option<Instant>,
    /// Seconds between a sample being fetched and heard.
    latency: f64,
    taken: u64,
    /// Smallest lead of the count over the clock: in this stretch, and in the first one.
    low: f64,
    low_since: f64,
    first_low: Option<f64>,
    /// Correction in use, where it is going, and when it was last moved.
    shift: f64,
    target: f64,
    moved: f64,
}

/// Length of the stretches the lead is compared over, and the speed of a correction.
const STRETCH: f64 = 4.0;
const SLEW: f64 = 0.04;

impl Clock {
    fn take(&mut self, now: Instant, samples: u64, latency: f64) {
        let Some(start) = self.start else {
            self.start = Some(now);
            self.latency = latency.clamp(0.0, 0.5);
            self.taken = samples;
            self.low = f64::MAX;
            return;
        };
        let t = now.duration_since(start).as_secs_f64();
        // Everything fetched before this call must have been played or be on its way.
        self.low = self.low.min(self.taken as f64 / 48_000.0 - t);
        self.taken += samples;
        if t - self.low_since > STRETCH {
            let first = *self.first_low.get_or_insert(self.low);
            self.target = self.low - first;
            (self.low, self.low_since) = (f64::MAX, t);
        }
        let step = (t - self.moved) * SLEW;
        self.shift += (self.target - self.shift).clamp(-step, step);
        self.moved = t;
    }

    fn position(&self, now: Instant) -> Option<f64> {
        let t = now.saturating_duration_since(self.start?).as_secs_f64();
        Some((t + self.shift - self.latency).max(0.0))
    }
}

#[derive(Clone)]
pub struct AudioOut {
    queue: Arc<Mutex<Queue>>,
    working: Arc<AtomicBool>,
}

impl AudioOut {
    /// Opens the default device on a thread of its own. Without a device the queue still
    /// exists and `is_working` stays false.
    pub fn new() -> Self {
        let out = Self::silent();
        let (queue, working) = (out.queue.clone(), out.working.clone());
        std::thread::spawn(move || loop {
            let failed = Arc::new(AtomicBool::new(false));
            if let Some(_stream) = open_any(&queue, &failed) {
                working.store(true, Ordering::Release);
                // The stream lives as long as this thread keeps it. A device that goes away
                // (headphones pulled) is replaced by the new default.
                while !failed.load(Ordering::Acquire) {
                    std::thread::sleep(Duration::from_millis(200));
                }
                working.store(false, Ordering::Release);
            }
            std::thread::sleep(Duration::from_secs(2));
        });
        out
    }

    pub fn silent() -> Self {
        Self { queue: Default::default(), working: Default::default() }
    }

    pub fn is_working(&self) -> bool {
        self.working.load(Ordering::Acquire)
    }

    pub fn clear(&self) {
        let mut q = self.queue.lock();
        *q = Queue { asked: q.asked, largest: q.largest, ..Default::default() };
    }

    pub fn queued(&self) -> usize {
        self.queue.lock().samples.len()
    }

    /// Samples to keep ready: an eighth of a second, or two of the device's own blocks.
    pub fn wanted(&self) -> usize {
        (2 * self.queue.lock().largest).max(48_000 / 8)
    }

    pub fn push(&self, stereo: &[f32]) {
        self.queue.lock().samples.extend(stereo.chunks_exact(2).map(|s| [s[0], s[1]]));
    }

    /// Seconds played since `clear`, smooth between the device's calls. `None` before the
    /// device took anything.
    pub fn position(&self) -> Option<f64> {
        self.queue.lock().clock.position(Instant::now())
    }
}

/// Tries every way to the sound system until one really takes samples. Some open without an
/// error and then never ask for anything.
fn open_any(queue: &Arc<Mutex<Queue>>, failed: &Arc<AtomicBool>) -> Option<cpal::Stream> {
    let first = cpal::default_host().id();
    let mut ways = vec![(first, cpal::BufferSize::Default)];
    #[cfg(target_os = "linux")]
    {
        ways = vec![
            (cpal::HostId::Alsa, cpal::BufferSize::Default),
            (cpal::HostId::PulseAudio, cpal::BufferSize::Fixed(1024)),
            (cpal::HostId::PulseAudio, cpal::BufferSize::Default),
        ];
    }
    for (host, buffer) in ways {
        failed.store(false, Ordering::Release);
        *queue.lock() = Queue::default();
        let Some(stream) = open(host, buffer, queue.clone(), failed.clone()) else { continue };
        std::thread::sleep(Duration::from_millis(600));
        if !failed.load(Ordering::Acquire) && queue.lock().asked > 48_000 * 3 / 10 {
            return Some(stream);
        }
    }
    None
}

fn open(
    host: cpal::HostId,
    buffer_size: cpal::BufferSize,
    queue: Arc<Mutex<Queue>>,
    failed: Arc<AtomicBool>,
) -> Option<cpal::Stream> {
    let device = cpal::host_from_id(host).ok()?.default_output_device()?;
    let config = device.default_output_config().ok()?;
    let channels = config.channels();
    let mut rates = vec![48_000, config.sample_rate()];
    rates.dedup();
    for rate in rates {
        let config = cpal::StreamConfig { channels, sample_rate: rate, buffer_size };
        let (q, bad) = (queue.clone(), failed.clone());
        let n = channels as usize;
        let step = 48_000.0 / rate as f64;
        let mut last = [0.0f32; 2];
        let stream = device.build_output_stream::<f32, _, _>(
            config,
            move |out: &mut [f32], info| {
                let mut q = q.lock();
                let playing = !q.samples.is_empty() || q.clock.start.is_some();
                let mut used = 0;
                for o in out.chunks_exact_mut(n) {
                    q.phase += step;
                    while q.phase >= 1.0 {
                        q.phase -= 1.0;
                        last = match q.samples.pop_front() {
                            Some(s) => {
                                used += 1;
                                s
                            }
                            None => [0.0; 2],
                        };
                    }
                    if n == 1 {
                        o[0] = (last[0] + last[1]) / 2.0;
                    } else {
                        o.fill(0.0);
                        o[..2].copy_from_slice(&last);
                    }
                }
                if playing {
                    let t = info.timestamp();
                    let latency = t.playback.duration_since(t.callback).as_secs_f64();
                    q.clock.take(Instant::now(), used, latency);
                }
                q.asked += (out.len() / n) as u64;
                q.largest = q.largest.max(out.len() / n);
            },
            move |e| {
                // A single late buffer is no reason to start over.
                if !matches!(e.kind(), cpal::ErrorKind::Xrun) {
                    bad.store(true, Ordering::Release);
                }
            },
            None,
        );
        if let Ok(s) = stream {
            if s.play().is_ok() {
                return Some(s);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Plays `seconds` with a device that takes `block` samples in bursts of `burst` calls and
    /// runs `rate` times as fast as the system clock; returns the worst jump and final error.
    fn run(seconds: f64, block: u64, burst: usize, rate: f64) -> (f64, f64) {
        let start = Instant::now();
        let mut c = Clock::default();
        let (mut fetched, mut t, mut worst, mut last) = (0u64, 0.0, 0.0f64, 0.0);
        while t < seconds {
            let now = start + Duration::from_secs_f64(t);
            // The device asks again when its buffer of one burst has room.
            while (fetched as f64) < t * rate * 48_000.0 + block as f64 {
                for _ in 0..burst {
                    c.take(now, block, 0.0);
                    fetched += block;
                }
            }
            let p = c.position(now).unwrap();
            worst = worst.max((p - last - 0.004).abs());
            last = p;
            t += 0.004;
        }
        (worst, (last - t * rate).abs())
    }

    #[test]
    fn the_clock_is_smooth_and_follows_the_device() {
        for (block, burst, rate) in [(512, 1, 1.0), (1024, 4, 1.0), (96_000, 2, 1.0), (512, 1, 1.0005), (1024, 2, 0.9995)] {
            let (jump, error) = run(120.0, block, burst, rate);
            assert!(jump < 0.005, "{block} {burst} {rate}: jumped {jump}");
            assert!(error < 0.03, "{block} {burst} {rate}: {error} off");
        }
    }

    #[test]
    fn a_gap_in_the_sound_holds_the_picture_back() {
        let start = Instant::now();
        let mut c = Clock::default();
        let mut p = 0.0;
        for i in 0..6000 {
            let t = i as f64 * 0.01;
            // For a tenth of a second nothing was ready.
            let n = if (1000..1010).contains(&i) { 0 } else { 480 };
            c.take(start + Duration::from_secs_f64(t), n, 0.0);
            p = c.position(start + Duration::from_secs_f64(t)).unwrap() - t;
        }
        assert!((p + 0.1).abs() < 0.015, "{p}");
    }
}
