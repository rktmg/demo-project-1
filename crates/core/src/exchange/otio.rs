// SPDX-License-Identifier: GPL-3.0-or-later
//! OpenTimelineIO (JSON). What the format has no word for travels as metadata of ours, so our
//! own files come back complete; the times of the format itself always win.

use super::*;
use serde_json::{json, Value};

const OWN: &str = "yamaarcut";

fn time(frames: f64, rate: f64) -> Value {
    json!({ "OTIO_SCHEMA": "RationalTime.1", "rate": rate, "value": frames })
}

fn range(start: f64, duration: f64, rate: f64) -> Value {
    json!({ "OTIO_SCHEMA": "TimeRange.1", "start_time": time(start, rate), "duration": time(duration, rate) })
}

fn marker(name: &str, note: &str, frame: i64, color: [u8; 3], rate: f64) -> Value {
    json!({
        "OTIO_SCHEMA": "Marker.2", "name": name, "comment": note, "color": color_name(color),
        "marked_range": range(frame as f64, 0.0, rate),
        "metadata": { OWN: { "color": color } },
    })
}

fn color_name(c: [u8; 3]) -> &'static str {
    let near = [("RED", [220, 70, 60]), ("GREEN", [70, 190, 110]), ("BLUE", [70, 140, 250]), ("YELLOW", [240, 200, 70]), ("PURPLE", [180, 100, 220]), ("CYAN", [70, 200, 210])];
    let far = |b: [i32; 3]| (0..3).map(|i| (c[i] as i32 - b[i]).pow(2)).sum::<i32>();
    near.iter().min_by_key(|n| far(n.1)).unwrap().0
}

fn item(schema: &str, name: &str, source: Value, metadata: Value) -> Value {
    json!({
        "OTIO_SCHEMA": schema, "name": name, "source_range": source, "effects": [], "markers": [], "enabled": true, "color": null,
        "metadata": metadata,
    })
}

pub fn write(p: &Project, t: &Timeline) -> String {
    let r = t.fps.as_f64();
    let mut tracks = stack(p, t, 0);
    tracks["markers"] = t.markers.iter().map(|m| marker(&m.name, &m.note, m.frame, m.color, r)).collect();
    let mut about = t.clone();
    // The tracks stand in the format's own words.
    (about.video, about.audio, about.subtitle, about.markers) = Default::default();
    let v = json!({
        "OTIO_SCHEMA": "Timeline.1", "name": t.name, "global_start_time": time(t.start_timecode as f64, r), "tracks": tracks,
        "metadata": { OWN: serde_json::to_value(&about).unwrap_or(Value::Null) },
    });
    serde_json::to_string_pretty(&v).unwrap_or_default()
}

fn stack(p: &Project, t: &Timeline, depth: usize) -> Value {
    let mut children = Vec::new();
    for (kind, list) in [("Video", &t.video), ("Audio", &t.audio), ("Subtitle", &t.subtitle)] {
        for x in list {
            children.push(track(p, t, x, kind, depth));
        }
    }
    let mut s = item("Stack.1", &t.name, Value::Null, json!({}));
    s["children"] = children.into();
    s
}

fn track(p: &Project, t: &Timeline, x: &Track, kind: &str, depth: usize) -> Value {
    let r = t.fps.as_f64();
    let mut out = Vec::new();
    let mut at = 0;
    for (i, c) in x.clips.iter().enumerate() {
        if c.start > at {
            out.push(item("Gap.1", "", range(0.0, (c.start - at) as f64, r), json!({})));
        }
        if let Some(tr) = c.transition_in {
            let joined = i > 0 && x.clips[i - 1].end() == c.start;
            let (before, after) = if joined { (tr.before_cut(), tr.after_cut()) } else { (0, tr.duration) };
            out.push(transition(tr, before, after, r));
        }
        out.push(clip(p, t, c, depth));
        if let Some(tr) = c.transition_out {
            out.push(transition(tr, tr.duration, 0, r));
        }
        at = c.end();
    }
    let mut about = x.clone();
    about.clips.clear();
    let mut v = item("Track.1", &x.name, Value::Null, json!({ OWN: about }));
    v["kind"] = kind.into();
    v["enabled"] = (x.enabled && !x.muted).into();
    v["children"] = out.into();
    v
}

