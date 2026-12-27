// SPDX-License-Identifier: GPL-3.0-or-later
//! Small copies of large media, and finding the cuts in a finished film.

use crate::tools::{command, last_lines, Tool};
use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use yc_core::MediaItem;

/// Where the proxy of a file goes; the name changes when the file does.
pub fn proxy_file(dir: &Path, item: &MediaItem, height: u32) -> PathBuf {
    let mut h = DefaultHasher::new();
    item.path.hash(&mut h);
    if let Ok(m) = item.path.metadata() {
        (m.len(), m.modified().ok()).hash(&mut h);
    }
    let stem = item.path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    dir.join(format!("{stem}-{:08x}-{height}p.mp4", h.finish() as u32))
}

/// Writes a proxy: the same frames at the same times, smaller and quick to jump about in.
pub fn make_proxy(
    item: &MediaItem,
    target: &Path,
    height: u32,
    cancel: &AtomicBool,
    mut progress: impl FnMut(f32),
) -> Result<(), String> {
    let dir = target.parent().ok_or("No folder for the proxy")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let part = target.with_extension(format!("part{}-{n}.mp4", std::process::id()));
    let h = height.min(item.height.max(2)) & !1;
    let w = ((item.width as f64 * h as f64 / item.height.max(1) as f64 / 2.0).round() as u32 * 2).max(2);
    let filter = format!("fps={}/{}:start_time=0,scale={w}:{h}:flags=bicubic", item.fps.num, item.fps.den);
    let mut child = command(Tool::Ffmpeg)
        .args(["-v", "error", "-nostdin", "-y", "-progress", "pipe:1", "-i"])
        .arg(&item.path)
        .args(["-map", "0:V:0", "-an", "-sn", "-dn", "-vf", &filter])
        .args(["-c:v", "libx264", "-preset", "veryfast", "-crf", "20", "-g", "10", "-bf", "0"])
        .args(["-tune", "fastdecode", "-pix_fmt", "yuv420p", "-movflags", "+faststart"])
        .arg(&part)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Cannot run ffmpeg: {e}"))?;
    let mut errors = child.stderr.take().unwrap();
    let log = std::thread::spawn(move || {
        let mut v = Vec::new();
        let _ = errors.read_to_end(&mut v);
        v
    });
    for line in BufReader::new(child.stdout.take().unwrap()).lines().map_while(Result::ok) {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            break;
        }
        if let Some(us) = line.strip_prefix("out_time_us=").and_then(|t| t.parse::<f64>().ok()) {
            progress((us / item.duration_us.max(1) as f64).clamp(0.0, 1.0) as f32);
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let log = log.join().unwrap_or_default();
    if cancel.load(Ordering::Relaxed) || !status.success() {
        let _ = std::fs::remove_file(&part);
        let why = last_lines(&log, 2);
        return Err(if why.is_empty() { "Cancelled".into() } else { why });
    }
    std::fs::rename(&part, target).map_err(|e| e.to_string())
}

/// Source frames where the picture changes completely. A lower `threshold` finds more.
pub fn scene_cuts(item: &MediaItem, from_us: i64, to_us: i64, threshold: f64) -> Result<Vec<i64>, String> {
    let first = item.fps.us_to_frames(from_us + 50);
    let start = ((first as f64 - 0.25) / item.fps.as_f64()).max(0.0);
    let filter = format!(
        "fps={}/{}:start_time=0,scale=320:-2,select='gt(scene,{threshold})',metadata=print:file=-",
        item.fps.num, item.fps.den
    );
    let out = command(Tool::Ffmpeg)
        .args(["-v", "error", "-nostdin", "-ss", &format!("{start:.6}"), "-t"])
        .arg(format!("{:.6}", (to_us - from_us) as f64 / 1e6))
        .arg("-i")
        .arg(&item.path)
        .args(["-map", "0:V:0", "-an", "-vf", &filter, "-f", "null", "-"])
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(last_lines(&out.stderr, 2));
    }
    let text = String::from_utf8_lossy(&out.stdout);
    Ok(text
        .lines()
        .filter_map(|l| l.split("pts_time:").nth(1)?.trim().parse::<f64>().ok())
        .map(|t| first + (t * item.fps.as_f64()).round() as i64)
        .collect())
}
