// SPDX-License-Identifier: GPL-3.0-or-later
//! Rendering a timeline into a file. The result is written beside the target and moved into
//! place at the end: a cancelled or failed export leaves an older file alone.

use crate::audio::Mixer;
use crate::loudness::Loudness;
use crate::engine::{Engine, Output};
use crate::image::Picture;
use crate::renderer::Renderer;
use std::fmt;
use std::io::{BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, OnceLock};
use yc_core::subtitles::{to_srt, Cue};
use yc_core::Project;
use yc_media::{cache_dir, command, encoders, last_lines, PcmStore, Tool};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormatGroup {
    Share,
    Master,
    Images,
    Sound,
}

macro_rules! formats {
    ($($id:ident $name:literal $label:literal $group:ident $ext:literal;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Format { $($id),* }
        impl Format {
            pub const ALL: &'static [Format] = &[$(Format::$id),*];
            pub fn label(self) -> &'static str { match self { $(Format::$id => $label),* } }
            /// Short name for the command line and saved settings.
            pub fn name(self) -> &'static str { match self { $(Format::$id => $name),* } }
            pub fn group(self) -> FormatGroup { match self { $(Format::$id => FormatGroup::$group),* } }
            pub fn extension(self) -> &'static str { match self { $(Format::$id => $ext),* } }
        }
    };
}

formats! {
    H264 "h264" "H.264 (MP4)" Share "mp4";
    H265 "h265" "H.265 (MP4)" Share "mp4";
    H265Deep "h265-10" "H.265 10-bit (MP4)" Share "mp4";
    Av1 "av1" "AV1 10-bit (MP4)" Share "mp4";
    Gif "gif" "Animated GIF" Share "gif";
    ProResProxy "prores-proxy" "ProRes 422 Proxy (MOV)" Master "mov";
    ProResLt "prores-lt" "ProRes 422 LT (MOV)" Master "mov";
    ProRes422 "prores-422" "ProRes 422 (MOV)" Master "mov";
    ProResHq "prores" "ProRes 422 HQ (MOV)" Master "mov";
    ProRes4444 "prores-4444" "ProRes 4444 with Alpha (MOV)" Master "mov";
    DnxHrSq "dnxhr-sq" "DNxHR SQ (MOV)" Master "mov";
    DnxHrHq "dnxhr" "DNxHR HQ (MOV)" Master "mov";
    DnxHrHqx "dnxhr-hqx" "DNxHR HQX 10-bit (MOV)" Master "mov";
    Ffv1 "ffv1" "FFV1 Lossless 10-bit (MKV)" Master "mkv";
    Png "png" "PNG Images" Images "png";
    PngAlpha "png-alpha" "PNG 16-bit Images with Alpha" Images "png";
    Tiff "tiff" "TIFF 16-bit Images" Images "tif";
    Jpeg "jpeg" "JPEG Images" Images "jpg";
    Wav "wav" "WAV 24-bit" Sound "wav";
    Flac "flac" "FLAC" Sound "flac";
    Mp3 "mp3" "MP3" Sound "mp3";
    M4a "m4a" "AAC (M4A)" Sound "m4a";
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

/// Encoders of graphics cards that really work here; tried once with a few frames.
fn hardware(names: &[&'static str]) -> Option<&'static str> {
    static WORKING: OnceLock<Vec<&'static str>> = OnceLock::new();
    const ALL: [&str; 12] = [
        "h264_nvenc", "h264_qsv", "h264_amf", "h264_videotoolbox", "hevc_nvenc", "hevc_qsv", "hevc_amf",
        "hevc_videotoolbox", "av1_nvenc", "av1_qsv", "av1_amf", "av1_videotoolbox",
    ];
    let working = WORKING.get_or_init(|| {
        let test = |n: &&&'static str| {
            encoders().contains(**n)
                && command(Tool::Ffmpeg)
                    .args(["-v", "error", "-f", "lavfi", "-i", "color=gray:s=640x360:r=25:d=0.2", "-c:v", n, "-f", "null", "-"])
                    .output()
                    .is_ok_and(|o| o.status.success())
        };
        ALL.iter().filter(test).copied().collect()
    });
    names.iter().copied().find(|n| working.contains(n))
}

impl Format {
    pub fn has_picture(self) -> bool {
        self.group() != FormatGroup::Sound
    }

    pub fn has_sound(self) -> bool {
        !self.is_sequence() && self != Format::Gif
    }

    pub fn is_sequence(self) -> bool {
        self.group() == FormatGroup::Images
    }

    pub fn has_quality(self) -> bool {
        matches!(self, Format::H264 | Format::H265 | Format::H265Deep | Format::Av1 | Format::Jpeg | Format::Mp3 | Format::M4a)
    }

    pub fn has_hardware(self) -> bool {
        self.hardware_names().is_some_and(|n| hardware(n).is_some())
    }

    pub fn has_alpha(self) -> bool {
        matches!(self, Format::ProRes4444 | Format::PngAlpha)
    }

    /// More than 8 bits per channel.
    pub fn is_deep(self) -> bool {
        use Format::*;
        !matches!(self, H264 | H265 | Gif | DnxHrSq | DnxHrHq | Png | Jpeg)
    }

    /// Whether subtitles can go into the file as a track of their own.
    pub fn takes_subtitles(self) -> bool {
        matches!(self.extension(), "mp4" | "mov" | "mkv")
    }

    pub fn from_name(name: &str) -> Option<Self> {
        let name = name.to_ascii_lowercase();
        let name = if name == "hevc" { "h265" } else { &name };
        Self::ALL.iter().copied().find(|f| f.name() == name)
    }

    fn hardware_names(self) -> Option<&'static [&'static str]> {
        Some(match self {
            Format::H264 => &["h264_nvenc", "h264_qsv", "h264_amf", "h264_videotoolbox"],
            Format::H265 | Format::H265Deep => &["hevc_nvenc", "hevc_qsv", "hevc_amf", "hevc_videotoolbox"],
            Format::Av1 => &["av1_nvenc", "av1_qsv", "av1_amf", "av1_videotoolbox"],
            _ => return None,
        })
    }

    /// The first encoder of this ffmpeg that makes the format.
    fn encoder(self) -> Option<&'static str> {
        use Format::*;
        let names: &[&str] = match self {
            H264 => &["libx264", "h264_videotoolbox", "h264_mf", "libopenh264"],
            H265 | H265Deep => &["libx265", "hevc_videotoolbox", "hevc_mf"],
            Av1 => &["libsvtav1", "libaom-av1"],
            Gif => &["gif"],
            ProResProxy | ProResLt | ProRes422 | ProResHq | ProRes4444 => &["prores_ks"],
            DnxHrSq | DnxHrHq | DnxHrHqx => &["dnxhd"],
            Ffv1 => &["ffv1"],
            Png | PngAlpha => &["png"],
            Tiff => &["tiff"],
            Jpeg => &["mjpeg"],
            Wav => &["pcm_s24le"],
            Flac => &["flac"],
            Mp3 => &["libmp3lame"],
            M4a => &["aac"],
        };
        names.iter().copied().find(|n| encoders().contains(*n))
    }

    pub fn is_available(self) -> bool {
        self.encoder().is_some()
    }

    fn video_args(self, s: &ExportSettings, pixels: f64, fps: f64) -> Result<Vec<String>, ExportError> {
        let fast = if s.hardware { self.hardware_names().and_then(hardware) } else { None };
        let enc = fast.or_else(|| self.encoder()).ok_or_else(|| {
            ExportError::Failed(format!("This FFmpeg has no encoder for {}", self.label()))
        })?;
        let level = match s.quality {
            Quality::High => 0,
            Quality::Medium => 1,
            Quality::Small => 2,
        };
        // For encoders without a constant quality mode: bits per pixel and frame.
        let rate = (pixels * fps * [0.16, 0.09, 0.045][level] / 1000.0).max(400.0) as i64;
        let rate = s.bitrate.map_or(rate, |b| b.max(50) as i64);
        let to = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let limit = |v: &[&str]| {
            let mut v = to(v);
            v.extend(to(&["-b:v", &format!("{rate}k"), "-maxrate", &format!("{}k", rate * 3 / 2), "-bufsize", &format!("{}k", rate * 2)]));
            v
        };
        let free = s.bitrate.is_none();
        let v = match enc {
            "libx264" if free => to(&["-preset", "medium", "-crf", ["16", "20", "25"][level]]),
            "libx264" => limit(&["-preset", "medium"]),
            "libx265" if free => to(&["-preset", "medium", "-crf", ["18", "22", "27"][level], "-x265-params", "log-level=error"]),
            "libx265" => limit(&["-preset", "medium", "-x265-params", "log-level=error"]),
            "libsvtav1" if free => to(&["-preset", "7", "-crf", ["22", "30", "38"][level]]),
            "libsvtav1" => to(&["-preset", "7", "-b:v", &format!("{rate}k")]),
            "libaom-av1" if free => to(&["-cpu-used", "6", "-crf", ["22", "30", "38"][level]]),
            "prores_ks" => {
                let p = match self {
                    Format::ProResProxy => "0",
                    Format::ProResLt => "1",
                    Format::ProRes422 => "2",
                    Format::ProRes4444 => "4",
                    _ => "3",
                };
                to(&["-profile:v", p, "-vendor", "apl0"])
            }
            "dnxhd" => to(&["-profile:v", match self {
                Format::DnxHrSq => "dnxhr_sq",
                Format::DnxHrHqx => "dnxhr_hqx",
                _ => "dnxhr_hq",
            }]),
            "ffv1" => to(&["-level", "3", "-g", "1", "-slices", "12", "-slicecrc", "1"]),
            "mjpeg" => to(&["-q:v", ["2", "4", "8"][level]]),
            "tiff" => to(&["-compression_algo", "lzw"]),
            "gif" | "png" => Vec::new(),
            _ if enc.ends_with("_nvenc") && free => to(&["-preset", "p5", "-rc", "vbr", "-cq", ["19", "24", "30"][level], "-b:v", "0"]),
            _ => limit(&[]),
        };
        let semi = enc.ends_with("_qsv") || enc.ends_with("_amf") || enc.ends_with("_nvenc");
        let pix = match self {
            Format::H265Deep | Format::Av1 if semi => "p010le",
            Format::H265Deep | Format::Av1 => "yuv420p10le",
            Format::ProRes4444 => "yuva444p10le",
            Format::ProResProxy | Format::ProResLt | Format::ProRes422 | Format::ProResHq | Format::DnxHrHqx | Format::Ffv1 => "yuv422p10le",
            Format::DnxHrHq | Format::DnxHrSq => "yuv422p",
            Format::Gif => "pal8",
            Format::Png => "rgb24",
            Format::PngAlpha => "rgba64be",
            Format::Tiff => "rgb48le",
            Format::Jpeg => "yuvj444p",
            _ if enc.ends_with("_qsv") => "nv12",
            _ => "yuv420p",
        };
        let mut out = to(&["-c:v", enc, "-pix_fmt", pix]);
        out.extend(v);
        if matches!(self, Format::H265 | Format::H265Deep) {
            // Apple players only open HEVC under this tag.
            out.extend(to(&["-tag:v", "hvc1"]));
        }
        Ok(out)
    }

    fn sound_args(self, q: Quality) -> Vec<&'static str> {
        let level = q as usize;
        match self {
            Format::Flac => vec!["-c:a", "flac"],
            Format::Mp3 => vec!["-c:a", "libmp3lame", "-b:a", ["320k", "192k", "128k"][level]],
            Format::M4a => vec!["-c:a", "aac", "-b:a", ["256k", "192k", "128k"][level], "-movflags", "+faststart"],
            _ if matches!(self.extension(), "mov" | "wav" | "mkv") => vec!["-c:a", "pcm_s24le"],
            _ => vec!["-c:a", "aac", "-b:a", "256k", "-movflags", "+faststart"],
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Subtitles {
    /// Drawn into the picture.
    #[default]
    Burn,
    /// A track the player can switch on.
    Track,
    /// An .srt file beside the film.
    File,
    Off,
}

impl Subtitles {
    pub const ALL: [Subtitles; 4] = [Subtitles::Burn, Subtitles::Track, Subtitles::File, Subtitles::Off];
    pub fn label(self) -> &'static str {
        match self {
            Subtitles::Burn => "Burn into picture",
            Subtitles::Track => "As a track in the file",
            Subtitles::File => "As a separate SRT file",
            Subtitles::Off => "Leave out",
        }
    }
}

#[derive(Clone, Debug)]
pub struct ExportSettings {
    /// The file, or for image sequences the folder.
    pub path: PathBuf,
    pub format: Format,
    pub quality: Quality,
    /// Kilobits per second instead of a constant quality.
    pub bitrate: Option<u32>,
    pub width: u32,
    pub height: u32,
    /// First frame and the frame after the last one.
    pub range: (i64, i64),
    /// Encode on the graphics card where it can.
    pub hardware: bool,
    pub subtitles: Subtitles,
    /// Bring the sound to this loudness (LUFS).
    pub loudness: Option<f64>,
}

impl ExportSettings {
    pub fn new(path: PathBuf, format: Format, size: (u32, u32), range: (i64, i64)) -> Self {
        Self {
            path,
            format,
            quality: Quality::High,
            bitrate: None,
            width: size.0,
            height: size.1,
            range,
            hardware: false,
            subtitles: Subtitles::Burn,
            loudness: None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Progress {
    pub done: i64,
    pub total: i64,
}

/// What came out: loudness in LUFS and true peak in dBTP of the sound.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Report {
    pub loudness: f64,
    pub peak: f64,
}

#[derive(Debug, PartialEq)]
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

/// Files and folders that go when the export ends, however it ends.
struct Scratch(Vec<PathBuf>);
impl Drop for Scratch {
    fn drop(&mut self) {
        for p in &self.0 {
            if p.is_dir() {
                let _ = std::fs::remove_dir_all(p);
            } else {
                let _ = std::fs::remove_file(p);
            }
        }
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
    engine: &Arc<Engine>,
    cancel: &AtomicBool,
    mut progress: impl FnMut(Progress),
) -> Result<Report, ExportError> {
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
    let unique = format!("{}-{:x}", std::process::id(), s as *const _ as usize);
    std::fs::create_dir_all(cache_dir()).map_err(failed("Cache folder"))?;
    let name = s.path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let wav = cache_dir().join(format!("export-{unique}.f32"));
    let srt = cache_dir().join(format!("export-{unique}.srt"));
    let sequence = s.format.is_sequence();
    let part = if sequence {
        s.path.with_file_name(format!(".{name}.{unique}.part"))
    } else {
        s.path.with_file_name(format!(".{name}.{unique}.part.{}", s.format.extension()))
    };
    let _scratch = Scratch(vec![wav.clone(), srt.clone(), part.clone()]);
    if sequence {
        std::fs::create_dir_all(&part).map_err(failed("Folder for the images"))?;
    }

    // Sound first: it is quick, and the encoder can then read it as a file.
    let mut report = Report { loudness: -70.0, peak: -120.0 };
    if s.format.has_sound() {
        let sound = write_sound(project, timeline, s, store, &wav, &stop)?;
        (report.loudness, report.peak) = (sound.0.max(-70.0), sound.1);
    }

    let (from, to) = (t.fps.frames_to_us(first), t.fps.frames_to_us(end));
    let cues: Vec<Cue> = t
        .cues(0)
        .into_iter()
        .filter(|c| c.end_us > from && c.start_us < to)
        .map(|c| Cue { start_us: (c.start_us - from).max(0), end_us: c.end_us.min(to) - from, text: c.text })
        .collect();
    let mut how = s.subtitles;
    if how == Subtitles::Track && !s.format.takes_subtitles() {
        how = Subtitles::File;
    }
    let as_track = how == Subtitles::Track && !cues.is_empty();
    if as_track {
        std::fs::write(&srt, to_srt(&cues)).map_err(failed("Subtitles"))?;
    }

    let mut c = command(Tool::Ffmpeg);
    c.args(["-v", "error", "-y"]);
    let picture = s.format.has_picture();
    let deep = s.format.is_deep();
    if picture {
        c.args(["-f", "rawvideo", "-pix_fmt", if deep { "rgba64le" } else { "rgba" }, "-s"]).arg(format!("{w}x{h}"));
        c.arg("-r").arg(format!("{}/{}", t.fps.num, t.fps.den)).args(["-i", "-"]);
    }
    if s.format.has_sound() {
        c.args(["-f", "f32le", "-ar", "48000", "-ac", "2", "-i"]).arg(&wav);
    }
    if as_track {
        c.arg("-i").arg(&srt);
    }
    if picture {
        c.args(["-map", "0:v"]);
        if s.format.has_sound() {
            c.args(["-map", "1:a"]);
        }
        if as_track {
            c.args(["-map", "2:s", "-c:s", if s.format.extension() == "mkv" { "srt" } else { "mov_text" }]);
        }
        let yuv = "scale=flags=bicubic+accurate_rnd+full_chroma_int:out_color_matrix=bt709:out_range=tv";
        match s.format {
            Format::Gif => {
                c.args(["-vf", "split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=sierra2_4a", "-loop", "0"]);
            }
            _ if sequence => {}
            _ => {
                c.args(["-vf", yuv]);
                c.args(["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709", "-color_range", "tv"]);
            }
        }
        c.args(s.format.video_args(s, (w * h) as f64, t.fps.as_f64())?);
        if !sequence && s.format != Format::Gif {
            let tc = yc_core::time::timecode_of(t.start_timecode + first, t.fps, t.drop_frame);
            if s.format.extension() == "mov" {
                c.args(["-timecode", &tc]);
            }
        }
    }
    if s.format.has_sound() {
        c.args(s.format.sound_args(s.quality));
    }
    if sequence {
        c.arg("-start_number").arg((t.start_timecode + first).max(0).to_string());
        c.arg(part.join(format!("{}_%06d.{}", name.replace('%', "%%"), s.format.extension())));
    } else {
        c.arg(&part);
    }
    c.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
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
        let (tx, rx) = sync_channel::<Vec<u8>>(3);
        let writer = std::thread::spawn(move || {
            for data in rx {
                if pipe.write_all(&data).is_err() {
                    break;
                }
            }
        });
        let mut renderer = Renderer::new(96 << 20, engine.clone()).originals_only();
        let burn = how == Subtitles::Burn;
        let mut under_way = std::collections::VecDeque::new();
        for i in 0..total {
            cancelled = stop();
            if cancelled {
                break;
            }
            // A few pictures are on their way at any time.
            let next = if s.format.has_alpha() {
                let pic = renderer.with_alpha(project, t, first + i, w, h, burn);
                engine.begin(&pic, Output::SixteenAlpha)
            } else if deep || !burn {
                let pic = renderer.finished(project, t, first + i, w, h, burn);
                engine.begin(&pic, if deep { Output::Sixteen } else { Output::Eight })
            } else {
                renderer.start(project, t, first + i, w, h)
            };
            under_way.push_back(next);
            let ready = if under_way.len() > 2 { under_way.pop_front() } else { None };
            if ready.is_some_and(|r| tx.send(engine.end(r)).is_err()) {
                break;
            }
            progress(Progress { done: i + 1, total });
        }
        if cancelled {
            let _ = child.kill();
        } else {
            under_way.into_iter().for_each(|r| drop(tx.send(engine.end(r))));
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
    let moving = failed("Moving the finished file");
    if sequence && s.path.is_dir() {
        for f in std::fs::read_dir(&part).map_err(&moving)?.flatten() {
            std::fs::rename(f.path(), s.path.join(f.file_name())).map_err(&moving)?;
        }
    } else {
        std::fs::rename(&part, &s.path).map_err(&moving)?;
    }
    if how == Subtitles::File && !cues.is_empty() {
        std::fs::write(s.path.with_extension("srt"), to_srt(&cues)).map_err(failed("Subtitles"))?;
    }
    progress(Progress { done: total, total });
    Ok(report)
}

/// Mixes the range into a file of raw floats, brought to the wanted loudness. Returns its
/// loudness and true peak.
fn write_sound(project: &Project, timeline: usize, s: &ExportSettings, store: &PcmStore, to: &Path, stop: &dyn Fn() -> bool) -> Result<(f64, f64), ExportError> {
    let p = Arc::new(project.clone());
    let t = &p.timelines[timeline];
    let mut mixer = Mixer::new(store.clone());
    for pcm in mixer.prepare(&p, t) {
        while !pcm.is_done() {
            if stop() {
                return Err(ExportError::Cancelled);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    const BLOCK: usize = 4800;
    let save = |f: &mut BufWriter<std::fs::File>, block: &[f32]| {
        let bytes: Vec<u8> = block.iter().flat_map(|v| v.to_le_bytes()).collect();
        f.write_all(&bytes).map_err(failed("Sound"))
    };
    let raw = to.with_extension("raw.f32");
    let _scratch = Scratch(vec![raw.clone()]);
    let mut f = BufWriter::new(std::fs::File::create(&raw).map_err(failed("Sound"))?);
    let mut meter = Loudness::default();
    let mut block = vec![0.0f32; BLOCK * 2];
    let (first, last) = (t.fps.frames_to_samples(s.range.0), t.fps.frames_to_samples(s.range.1));
    let mut at = first;
    while at < last {
        if stop() {
            return Err(ExportError::Cancelled);
        }
        let n = ((last - at) as usize).min(BLOCK);
        mixer.mix(&p, t, at, &mut block[..n * 2]);
        meter.push(&block[..n * 2]);
        save(&mut f, &block[..n * 2])?;
        at += n as i64;
    }
    f.flush().map_err(failed("Sound"))?;
    let total = (last - first) as usize;
    // Runs the file through a gain and a limiter; `target` writes the result.
    let finish = |gain: f64, ceiling: f64, target: Option<&Path>| -> Result<Loudness, ExportError> {
        let mut input = std::io::BufReader::new(std::fs::File::open(&raw).map_err(failed("Sound"))?);
        let mut output = match target {
            Some(t) => Some(BufWriter::new(std::fs::File::create(t).map_err(failed("Sound"))?)),
            None => None,
        };
        let mut limiter = crate::dsp::make(yc_core::AudioFxKind::Limiter);
        let mut meter = Loudness::default();
        let mut skip = limiter.latency();
        let (mut read, mut wrote) = (0, 0);
        let mut bytes = vec![0u8; BLOCK * 8];
        while wrote < total {
            if stop() {
                return Err(ExportError::Cancelled);
            }
            let n = (total - read).min(BLOCK);
            input.read_exact(&mut bytes[..n * 8]).map_err(failed("Sound"))?;
            read += n;
            let mut x = vec![0.0f32; BLOCK * 2];
            x.iter_mut().zip(bytes[..n * 8].chunks_exact(4)).for_each(|(o, b)| *o = f32::from_le_bytes(b.try_into().unwrap()));
            limiter.run(&mut x, &[gain as f32, ceiling as f32, 80.0], None);
            let from = skip.min(BLOCK);
            skip -= from;
            let to = BLOCK.min(from + total - wrote);
            meter.push(&x[from * 2..to * 2]);
            if let Some(f) = &mut output {
                save(f, &x[from * 2..to * 2])?;
            }
            wrote += to - from;
        }
        if let Some(mut f) = output {
            f.flush().map_err(failed("Sound"))?;
        }
        Ok(meter)
    };
    let was = meter.integrated();
    let Some(want) = s.loudness.filter(|_| was > -70.0) else {
        if meter.true_peak() <= 0.0 {
            std::fs::rename(&raw, to).map_err(failed("Sound"))?;
            return Ok((was, meter.true_peak()));
        }
        // Too loud for a file of whole numbers: cut as the speakers do.
        let mut bytes = std::fs::read(&raw).map_err(failed("Sound"))?;
        for b in bytes.chunks_exact_mut(4) {
            let v = f32::from_le_bytes(b.try_into().unwrap()).clamp(-1.0, 1.0);
            b.copy_from_slice(&v.to_le_bytes());
        }
        std::fs::write(to, bytes).map_err(failed("Sound"))?;
        return Ok((was, meter.true_peak()));
    };
    // The limiter takes some loudness away and lets peaks between samples through; both are
    // measured and made up for.
    let (mut gain, mut ceiling) = (want - was, -1.2);
    for _ in 0..4 {
        let m = finish(gain, ceiling, None)?;
        let (off, over) = (want - m.integrated(), m.true_peak() + 1.0);
        if off.abs() < 0.1 && over <= 0.0 {
            break;
        }
        gain += off.clamp(-6.0, 6.0);
        ceiling -= over.max(0.0);
    }
    let m = finish(gain, ceiling, Some(to))?;
    Ok((m.integrated(), m.true_peak()))
}

pub fn save_png(img: &Picture, path: &Path) -> Result<(), String> {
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