fn transition(t: Transition, before: i64, after: i64, r: f64) -> Value {
    json!({
        "OTIO_SCHEMA": "Transition.1", "name": t.kind.label(), "transition_type": "SMPTE_Dissolve",
        "in_offset": time(before as f64, r), "out_offset": time(after as f64, r), "metadata": { OWN: t },
    })
}

fn clip(p: &Project, t: &Timeline, c: &Clip, depth: usize) -> Value {
    let r = t.fps.as_f64();
    let from = c.source_in_us as f64 * r / 1e6;
    let source = range(from.round(), c.duration as f64, r);
    let mut about = c.clone();
    (about.transition_in, about.transition_out) = (None, None);
    let meta = json!({ OWN: about });
    let name = match &c.kind {
        ClipKind::Caption(text) => text.as_str(),
        _ => &c.name,
    };
    let mut v = match c.nested_id().and_then(|n| p.timeline_by_id(n)).filter(|_| depth < 8) {
        Some(n) => {
            let mut s = stack(p, n, depth + 1);
            (s["name"], s["source_range"]) = (name.into(), source);
            let mut inner = n.clone();
            (inner.video, inner.audio, inner.subtitle) = Default::default();
            s["metadata"] = json!({ OWN: about, "yamaarcut_timeline": inner });
            s
        }
        None => {
            let mut v = item("Clip.2", name, source, meta);
            let reference = match c.media_id().and_then(|m| p.media_item(m)) {
                Some(m) => {
                    let start = m.fps.frames_to_us(m.start_timecode) as f64 * r / 1e6;
                    v["source_range"]["start_time"] = time((start + from).round(), r);
                    let len = if m.kind == MediaKind::Image { c.duration as f64 } else { m.duration_us as f64 * r / 1e6 };
                    json!({
                        "OTIO_SCHEMA": "ExternalReference.1", "name": m.name, "target_url": to_url(&m.path),
                        "available_range": range(start.round(), len.floor(), r), "available_image_bounds": null, "metadata": {},
                    })
                }
                None => json!({ "OTIO_SCHEMA": "MissingReference.1", "name": c.name, "available_range": null, "available_image_bounds": null, "metadata": {} }),
            };
            v["media_references"] = json!({ "DEFAULT_MEDIA": reference });
            v["active_media_reference_key"] = "DEFAULT_MEDIA".into();
            v
        }
    };
    if c.speed != 1.0 || c.reverse || c.ramp().is_some() {
        let k = c.span_us(c.duration, t.fps) as f64 / t.fps.frames_to_us(c.duration).max(1) as f64;
        v["effects"] = json!([{
            "OTIO_SCHEMA": "LinearTimeWarp.1", "name": "Speed", "effect_name": "LinearTimeWarp",
            "time_scalar": if c.reverse { -k } else { k }, "metadata": {},
        }]);
    }
    v["enabled"] = c.enabled.into();
    v["markers"] = c.markers.iter().map(|m| marker(&m.name, &m.note, m.frame + from.round() as i64, m.color, r)).collect();
    v
}

// ---- reading ------------------------------------------------------------------------------

fn schema(v: &Value) -> &str {
    v["OTIO_SCHEMA"].as_str().unwrap_or("").split('.').next().unwrap_or("")
}

/// Seconds of a `RationalTime`.
fn seconds(v: &Value) -> Option<f64> {
    let r = v["rate"].as_f64().filter(|r| *r > 0.0)?;
    Some(v["value"].as_f64()? / r)
}

