// SPDX-License-Identifier: GPL-3.0-or-later
//! Rendering a timeline into a file. The result is written beside the target and moved into
//! place at the end: a cancelled or failed export leaves an older file alone.

use crate::audio::Mixer;
use crate::image::Image;
use crate::renderer::Renderer;
use std::fmt;
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::sync_channel;
use yc_core::Project;
use yc_media::{cache_dir, command, encoders, last_lines, PcmStore, Tool};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    H264,
    H265,
    Av1,
    ProResHq,
    DnxHrHq,
    Wav,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Quality {
    High,
    Medium,
    Small,
}

impl Quality {
    pub const ALL: [Quality; 3] = [Quality::High, Quality::Medium, Quality::Small];
    pub fn label(self) -> &'static str {
        match self {
            Quality::High => "High",
            Quality::Medium => "Medium",
            Quality::Small => "Small file",
        }
    }
}

impl Format {
    pub const ALL: [Format; 6] =
        [Format::H264, Format::H265, Format::Av1, Format::ProResHq, Format::DnxHrHq, Format::Wav];

    pub fn label(self) -> &'static str {
        match self {
            Format::H264 => "H.264 (MP4)",
            Format::H265 => "H.265 (MP4)",
            Format::Av1 => "AV1 (MP4)",
            Format::ProResHq => "ProRes 422 HQ (MOV)",
            Format::DnxHrHq => "DNxHR HQ (MOV)",
            Format::Wav => "Sound only (WAV)",
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Format::H264 | Format::H265 | Format::Av1 => "mp4",
            Format::ProResHq | Format::DnxHrHq => "mov",
            Format::Wav => "wav",
        }
    }

    pub fn has_quality(self) -> bool {
        matches!(self, Format::H264 | Format::H265 | Format::Av1)
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name.to_ascii_lowercase().as_str() {
            "h264" => Format::H264,
            "h265" | "hevc" => Format::H265,
            "av1" => Format::Av1,
            "prores" => Format::ProResHq,
            "dnxhr" => Format::DnxHrHq,
            "wav" => Format::Wav,
            _ => return None,
        })
    }

    /// The first encoder of this ffmpeg that makes the format.
    fn encoder(self) -> Option<&'static str> {
        let names: &[&str] = match self {
            Format::H264 => &["libx264", "h264_videotoolbox", "h264_mf", "libopenh264"],
            Format::H265 => &["libx265", "hevc_videotoolbox", "hevc_mf"],
            Format::Av1 => &["libsvtav1", "libaom-av1"],
            Format::ProResHq => &["prores_ks"],
            Format::DnxHrHq => &["dnxhd"],
            Format::Wav => &["pcm_s24le"],
        };
        names.iter().copied().find(|n| encoders().contains(*n))
    }

    pub fn is_available(self) -> bool {
        self.encoder().is_some()
    }

    fn video_args(self, q: Quality, pixels: f64, fps: f64) -> Result<Vec<String>, ExportError> {
        let enc = self.encoder().ok_or_else(|| {
            ExportError::Failed(format!("This FFmpeg has no encoder for {}", self.label()))
        })?;
        let level = match q {
            Quality::High => 0,
            Quality::Medium => 1,
            Quality::Small => 2,
        };
        // For encoders without a constant quality mode: bits per pixel and frame.
        let rate = || format!("{}k", (pixels * fps * [0.16, 0.09, 0.045][level] / 1000.0).max(400.0) as i64);
        let v: Vec<String> = match enc {
            "libx264" => vec!["-preset".into(), "medium".into(), "-crf".into(), ["16", "20", "25"][level].into()],
            "libx265" => vec![
                "-preset".into(), "medium".into(), "-crf".into(), ["18", "22", "27"][level].into(),
                "-x265-params".into(), "log-level=error".into(),
            ],
            "libsvtav1" => vec!["-preset".into(), "7".into(), "-crf".into(), ["22", "30", "38"][level].into()],
            "libaom-av1" => vec!["-cpu-used".into(), "6".into(), "-crf".into(), ["22", "30", "38"][level].into()],
            "prores_ks" => vec!["-profile:v".into(), "3".into(), "-vendor".into(), "apl0".into()],
            "dnxhd" => vec!["-profile:v".into(), "dnxhr_hq".into()],
            _ => vec!["-b:v".into(), rate()],
        };
        let pix = match self {
            Format::ProResHq => "yuv422p10le",
            Format::DnxHrHq => "yuv422p",
            _ => "yuv420p",
        };
        let mut out = vec!["-c:v".into(), enc.into(), "-pix_fmt".into(), pix.into()];
        out.extend(v);
        if self == Format::H265 {
            // Apple players only open HEVC under this tag.
            out.extend(["-tag:v".into(), "hvc1".into()]);
        }
        Ok(out)
    }
}

#[derive(Clone, Debug)]
pub struct ExportSettings {
    pub path: PathBuf,
    pub format: Format,
    pub quality: Quality,
    pub width: u32,
    pub height: u32,
    /// First frame and the frame after the last one.
    pub range: (i64, i64),
}

#[derive(Clone, Copy, Debug)]
pub struct Progress {
    pub done: i64,
    pub total: i64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ExportError {
    Cancelled,
    Failed(String),
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            ExportError::Cancelled => f.write_str("Cancelled"),
            ExportError::Failed(e) => f.write_str(e),
        }
    }
}

/// Files that go when the export ends, however it ends.
struct Scratch(Vec<PathBuf>);
impl Drop for Scratch {
    fn drop(&mut self) {
        self.0.iter().for_each(|p| drop(std::fs::remove_file(p)));
    }
}

fn failed(what: &str) -> impl Fn(std::io::Error) -> ExportError + '_ {
    move |e| ExportError::Failed(format!("{what}: {e}"))
}

