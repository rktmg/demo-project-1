// SPDX-License-Identifier: GPL-3.0-or-later
use crate::tools::{command, last_lines, Tool};
use serde_json::Value;
use std::path::Path;
use yc_core::time::parse_timecode_of;
use yc_core::{MediaItem, MediaKind, Rational};

fn rate(v: &Value) -> Option<Rational> {
    let (n, d) = v.as_str()?.split_once('/')?;
    let r = Rational::new(n.parse().ok()?, d.parse().ok()?);
    r.is_valid().then_some(r)
}

/// The frame rate a file is read at. Phones write variable rates whose nominal rate is
/// nonsense; those get the standard rate next to their average.
fn frame_rate(nominal: Option<Rational>, average: Option<Rational>) -> Rational {
    const STANDARD: [Rational; 11] = [
        Rational::new(24000, 1001),
        Rational::new(24, 1),
        Rational::new(25, 1),
        Rational::new(30000, 1001),
        Rational::new(30, 1),
        Rational::new(48, 1),
        Rational::new(50, 1),
        Rational::new(60000, 1001),
        Rational::new(60, 1),
        Rational::new(120, 1),
        Rational::new(15, 1),
    ];
    let near = |a: f64, b: f64| (a / b - 1.0).abs();
    let avg = average.or(nominal).unwrap_or(Rational::new(25, 1));
    if let Some(n) = nominal {
        if n.as_f64() <= 240.0 && near(n.as_f64(), avg.as_f64()) < 0.02 {
            return n;
        }
    }
    let best = STANDARD
        .into_iter()
        .min_by(|a, b| near(a.as_f64(), avg.as_f64()).total_cmp(&near(b.as_f64(), avg.as_f64())))
        .unwrap();
    if near(best.as_f64(), avg.as_f64()) < 0.03 || avg.as_f64() > 240.0 { best } else { avg }
}

/// Bits per channel, from the name of the pixel format.
fn depth(v: &Value) -> u8 {
    let name = v["pix_fmt"].as_str().unwrap_or("");
    let bits = |b: &str| name.contains(&format!("p{b}")) || name.ends_with(&format!("{b}le")) || name.ends_with(&format!("{b}be"));
    if name.contains("f32") || bits("16") || name.contains("rgb48") || name.contains("rgba64") {
        16
    } else if bits("12") {
        12
    } else if bits("10") {
        10
    } else {
        8
    }
}