/// First rate that anything in the file uses.
fn first_rate(v: &Value) -> Option<f64> {
    match v {
        Value::Object(o) => {
            if schema(v) == "RationalTime" {
                return o.get("rate").and_then(Value::as_f64).filter(|r| *r > 1.0);
            }
            // Times of clips say more than those of media.
            o.get("children").and_then(first_rate).or_else(|| o.values().find_map(first_rate))
        }
        Value::Array(a) => a.iter().find_map(first_rate),
        _ => None,
    }
}

pub fn read(text: &str, d: &mut Desk) -> Result<(), String> {
    let v: Value = serde_json::from_str(text).map_err(|e| format!("Not an OpenTimelineIO file: {e}"))?;
    let list = match schema(&v) {
        "Timeline" => vec![&v],
        "SerializableCollection" => v["children"].as_array().map(|c| c.iter().filter(|c| schema(c) == "Timeline").collect()).unwrap_or_default(),
        _ => return Err("Not an OpenTimelineIO timeline".into()),
    };
    for v in list {
        let own: Option<Timeline> = serde_json::from_value(v["metadata"][OWN].clone()).ok();
        let fps = own.as_ref().map(|o| o.fps).or_else(|| first_rate(&v["tracks"]).map(rate)).unwrap_or(Rational::new(24, 1));
        let mut t = d.timeline(v["name"].as_str().unwrap_or(""), fps, 1920, 1080);
        if let Some(o) = own {
            let (id, name) = (t.id, t.name.clone());
            t = Timeline { id, name, next_id: 1, buses: o.buses.clone(), ..o };
            t.next_id = t.buses.iter().map(|b| b.id + 1).max().unwrap_or(1);
        }
        t.start_timecode = seconds(&v["global_start_time"]).map_or(0, |s| (s * fps.as_f64()).round() as i64);
        fill(d, &mut t, &v["tracks"], 0);
        t.markers = markers(&v["tracks"], fps, 0);
        let id = d.finish(t);
        d.out.timelines.push(id);
    }
    Ok(())
}

fn markers(v: &Value, fps: Rational, from: i64) -> Vec<Marker> {
    let mut out: Vec<Marker> = Vec::new();
    for m in v["markers"].as_array().into_iter().flatten() {
        let frame = (seconds(&m["marked_range"]["start_time"]).unwrap_or(0.0) * fps.as_f64()).round() as i64 - from;
        let color = serde_json::from_value(m["metadata"][OWN]["color"].clone()).unwrap_or(match m["color"].as_str().unwrap_or("") {
            "RED" | "PINK" => [232, 92, 84],
            "GREEN" => [78, 190, 120],
            "YELLOW" | "ORANGE" => [240, 190, 70],
            "PURPLE" | "MAGENTA" => [190, 110, 220],
            "CYAN" => [80, 200, 210],
            _ => [74, 146, 255],
        });
        if frame >= 0 && !out.iter().any(|x| x.frame == frame) {
            let text = |k: &str| m[k].as_str().unwrap_or("").to_string();
            out.push(Marker { frame, name: text("name"), note: text("comment"), color });
        }
    }
    out.sort_by_key(|m| m.frame);
    out
}

/// Puts the tracks of a stack on a timeline.
fn fill(d: &mut Desk, t: &mut Timeline, stack: &Value, depth: usize) {
    for v in stack["children"].as_array().into_iter().flatten() {
        let kind = match v["kind"].as_str() {
            Some("Audio") => TrackKind::Audio,
            Some("Subtitle") => TrackKind::Subtitle,
            _ => TrackKind::Video,
        };
        let r = t.add_track(kind, None);
        let own: Option<Track> = serde_json::from_value(v["metadata"][OWN].clone()).ok();
        let track = t.track_mut(r).unwrap();
        let id = track.id;
        match own {
            Some(o) => *track = Track { id, clips: Vec::new(), ..o },
            None => {
                track.name = v["name"].as_str().unwrap_or("").to_string();
                if v["enabled"] == false {
                    if kind == TrackKind::Audio { track.muted = true } else { track.enabled = false }
                }
            }
        }
        // A clip may also stand in the stack without a track.
        let single = [v.clone()];
        let children = if schema(v) == "Track" { v["children"].as_array().map(|c| c.as_slice()).unwrap_or(&[]) } else { &single[..] };
        let locked = std::mem::take(&mut t.track_mut(r).unwrap().locked);
        row(d, t, r, children, depth);
        t.track_mut(r).unwrap().locked = locked;
    }
}