pub fn export(
    project: &Project,
    timeline: usize,
    s: &ExportSettings,
    store: &PcmStore,
    cancel: &AtomicBool,
    mut progress: impl FnMut(Progress),
) -> Result<(), ExportError> {
    let t = project.timelines.get(timeline).ok_or(ExportError::Failed("No such timeline".into()))?;
    let (first, end) = s.range;
    let total = end - first;
    if total < 1 {
        return Err(ExportError::Failed("There is nothing to export".into()));
    }
    // Never write over a file the timeline is made from.
    let same = |a: &Path| match (a.canonicalize(), s.path.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == s.path,
    };
    if project.media.iter().any(|m| same(&m.path)) {
        return Err(ExportError::Failed("The target is a source file of this project".into()));
    }
    let (w, h) = ((s.width.max(2) & !1) as usize, (s.height.max(2) & !1) as usize);
    let stop = || cancel.load(Ordering::Relaxed);

    // Sound first: it is quick, and the encoder can then read it as a file.
    let mixer = Mixer::new(store.clone());
    for pcm in mixer.prepare(project, t) {
        while !pcm.is_done() {
            if stop() {
                return Err(ExportError::Cancelled);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    let unique = format!("{}-{:x}", std::process::id(), s as *const _ as usize);
    std::fs::create_dir_all(cache_dir()).map_err(failed("Cache folder"))?;
    let wav = cache_dir().join(format!("export-{unique}.f32"));
    let name = s.path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let part = s.path.with_file_name(format!(".{name}.{unique}.part.{}", s.format.extension()));
    let _scratch = Scratch(vec![wav.clone(), part.clone()]);
    {
        let mut f = BufWriter::new(std::fs::File::create(&wav).map_err(failed("Sound"))?);
        let mut block = vec![0.0f32; 4800 * 2];
        let (mut at, last) = (t.fps.frames_to_samples(first), t.fps.frames_to_samples(end));
        while at < last {
            if stop() {
                return Err(ExportError::Cancelled);
            }
            let n = (last - at).min(4800) as usize;
            mixer.mix(project, t, at, &mut block[..n * 2]);
            let bytes: Vec<u8> = block[..n * 2].iter().flat_map(|v| v.to_le_bytes()).collect();
            f.write_all(&bytes).map_err(failed("Sound"))?;
            at += n as i64;
        }
        f.flush().map_err(failed("Sound"))?;
    }

    let mut c = command(Tool::Ffmpeg);
    c.args(["-v", "error", "-y"]);
    let picture = s.format != Format::Wav;
    if picture {
        c.args(["-f", "rawvideo", "-pix_fmt", "rgba", "-s"]).arg(format!("{w}x{h}"));
        c.arg("-r").arg(format!("{}/{}", t.fps.num, t.fps.den)).args(["-i", "-"]);
    }
    c.args(["-f", "f32le", "-ar", "48000", "-ac", "2", "-i"]).arg(&wav);
    if picture {
        c.args(["-map", "0:v", "-map", "1:a"]);
        c.args(["-vf", "scale=flags=bicubic+accurate_rnd+full_chroma_int:out_color_matrix=bt709:out_range=tv"]);
        c.args(s.format.video_args(s.quality, (w * h) as f64, t.fps.as_f64())?);
        c.args(["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv"]);
        match s.format {
            Format::ProResHq | Format::DnxHrHq => c.args(["-c:a", "pcm_s24le"]),
            _ => c.args(["-c:a", "aac", "-b:a", "256k", "-movflags", "+faststart"]),
        };
    } else {
        c.args(["-c:a", "pcm_s24le"]);
    }
    c.arg(&part).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
    let mut child = c.spawn().map_err(failed("Cannot run ffmpeg"))?;
    let mut errors = child.stderr.take().unwrap();
    let log = std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = errors.read_to_end(&mut v);
        v
    });
    let mut pipe = child.stdin.take().unwrap();
    let mut cancelled = false;
    if picture {
        let (tx, rx) = sync_channel::<Image>(3);
        let writer = std::thread::spawn(move || {
            for img in rx {
                if pipe.write_all(&img.data).is_err() {
                    break;
                }
            }
        });
        let mut renderer = Renderer::new(64 << 20);
        for i in 0..total {
            cancelled = stop();
            if cancelled || tx.send(renderer.render(project, t, first + i, w, h)).is_err() {
                break;
            }
            progress(Progress { done: i + 1, total });
        }
        if cancelled {
            let _ = child.kill();
        }
        drop(tx);
        let _ = writer.join();
    } else {
        drop(pipe);
    }
    let status = child.wait().map_err(failed("ffmpeg"))?;
    let log = log.join().unwrap_or_default();
    if cancelled || stop() {
        return Err(ExportError::Cancelled);
    }
    if !status.success() {
        return Err(ExportError::Failed(format!("The encoder stopped: {}", last_lines(&log, 4))));
    }
    std::fs::rename(&part, &s.path).map_err(failed("Moving the finished file"))?;
    progress(Progress { done: total, total });
    Ok(())
}

pub fn save_png(img: &Image, path: &Path) -> Result<(), String> {
    let mut child = command(Tool::Ffmpeg)
        .args(["-v", "error", "-y", "-f", "rawvideo", "-pix_fmt", "rgba", "-s"])
        .arg(format!("{}x{}", img.w, img.h))
        .args(["-i", "-", "-frames:v", "1", "-update", "1", "-pix_fmt", "rgb24", "-c:v", "png", "-f", "image2"])
        .arg(path)
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let sent = child.stdin.take().unwrap().write_all(&img.data);
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() || sent.is_err() {
        return Err(last_lines(&out.stderr, 2));
    }
    Ok(())
}