/// Reads what the editor needs to know about a file. The item has no id yet.
pub fn probe(path: &Path) -> Result<MediaItem, String> {
    let shown = path.display();
    let out = command(Tool::Ffprobe)
        .args(["-v", "error", "-of", "json", "-show_format", "-show_streams"])
        .arg(path)
        .output()
        .map_err(|e| format!("Cannot run ffprobe ({e}). Install FFmpeg first."))?;
    if !out.status.success() {
        return Err(format!("{shown}: {}", last_lines(&out.stderr, 1)));
    }
    let json: Value = serde_json::from_slice(&out.stdout).map_err(|e| format!("{shown}: {e}"))?;
    let empty = Vec::new();
    let streams = json["streams"].as_array().unwrap_or(&empty);
    let of = |kind: &str| {
        streams.iter().find(|s| {
            s["codec_type"] == kind && s["disposition"]["attached_pic"].as_i64() != Some(1)
        })
    };
    let (video, audio) = (of("video"), of("audio"));
    let seconds = |v: &Value| v.as_str().and_then(|s| s.parse::<f64>().ok()).filter(|s| *s > 0.0);
    let format = json["format"]["format_name"].as_str().unwrap_or("");
    let codec = |s: &Value| s["codec_name"].as_str().unwrap_or("?").to_string();
    let duration = seconds(&json["format"]["duration"])
        .or_else(|| streams.iter().filter_map(|s| seconds(&s["duration"])).reduce(f64::max));

    let mut item = MediaItem::stub(path.to_path_buf(), MediaKind::Audio);
    item.duration_us = (duration.unwrap_or(0.0) * 1e6).round() as i64;
    item.has_audio = audio.is_some();
    item.channels = audio.and_then(|a| a["channels"].as_u64()).unwrap_or(0) as u32;
    if let Some(v) = video {
        let (mut w, mut h) =
            (v["width"].as_f64().unwrap_or(0.0), v["height"].as_f64().unwrap_or(0.0));
        if w < 1.0 || h < 1.0 {
            return Err(format!("{shown}: the picture has no size"));
        }
        item.bt601 = match v["color_space"].as_str() {
            Some("smpte170m" | "bt470bg") => true,
            Some("bt709") => false,
            // Not marked: small pictures are SD video.
            _ => h < 720.0,
        };
        if let Some((n, d)) = v["sample_aspect_ratio"].as_str().and_then(|s| s.split_once(':')) {
            if let (Ok(n), Ok(d)) = (n.parse::<f64>(), d.parse::<f64>()) {
                if n > 0.0 && d > 0.0 {
                    w *= n / d;
                }
            }
        }
        let turn = v["side_data_list"]
            .as_array()
            .and_then(|l| l.iter().find_map(|s| s["rotation"].as_f64()))
            .unwrap_or(0.0);
        if (turn.abs() % 180.0 - 90.0).abs() < 1.0 {
            std::mem::swap(&mut w, &mut h);
        }
        item.width = w.round() as u32;
        item.height = h.round() as u32;
        item.fps = frame_rate(rate(&v["r_frame_rate"]), rate(&v["avg_frame_rate"]));
        let still = format.ends_with("_pipe") || format == "image2" || duration.is_none();
        item.kind = if still { MediaKind::Image } else { MediaKind::Video };
        if still {
            item.duration_us = 0;
            item.has_audio = false;
        }
        item.codec = codec(v);
        item.depth = depth(v);
        let format = v["pix_fmt"].as_str().unwrap_or("");
        item.alpha = ["yuva", "rgba", "bgra", "argb", "abgr", "gbrap", "ya8", "ya16", "pal8", "vuya", "ayuv"].iter().any(|a| format.starts_with(a));
        item.space = match v["color_transfer"].as_str() {
            Some("smpte2084") => 3,
            Some("arib-std-b67") => 4,
            _ => 0,
        };
        let tag = |s: &Value| s["tags"]["timecode"].as_str().map(String::from);
        let tc = tag(v).or_else(|| tag(&json["format"])).or_else(|| streams.iter().find_map(tag));
        if let Some(tc) = tc {
            item.start_timecode = parse_timecode_of(&tc, item.fps, tc.contains(';')).unwrap_or(0);
        }
    } else if let Some(a) = audio {
        item.codec = codec(a);
        if item.duration_us == 0 {
            return Err(format!("{shown}: the file has no length"));
        }
    } else {
        return Err(format!("{shown}: no picture or sound in this file"));
    }
    Ok(item)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pixel_formats_tell_their_depth() {
        let d = |n: &str| depth(&serde_json::json!({ "pix_fmt": n }));
        assert_eq!((d("yuv420p"), d("yuv422p10le"), d("p010le"), d("yuv444p12le"), d("rgba64be"), d("nv12")), (8, 10, 10, 12, 16, 8));
        assert_eq!((d("yuv410p"), d("gbrpf32le"), d("gray16le")), (8, 16, 16));
    }

    #[test]
    fn odd_rates_become_usable_ones() {
        let r = |n, d| Some(Rational::new(n, d));
        assert_eq!(frame_rate(r(30000, 1001), r(30000, 1001)), Rational::new(30000, 1001));
        assert_eq!(frame_rate(r(90000, 1), r(2987, 100)), Rational::new(30000, 1001));
        assert_eq!(frame_rate(r(12, 1), r(12, 1)), Rational::new(12, 1));
        assert_eq!(frame_rate(None, None), Rational::new(25, 1));
    }
}