fn row(d: &mut Desk, t: &mut Timeline, r: TrackRef, children: &[Value], depth: usize) {
    let f = t.fps.as_f64();
    let mut at = 0.0f64;
    let mut joins = Vec::new();
    let mut clips = Vec::new();
    for v in children {
        match schema(v) {
            "Transition" => {
                let part = |k: &str| (seconds(&v[k]).unwrap_or(0.0) * f).round() as i64;
                joins.push((at.round() as i64, part("in_offset"), part("out_offset"), v));
                continue;
            }
            "Gap" => {
                at += seconds(&v["source_range"]["duration"]).unwrap_or(0.0) * f;
                continue;
            }
            _ => {}
        }
        let length = length(v) * f;
        let (start, end) = (at.round() as i64, (at + length).round() as i64);
        at += length;
        if end > start {
            if let Some(c) = one(d, t, r.kind, v, start, end - start, depth) {
                clips.push(c);
            }
        }
    }
    d.put(t, r, clips);
    for (cut, before, after, v) in joins {
        let own: Option<Transition> = serde_json::from_value(v["metadata"][OWN].clone()).ok();
        let kind = own.map_or(TransitionKind::CrossDissolve, |o| o.kind);
        let done = join(t, r, cut, kind, before, after);
        if let (true, Some(o)) = (done, own) {
            for c in t.track(r).unwrap().clips.iter().filter(|c| c.start == cut || c.end() == cut).map(|c| c.id).collect::<Vec<_>>() {
                let c = t.clip_mut(c).unwrap();
                let x = if c.start == cut { &mut c.transition_in } else { &mut c.transition_out };
                if let Some(x) = x.as_mut().filter(|x| x.duration == o.duration) {
                    *x = o;
                }
            }
        }
    }
}

/// Length of an item in seconds.
fn length(v: &Value) -> f64 {
    if let Some(s) = seconds(&v["source_range"]["duration"]) {
        return s;
    }
    match schema(v) {
        "Stack" => v["children"].as_array().into_iter().flatten().map(length).fold(0.0, f64::max),
        "Track" => v["children"].as_array().into_iter().flatten().filter(|c| schema(c) != "Transition").map(length).sum(),
        _ => seconds(&reference(v)["available_range"]["duration"]).unwrap_or(0.0),
    }
}

/// The media a clip uses, in the old and the new form.
fn reference(v: &Value) -> &Value {
    let key = v["active_media_reference_key"].as_str().unwrap_or("DEFAULT_MEDIA");
    if v["media_references"][key].is_object() { &v["media_references"][key] } else { &v["media_reference"] }
}

fn one(d: &mut Desk, t: &Timeline, kind: TrackKind, v: &Value, start: i64, duration: i64, depth: usize) -> Option<Clip> {
    let name = v["name"].as_str().unwrap_or("").to_string();
    let own: Option<Clip> = serde_json::from_value(v["metadata"][OWN].clone()).ok();
    let from = seconds(&v["source_range"]["start_time"]);
    let mut c = match schema(v) {
        "Stack" | "Track" if depth < 8 => {
            let about: Option<Timeline> = serde_json::from_value(v["metadata"]["yamaarcut_timeline"].clone()).ok();
            let mut n = d.timeline(&name, t.fps, t.width, t.height);
            let id = n.id;
            if let Some(a) = about {
                n = Timeline { id, next_id: a.buses.iter().map(|b| b.id + 1).max().unwrap_or(1), ..a };
            } else {
                n.kind = TimelineKind::Compound;
            }
            if schema(v) == "Stack" {
                fill(d, &mut n, v, depth + 1);
            } else {
                let r = n.add_track(kind, None);
                row(d, &mut n, r, v["children"].as_array().map(|c| c.as_slice()).unwrap_or(&[]), depth + 1);
            }
            // The picture and the sound of a compound clip bring the same insides twice.
            let same = d.p.timelines.iter().find(|x| x.kind == n.kind && x.name == n.name && Timeline { id: n.id, ..(*x).clone() } == {
                let mut m = n.clone();
                for k in [TrackKind::Video, TrackKind::Audio] {
                    if m.tracks(k).is_empty() {
                        m.add_track(k, None);
                    }
                }
                super::link(&mut m);
                m
            });
            let id = same.map(|s| s.id).unwrap_or_else(|| d.finish(n));
            let mut c = Clip::new(ClipKind::Nested { timeline: id }, name.clone(), start, duration);
            c.source_duration_us = t.fps.frames_to_us(d.p.timeline_by_id(id).unwrap().duration().max(duration));
            c
        }
        _ => {
            let m = reference(v);
            let first = seconds(&m["available_range"]["start_time"]).unwrap_or(0.0);
            match (&own, m["target_url"].as_str()) {
                (Some(o), None) => o.clone(),
                (_, url) => {
                    let path = url.map_or_else(|| PathBuf::from(if name.is_empty() { "unknown" } else { &name }), from_url);
                    if url.is_none() {
                        d.note(format!("“{name}” names no media file"));
                    }
                    let len = seconds(&m["available_range"]["duration"]).unwrap_or(0.0);
                    let audio = kind == TrackKind::Audio;
                    let id = d.media(&path, |i| {
                        i.duration_us = (len * 1e6) as i64;
                        i.fps = t.fps;
                        (i.width, i.height) = (t.width, t.height);
                        (i.has_audio, i.channels) = (i.kind != MediaKind::Image, 2);
                        if audio && i.kind == MediaKind::Image {
                            i.kind = MediaKind::Audio;
                        }
                    });
                    media_clip(id, &name, start, duration, ((from.unwrap_or(first) - first) * 1e6).round() as i64)
                }
            }
        }
    };
    if schema(v) == "Stack" {
        c.source_in_us = (from.unwrap_or(0.0) * 1e6).round() as i64;
    }
    for e in v["effects"].as_array().into_iter().flatten() {
        match (schema(e), e["time_scalar"].as_f64()) {
            ("LinearTimeWarp", Some(k)) if k != 0.0 => {
                (c.speed, c.reverse) = (k.abs().clamp(0.01, 100.0), k < 0.0);
            }
            ("FreezeFrame", _) => d.note("Freeze frames are taken over as slow motion"),
            _ => d.note(format!("The effect “{}” is not known", e["effect_name"].as_str().or(e["name"].as_str()).unwrap_or("?"))),
        }
    }
    if let Some(o) = own {
        // Exact to the microsecond, where the frames agree.
        let near = (o.source_in_us - c.source_in_us).abs() <= t.fps.frames_to_us(1);
        let source = if near { o.source_in_us } else { c.source_in_us };
        let speed = if o.params.anim(crate::ParamId::Speed).is_some() || (o.speed - c.speed).abs() < 1e-3 { o.speed } else { c.speed };
        c = Clip { id: 0, link: 0, kind: c.kind.clone(), start, duration, source_in_us: source, source_duration_us: c.source_duration_us, speed, reverse: c.reverse, ..o };
    } else {
        c.markers = markers(v, t.fps, (from.unwrap_or(0.0) * t.fps.as_f64()).round() as i64);
    }
    (c.start, c.duration) = (start, duration);
    c.enabled = v["enabled"] != false;
    Some(c)
}
