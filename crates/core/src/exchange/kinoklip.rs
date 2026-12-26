// SPDX-License-Identifier: GPL-3.0-or-later
//! Projects of Kinoklip (`.kkproj`, JSON). Written from the documented file format. Clips,
//! tracks, titles, grades, effects and the mixer are taken over as far as this program has the
//! same thing; names decide what is the same.

use super::*;
use crate::audiofx::{Auto, BusSend};
use crate::effects::{Control, EffectParam};
use crate::grade::Grade;
use crate::{Anim, AudioFx, AudioFxKind, Curve, Effect, EffectKind, Generator, GeneratorKind, Interp, Key, ParamId};
use serde_json::Value;

/// A name without what differs between spellings.
pub(super) fn plain(t: &str) -> String {
    t.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

pub(super) fn text(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or("").to_string()
}

fn int(v: &Value, k: &str) -> i64 {
    v[k].as_i64().or(v[k].as_f64().map(|f| f as i64)).unwrap_or(0)
}

pub(super) fn on(v: &Value, k: &str, default: bool) -> bool {
    v[k].as_bool().unwrap_or(default)
}

fn fps(v: &Value) -> Option<Rational> {
    let r = Rational::new(int(v, "num"), int(v, "den"));
    r.is_valid().then_some(r)
}

/// `#AARRGGBB` or `#RRGGBB`.
pub(super) fn color(v: &Value) -> Option<[u8; 4]> {
    let t = v.as_str().or(v["color"].as_str())?.strip_prefix('#')?;
    let n = u32::from_str_radix(t, 16).ok()?;
    let [a, r, g, b] = n.to_be_bytes();
    Some([r, g, b, if t.len() == 8 { a } else { 255 }])
}

fn anim(v: &Value) -> Anim {
    let list: Vec<&Value> = v["keys"].as_array().into_iter().flatten().collect();
    let mut a = Anim::new(v["base"].as_f64().unwrap_or(0.0));
    let at = |k: &Value| (int(k, "frame") as f64, k["value"].as_f64().unwrap_or(0.0));
    let mut keys: Vec<(&Value, (f64, f64))> = list.iter().map(|k| (*k, at(k))).collect();
    keys.sort_by(|a, b| a.1 .0.total_cmp(&b.1 .0));
    keys.dedup_by_key(|k| k.1 .0 as i64);
    // How steep a smooth key is: along the line between its neighbours, level at the ends and
    // where the movement turns.
    let slope = |i: usize| {
        let (Some(p), Some(n)) = (i.checked_sub(1).and_then(|i| keys.get(i)), keys.get(i + 1)) else { return 0.0 };
        let (p, k, n) = (p.1, keys[i].1, n.1);
        if (k.1 - p.1) * (n.1 - k.1) <= 0.0 { 0.0 } else { (n.1 - p.1) / (n.0 - p.0) }
    };
    for (i, (k, p)) in keys.iter().enumerate() {
        let interp = match keys.get(i + 1) {
            _ if on(k, "hold", false) => Interp::Hold,
            None => Interp::Linear,
            Some((next, q)) => {
                let (len, change) = (q.0 - p.0, q.1 - p.1);
                // A handle's length and height as parts of the segment.
                let handle = |h: &Value, which: usize| {
                    let mode = h.as_str().or(h["mode"].as_str()).unwrap_or("linear");
                    let third = 1.0 / 3.0;
                    let rise = |v: f64| if change.abs() < 1e-9 { 0.0 } else { v / change };
                    match mode {
                        "ease" => (third, 0.0),
                        "smooth" => (third, rise(slope(which) * len * third)),
                        "free" => {
                            let t = h["dt"].as_f64().unwrap_or(len / 3.0).max(1e-3);
                            // Too long ones are cut and keep their slope.
                            let cut = (len / t).min(1.0);
                            (t * cut / len, rise(h["dv"].as_f64().unwrap_or(0.0) * cut))
                        }
                        _ => (third, third),
                    }
                };
                let (o, n) = (handle(&k["out"], i), handle(&next["in"], i + 1));
                Interp::with_handles([o.0, o.1, 1.0 - n.0, 1.0 - n.1])
            }
        };
        a.keys.push(Key { frame: p.0 as i64, value: p.1, interp });
    }
    a
}

pub(super) fn value(set: &Value, k: &str) -> Option<Anim> {
    set["values"][k].is_object().then(|| anim(&set["values"][k]))
}

pub(super) fn scaled(mut a: Anim, k: f64) -> Anim {
    a.base *= k;
    a.keys.iter_mut().for_each(|x| x.value *= k);
    a
}

pub fn read(json: &str, d: &mut Desk) -> Result<(), String> {
    let root: Value = serde_json::from_str(json).map_err(|e| format!("Not a Kinoklip project: {e}"))?;
    if !root["formatVersion"].is_number() {
        return Err("Not a Kinoklip project".into());
    }
    let mut media: HashMap<String, Id> = HashMap::new();
    let bins: HashMap<String, String> = root["mediaPool"]["bins"].as_array().into_iter().flatten().map(|b| (text(b, "id"), text(b, "name"))).collect();
    for m in root["mediaPool"]["items"].as_array().into_iter().flatten() {
        if !m["path"].is_string() || m["kind"] == "subtitle" {
            continue;
        }
        let info = &m["info"];
        let path = PathBuf::from(text(m, "path"));
        let id = d.media(&path, |i| {
            i.kind = match (on(info, "isStillImage", false), on(info, "hasVideo", true)) {
                (true, _) => MediaKind::Image,
                (_, true) => MediaKind::Video,
                _ => MediaKind::Audio,
            };
            i.duration_us = int(info, "durationUs");
            let size = |a: &str, b: &str| if int(info, a) > 0 { int(info, a) as u32 } else { int(info, b) as u32 };
            (i.width, i.height) = (size("displayWidth", "width"), size("displayHeight", "height"));
            i.fps = fps(&info["frameRate"]).unwrap_or(i.fps);
            (i.has_audio, i.channels) = (on(info, "hasAudio", false), int(info, "audioChannels") as u32);
            i.codec = text(info, if i.kind == MediaKind::Audio { "audioCodec" } else { "videoCodec" });
        });
        let relative = text(m, "relativePath");
        if let Some(i) = d.p.media.iter_mut().find(|x| x.id == id) {
            let mut x = (**i).clone();
            x.name = text(m, "name");
            x.bin = bins.get(&text(m, "binId")).cloned().unwrap_or_default();
            x.relative = (!relative.is_empty()).then(|| relative.into());
            *i = shared(x);
        }
        media.insert(text(m, "id"), id);
    }
    let old = [root["timeline"].clone()];
    let list: &[Value] = match root["timelines"].as_array() {
        Some(l) => l,
        None => &old,
    };
    // Timelines may show each other, so all of them get their number first.
    let mut uids: HashMap<i64, Id> = HashMap::new();
    for t in list {
        uids.insert(int(t, "uid"), d.p.new_id());
    }
    let active = int(&root, "activeTimeline");
    let size = &root["project"];
    let mut made = Vec::new();
    for v in list {
        let rate = fps(&v["fps"]).or_else(|| fps(&size["fps"])).unwrap_or(Rational::new(24, 1));
        let side = |k: &str, d: i64| (if int(v, k) > 0 { int(v, k) } else if int(size, k) > 0 { int(size, k) } else { d }) as u32;
        let mut t = d.timeline(&text(v, "name"), rate, side("width", 1920), side("height", 1080));
        t.id = uids[&int(v, "uid")];
        t.kind = match (on(v, "multicam", false), on(v, "compound", false)) {
            (true, _) => TimelineKind::Multicam,
            (_, true) => TimelineKind::Compound,
            _ => TimelineKind::Normal,
        };
        t.start_timecode = int(v, "startTimecode");
        t.blanking = v["outputBlanking"].as_f64().unwrap_or(0.0) as f32;
        let mark = |k: &str| Some(int(v, k)).filter(|f| *f >= 0 && v[k].is_number());
        (t.mark_in, t.mark_out) = (mark("markIn"), mark("markOut").map(|f| f + 1));
        t.markers = markers(&v["markers"]);
        let buses = mixer(&v["mixer"], &mut t);
        let mut tracks: HashMap<i64, Id> = HashMap::new();
        for (key, kind) in [("videoTracks", TrackKind::Video), ("audioTracks", TrackKind::Audio), ("subtitleTracks", TrackKind::Subtitle)] {
            for x in v[key].as_array().into_iter().flatten() {
                let r = t.add_track(kind, None);
                tracks.insert(int(x, "id"), t.track(r).unwrap().id);
                let mut joins = Vec::new();
                let mut clips = Vec::new();
                for c in x["clips"].as_array().into_iter().flatten() {
                    let c2 = clip(d, &t, c, kind, &media, &uids);
                    joins.push((c2.start, c2.end(), c["transitionIn"].clone(), c["transitionOut"].clone()));
                    clips.push(c2);
                }
                d.put(&mut t, r, clips);
                for (a, b, i, o) in joins {
                    for (cut, head, v) in [(a, true, i), (b, false, o)] {
                        if v.is_object() {
                            transition(d, &mut t, r, cut, head, &v);
                        }
                    }
                }
                let style = x["subtitleStyle"].is_object().then(|| Box::new(title(&x["subtitleStyle"], Title::caption())));
                let track = t.track_mut(r).unwrap();
                track.name = text(x, "name");
                (track.enabled, track.locked) = (on(x, "enabled", true), on(x, "locked", false));
                (track.muted, track.solo) = (on(x, "muted", false), on(x, "solo", false));
                (track.auto_select, track.sync_lock) = (on(x, "autoSelect", true), on(x, "syncLock", true));
                track.height = if int(x, "height") > 0 { int(x, "height").clamp(26, 300) as f32 } else { 0.0 };
                if kind == TrackKind::Audio {
                    strip(d, track, &x["mix"], &buses);
                }
                if kind == TrackKind::Subtitle {
                    track.style = style;
                }
            }
        }
        side_chains(&mut t, v, &tracks);
        if v["grade"].is_object() {
            t.grade = grade(&v["grade"]);
        }
        let normal = t.kind == TimelineKind::Normal;
        let id = d.finish(t);
        if normal {
            // The one that was open comes first.
            let at = if int(v, "uid") == active { 0 } else { made.len() };
            made.insert(at, id);
        }
    }
    // Nested clips learn how long their insides are.
    let lengths: HashMap<Id, i64> = d.p.timelines.iter().map(|t| (t.id, t.fps.frames_to_us(t.duration()))).collect();
    for t in d.p.timelines.iter_mut().filter(|t| uids.values().any(|u| *u == t.id)) {
        let rate = t.fps;
        for c in t.all_tracks_mut().flat_map(|t| &mut t.clips) {
            if let Some(len) = c.nested_id().and_then(|n| lengths.get(&n)) {
                let c = Arc::make_mut(c);
                c.source_duration_us = (*len).max(c.source_in_us + c.span_us(c.duration, rate));
            }
        }
    }
    d.out.timelines = made;
    Ok(())
}

fn markers(v: &Value) -> Vec<Marker> {
    let one = |m: &Value| {
        let c = color(&m["color"]).unwrap_or([74, 146, 255, 255]);
        Marker { frame: int(m, "frame").max(0), name: text(m, "name"), note: text(m, "note"), color: [c[0], c[1], c[2]] }
    };
    let mut out: Vec<Marker> = v.as_array().into_iter().flatten().map(one).collect();
    out.sort_by_key(|m| m.frame);
    out.dedup_by_key(|m| m.frame);
    out
}

fn clip(d: &mut Desk, t: &Timeline, v: &Value, kind: TrackKind, media: &HashMap<String, Id>, uids: &HashMap<i64, Id>) -> Clip {
    let name = text(v, "name");
    let what = match v["kind"].as_str().unwrap_or("media") {
        "title" => ClipKind::Title(title(&v["title"], Title::presets()[0].1.clone())),
        "solid" => ClipKind::Solid(color(&v["solidColor"]).map_or([0, 0, 0], |c| [c[0], c[1], c[2]])),
        "adjustment" => ClipKind::Adjustment,
        "subtitle" => ClipKind::Caption(v["title"]["statics"]["text"].as_str().unwrap_or(&name).to_string()),
        "generator" => {
            let id = text(v, "generator");
            let found = GeneratorKind::ALL.iter().find(|g| plain(g.label()) == plain(&id));
            match found {
                Some(g) => {
                    let mut g = Generator::new(*g);
                    let kind = g.kind;
                    values(kind.params(), &mut g.values, &v["title"]);
                    ClipKind::Generator(g)
                }
                None => {
                    d.note(format!("The generator “{id}” became a solid color"));
                    ClipKind::Solid([90, 90, 90])
                }
            }
        }
        "nested" => match uids.get(&int(v, "nestedUid")) {
            Some(id) => ClipKind::Nested { timeline: *id },
            None => ClipKind::Solid([0, 0, 0]),
        },
        _ => match media.get(&text(v, "mediaId")) {
            Some(id) => ClipKind::Media { media: *id },
            None => ClipKind::Media { media: d.media(Path::new(if name.is_empty() { "unknown" } else { &name }), |_| ()) },
        },
    };
    let mut c = Clip::new(what, name, int(v, "start"), int(v, "duration"));
    c.enabled = on(v, "enabled", true);
    c.link = int(v, "linkGroup").max(0) as Id;
    c.source_in_us = int(v, "sourceInUs").max(0);
    c.source_duration_us = int(v, "sourceDurationUs").max(0);
    c.color = color(&v["label"]).map(|c| [c[0], c[1], c[2]]);
    c.angle = Some(int(v, "multicamAngle")).filter(|a| *a >= 0 && v["multicamAngle"].is_number()).map(|a| a as usize);
    (c.fade_in, c.fade_out) = (int(v, "fadeIn").max(0), int(v, "fadeOut").max(0));
    c.limit_fades();
    c.markers = markers(&v["markers"]);
    let r = &v["retime"];
    if r.is_object() {
        let speed = r["speed"].as_f64().unwrap_or(1.0);
        c.speed = speed.abs().clamp(0.01, 100.0);
        c.reverse = speed < 0.0;
        c.tape = !on(r, "pitchCorrection", true);
        if c.reverse {
            // There the first frame shown is named, here the earliest one.
            c.source_in_us = (c.source_in_us - c.span_us((c.duration - 1).max(0), t.fps)).max(0);
        }
        if let Some(a) = value(&r["curve"], "retimeFrame").filter(|a| a.keys.len() > 1) {
            // A curve of positions; the slope between two points is the speed.
            let mut ramp = Anim::new(100.0);
            for w in a.keys.windows(2) {
                let k = (w[1].value - w[0].value) / (w[1].frame - w[0].frame) as f64;
                if !(0.05..=10.0).contains(&k) {
                    d.note(format!("“{}”: a freeze or a turn in the speed curve became slow motion", c.name));
                }
                ramp.keys.push(Key { frame: w[0].frame, value: (k * 100.0).clamp(5.0, 1000.0), interp: Interp::Hold });
            }
            (c.speed, c.reverse) = (1.0, false);
            c.params.modify(ParamId::Speed, |x| *x = ramp);
        }
        c.between = match r["process"].as_str() {
            Some("blend" | "frameBlend" | "frame_blend") => Between::Blend,
            Some("opticalFlow" | "optical_flow" | "flow") => Between::Flow,
            _ => Between::Nearest,
        };
    }
    let place = &v["transform"];
    use ParamId::*;
    let size = c.media_id().map(|m| d.item(m)).map_or((t.width, t.height), |m| (m.width.max(1), m.height.max(1)));
    for (k, id, f) in [
        ("posX", PosX, 1.0),
        ("posY", PosY, 1.0),
        ("zoomX", ZoomX, 1.0),
        ("zoomY", ZoomY, 1.0),
        ("rotation", Rotation, 1.0),
        ("anchorX", AnchorX, 1.0),
        ("anchorY", AnchorY, 1.0),
        ("opacity", Opacity, 1.0),
        // Pixels of the source there, percent here.
        ("cropL", CropL, 100.0 / size.0 as f64),
        ("cropR", CropR, 100.0 / size.0 as f64),
        ("cropT", CropT, 100.0 / size.1 as f64),
        ("cropB", CropB, 100.0 / size.1 as f64),
    ] {
        if let Some(a) = value(place, k) {
            c.params.modify(id, |x| *x = scaled(a, f));
        }
    }
    let s = &place["statics"];
    (c.flip_h, c.flip_v) = (on(s, "flipH", false), on(s, "flipV", false));
    if let Some(m) = s["compositeMode"].as_str() {
        match BlendMode::ALL.iter().find(|b| plain(b.label()) == plain(m)) {
            Some(b) => c.blend = *b,
            None => d.note(format!("The composite mode “{m}” is not known")),
        }
    }
    if on(s, "dynamicZoom", false) {
        let at = |x: &str, y: &str, z: &str, d: f64| {
            let v = |k: &str, d: f64| place["values"][k]["base"].as_f64().unwrap_or(d) as f32;
            [v(x, 0.5), v(y, 0.5), v(z, d)]
        };
        c.zoom_move = Some(ZoomMove {
            from: at("dynamicZoomStartX", "dynamicZoomStartY", "dynamicZoomStartSize", 1.0),
            to: at("dynamicZoomEndX", "dynamicZoomEndY", "dynamicZoomEndSize", 0.8),
            ease: if s["dynamicZoomEase"].as_str().is_some_and(|e| e != "linear") { Interp::EaseInOut } else { Interp::Linear },
        });
    }
    if kind == TrackKind::Audio {
        for (k, id) in [("volumeDb", Volume), ("pan", Pan), ("pitchSemitones", Pitch)] {
            if let Some(a) = value(&v["audio"], k) {
                c.params.modify(id, |x| *x = a);
            }
        }
    }
    for e in v["effects"].as_array().into_iter().flatten() {
        let id = text(e, "type");
        if kind == TrackKind::Audio {
            if let Some(f) = audio_effect(e) {
                c.audio_fx.push(f);
                continue;
            }
        } else if let Some(k) = effect_kind(&id) {
            let mut x = Effect::new(k);
            x.enabled = on(e, "enabled", true);
            values(k.params(), &mut x.values, &e["params"]);
            c.effects.push(x);
            continue;
        }
        d.note(format!("The effect “{id}” is not known"));
    }
    if v["grade"].is_object() {
        c.grade = grade(&v["grade"]);
    }
    if kind == TrackKind::Video {
        let mut g = super::graphs::graph(d, &v["composition"], t, media);
        if v["masks"].is_array() {
            g = super::graphs::masks(d, &v["masks"], size, g);
        }
        c.comp = g.map(Arc::new);
    }
    if v["stabilization"].is_object() {
        d.note("Stabilization data is not taken over");
    }
    c
}

pub(super) fn effect_kind(id: &str) -> Option<EffectKind> {
    let id = match id {
        "pixelate" => "Mosaic",
        "pencil_sketch" => "Pencil Sketch",
        "box_blur" => "Gaussian Blur",
        "unsharp_mask" => "Sharpen",
        "scanlines" => "CRT Screen",
        "twirl" => "Swirl",
        "bulge_pinch" => "Bulge and Pinch",
        "mirror_split" => "Mirror",
        "bloom" => "Glow",
        "tilt_shift" => "Tilt-Shift",
        "black_white" => "Black and White",
        "stroke" => "Outline",
        "analog_damage" => "VHS",
        "digital_glitch" => "Glitch",
        id => id,
    };
    EffectKind::ALL.iter().find(|k| plain(k.label()) == plain(id)).copied()
}

/// Takes over the values whose names agree. Percent become parts where ours are parts.
pub(super) fn values(params: &'static [EffectParam], out: &mut [Anim], set: &Value) {
    let find = |label: &str| {
        let l = plain(label);
        set["values"].as_object().into_iter().flatten().find(|(k, _)| plain(k) == l).map(|x| anim(x.1))
    };
    for (i, p) in params.iter().enumerate() {
        match p.control {
            Control::Color => {
                let c = set["statics"].as_object().into_iter().flatten().find(|(k, _)| plain(k) == plain(p.label)).and_then(|x| color(x.1));
                if let Some(c) = c {
                    (0..3).for_each(|k| out[i + k] = Anim::new(c[k] as f64 / 255.0));
                }
            }
            Control::Point => {
                for (k, axis) in ["X", "Y"].iter().enumerate() {
                    if let Some(a) = find(&format!("{}{axis}", p.label)) {
                        let most = a.keys.iter().map(|k| k.value).fold(a.base, f64::max);
                        out[i + k] = scaled(a, if most > 2.0 { 0.01 } else { 1.0 });
                    }
                }
            }
            Control::Toggle => {
                if let Some(b) = set["statics"].as_object().into_iter().flatten().find(|(k, _)| plain(k) == plain(p.label)).and_then(|x| x.1.as_bool()) {
                    out[i] = Anim::new(b as u8 as f64);
                }
            }
            Control::Part | Control::Choice(_) => {}
            _ => {
                if let Some(a) = find(p.label) {
                    let most = a.keys.iter().map(|k| k.value.abs()).fold(a.base.abs(), f64::max);
                    let mut a = scaled(a, if p.max <= 4.0 && most > p.max { 0.01 } else { 1.0 });
                    a.base = a.base.clamp(p.min, p.max);
                    a.keys.iter_mut().for_each(|k| k.value = k.value.clamp(p.min, p.max));
                    out[i] = a;
                }
            }
        }
    }
}

fn transition(d: &mut Desk, t: &mut Timeline, r: TrackRef, cut: i64, head: bool, v: &Value) {
    let id = text(v, "type");
    let known = match id.as_str() {
        "dip_to_color" => Some(TransitionKind::DipToBlack),
        "additive_dissolve" | "non_additive_dissolve" | "smooth_cut" => Some(TransitionKind::CrossDissolve),
        _ => TransitionKind::VIDEO.iter().find(|k| plain(k.label()) == plain(&id)).copied(),
    };
    let kind = match (r.kind, known) {
        (TrackKind::Audio, _) => if id.contains("linear") || id.contains("0") { TransitionKind::LinearFade } else { TransitionKind::CrossFade },
        (_, Some(k)) => k,
        _ => {
            d.note(format!("The transition “{id}” became a dissolve"));
            TransitionKind::CrossDissolve
        }
    };
    let duration = int(v, "duration").max(2);
    let clip = t.track(r).unwrap().clips.iter().find(|c| if head { c.start == cut } else { c.end() == cut }).map(|c| c.id);
    let Some(id) = clip else { return };
    let edge = if head { crate::edit::Edge::Start } else { crate::edit::Edge::End };
    if t.set_transition(id, edge, kind, duration).is_ok() && head {
        let align = match v["alignment"].as_str() {
            Some("start") => Alignment::Start,
            Some("end") => Alignment::End,
            _ => Alignment::Center,
        };
        let _ = t.align_transition(id, align);
    }
}

fn title(v: &Value, mut x: Title) -> Title {
    let s = &v["statics"];
    if let Some(t) = s["text"].as_str() {
        x.text = t.to_string();
    }
    x.font = s["font"].as_str().filter(|f| *f != "Sans Serif").unwrap_or("").to_string();
    (x.bold, x.italic) = (on(s, "bold", false), on(s, "italic", false));
    x.shadow = on(s, "shadow", false);
    x.color = color(&s["color"]).unwrap_or([255, 255, 255, 255]);
    x.outline_color = color(&s["outlineColor"]).unwrap_or([0, 0, 0, 255]);
    let n = |k: &str, d: f64| v["values"][k]["base"].as_f64().unwrap_or(d) as f32;
    x.outline = n("outlineWidth", 0.0);
    x.size = n("size", 72.0).clamp(4.0, 2000.0);
    // Thousandths here, percent there.
    x.tracking = n("tracking", 0.0) * 10.0;
    x.line_height = n("lineSpacing", 100.0) / 100.0 * 1.2;
    (x.x, x.y) = (n("textPosX", 0.5), 1.0 - n("textPosY", 0.5));
    x.align = match s["anchor"].as_str().or(s["align"].as_str()) {
        Some("left") => Align::Left,
        Some("right") => Align::Right,
        _ => Align::Center,
    };
    let back = color(&s["bgColor"]).unwrap_or([0, 0, 0, 255]);
    let a = if on(s, "bgEnabled", false) { (n("bgOpacity", 60.0) * 2.55) as u8 } else { 0 };
    x.background = [back[0], back[1], back[2], a];
    x.motion = match (on(s, "scroll", false), s["animIn"].as_str()) {
        (true, _) => TitleMotion::Roll,
        (_, Some("type")) => TitleMotion::WriteOn,
        (_, Some("fade")) => TitleMotion::FadeLetters,
        (_, Some("rise" | "slide" | "fall")) => TitleMotion::Rise,
        (_, Some("pop" | "bounce")) => TitleMotion::Pop,
        _ => TitleMotion::None,
    };
    x
}

fn grade(v: &Value) -> Grade {
    use ParamId::*;
    let mut g = Grade::default();
    let list = v["nodes"].as_array().map(|n| n.as_slice()).unwrap_or(&[]);
    // The way from the source to the output, node by node.
    let find = |id: i64| list.iter().find(|n| int(n, "id") == id);
    let mut chain = Vec::new();
    let mut at = find(int(v, "output")).or(list.last());
    while let Some(n) = at.filter(|_| chain.len() < 64) {
        chain.push(n);
        at = n["inputs"].as_array().and_then(|i| i.first()).and_then(Value::as_i64).and_then(find);
    }
    for (i, n) in chain.iter().rev().filter(|n| n["type"].as_str().is_none_or(|t| t == "corrector" || t == "serial")).enumerate() {
        let x = g.node_mut(i);
        (x.label, x.enabled) = (text(n, "label"), on(n, "enabled", true));
        for (k, id, f) in [
            ("liftR", LiftR, 1.0), ("liftG", LiftG, 1.0), ("liftB", LiftB, 1.0), ("liftY", LiftY, 1.0),
            ("gammaR", GammaR, 1.0), ("gammaG", GammaG, 1.0), ("gammaB", GammaB, 1.0), ("gammaY", GammaY, 1.0),
            ("gainR", GainR, 1.0), ("gainG", GainG, 1.0), ("gainB", GainB, 1.0), ("gainY", GainY, 1.0),
            ("offsetR", OffsetR, 1.0), ("offsetG", OffsetG, 1.0), ("offsetB", OffsetB, 1.0), ("offsetY", OffsetY, 1.0),
            ("logShadowR", ShadowR, 1.0), ("logShadowG", ShadowG, 1.0), ("logShadowB", ShadowB, 1.0), ("logShadowY", ShadowY, 1.0),
            ("logMidR", MidR, 1.0), ("logMidG", MidG, 1.0), ("logMidB", MidB, 1.0), ("logMidY", MidY, 1.0),
            ("logHighR", HighR, 1.0), ("logHighG", HighG, 1.0), ("logHighB", HighB, 1.0), ("logHighY", HighY, 1.0),
            ("logLowRange", LowRange, 1.0), ("logHighRange", HighRange, 1.0),
            ("contrast", Contrast, 1.0), ("pivot", Pivot, 1.0), ("saturation", Saturation, 1.0), ("hue", Hue, 1.0),
            ("temperature", Temperature, 100.0), ("tint", Tint, 100.0), ("colorBoost", Boost, 100.0), ("shadows", Shadows, 100.0),
            ("highlights", Highlights, 100.0), ("midtoneDetail", MidDetail, 100.0),
        ] {
            if let Some(a) = value(&n["params"], k) {
                let info = id.info();
                let mut a = scaled(a, f);
                a.base = a.base.clamp(info.min, info.max);
                a.keys.iter_mut().for_each(|k| k.value = k.value.clamp(info.min, info.max));
                x.params.modify(id, |p| *p = a);
            }
        }
        for (k, i) in [("y", 0), ("master", 0), ("luma", 0), ("r", 1), ("red", 1), ("g", 2), ("green", 2), ("b", 3), ("blue", 3)] {
            let pts: Vec<(f32, f32)> = n["curves"][k].as_array().into_iter().flatten().filter_map(|p| Some((p[0].as_f64()? as f32, p[1].as_f64()? as f32))).collect();
            if pts.len() > 1 {
                x.curves[i] = Curve { points: pts };
            }
        }
        if let Some(path) = n["lut"].as_str().filter(|l| !l.is_empty()) {
            x.lut = Some(crate::Lut { path: path.into(), mix: 1.0 });
        }
    }
    g
}

// ---- mixer --------------------------------------------------------------------------------

/// Buses beside the main one. Returns their numbers in the file.
fn mixer(v: &Value, t: &mut Timeline) -> HashMap<i64, Id> {
    let mut out = HashMap::new();
    let main = v["output"].as_i64().unwrap_or(1);
    for b in v["buses"].as_array().into_iter().flatten() {
        let (id, s) = (int(b, "id"), &b["strip"]);
        let level = s["volume"].as_f64().unwrap_or(0.0);
        if id == main {
            t.master_db = level.clamp(-96.0, 12.0);
            t.master_fx = strip_effects(s);
            continue;
        }
        let name = text(b, "name");
        let bus = t.add_bus(if name.is_empty() { format!("Bus {id}") } else { name });
        let x = t.buses.last_mut().unwrap();
        (x.gain_db, x.muted) = (level.clamp(-96.0, 12.0), on(s, "muted", false));
        x.pan = s["pan"].as_f64().unwrap_or(0.0).clamp(-1.0, 1.0);
        x.fx = strip_effects(s);
        out.insert(id, bus);
    }
    out
}

fn strip(d: &mut Desk, track: &mut Track, v: &Value, buses: &HashMap<i64, Id>) {
    let s = &v["strip"];
    track.gain_db = s["volume"].as_f64().unwrap_or(0.0).clamp(-96.0, 12.0);
    track.pan = s["pan"].as_f64().unwrap_or(0.0).clamp(-1.0, 1.0);
    track.fx = strip_effects(s);
    for e in v["effects"].as_array().into_iter().flatten() {
        match audio_effect(e) {
            Some(f) => track.fx.push(f),
            None => d.note(format!("The sound effect “{}” is not known", text(e, "type"))),
        }
    }
    for x in s["sends"].as_array().into_iter().flatten().filter(|x| on(x, "on", true)) {
        if let Some(bus) = buses.get(&int(x, "bus")) {
            track.sends.push(BusSend { bus: *bus, db: x["level"].as_f64().unwrap_or(0.0).clamp(-96.0, 12.0), pre: on(x, "pre", false) });
        }
    }
    let first = v["buses"].as_array().and_then(|b| b.first()).and_then(Value::as_i64);
    track.output = first.and_then(|b| buses.get(&b)).copied();
    for (k, a) in [("volumeDb", Auto::Volume), ("pan", Auto::Pan)] {
        // There the curve replaces the fader, here it adds to it.
        if let Some(mut c) = value(&v["automationKeys"], k).filter(|c| c.is_animated()) {
            let fader = if a == Auto::Volume { track.gain_db } else { track.pan };
            c.base = 0.0;
            c.keys.iter_mut().for_each(|k| k.value -= fader);
            track.automation.insert(a, c);
        }
    }
}

/// The fixed equalizer and dynamics of a channel, as effects.
fn strip_effects(s: &Value) -> Vec<AudioFx> {
    let mut out = Vec::new();
    let eq = &s["eq"];
    if on(eq, "on", false) {
        let mut f = AudioFx::new(AudioFxKind::Equalizer);
        for (i, b) in eq["bands"].as_array().into_iter().flatten().take(6).enumerate() {
            let kind = match b["type"].as_str().unwrap_or("bell").to_lowercase() {
                _ if !on(b, "on", true) => 0.0,
                k if k.contains("lowshelf") || k.contains("low_shelf") => 2.0,
                k if k.contains("highshelf") || k.contains("high_shelf") => 3.0,
                k if k.contains("highpass") || k.contains("low_cut") => 4.0,
                k if k.contains("lowpass") || k.contains("high_cut") => 5.0,
                k if k.contains("notch") => 6.0,
                _ => 1.0,
            };
            f.set(i * 4, kind);
            f.set(i * 4 + 1, b["freq"].as_f64().unwrap_or(1000.0).clamp(20.0, 20_000.0));
            f.set(i * 4 + 2, b["gain"].as_f64().unwrap_or(0.0).clamp(-24.0, 24.0));
            f.set(i * 4 + 3, b["q"].as_f64().unwrap_or(0.71).clamp(0.1, 18.0));
        }
        out.push(f);
    }
    let y = &s["dynamics"];
    let get = |k: &str, d: f64| y[k].as_f64().unwrap_or(d);
    if on(y, "gate", false) {
        out.push(AudioFx::with(AudioFxKind::Gate, &[(0, get("gateThreshold", -45.0)), (1, -get("gateRange", 60.0).abs()), (2, get("gateAttack", 1.0)), (3, get("gateHold", 60.0)), (4, get("gateRelease", 150.0))]));
    }
    if on(y, "compressor", false) {
        out.push(AudioFx::with(AudioFxKind::Compressor, &[(0, get("threshold", -18.0)), (1, get("ratio", 3.0)), (2, get("attack", 10.0)), (3, get("release", 120.0)), (4, get("knee", 6.0)), (5, get("makeup", 0.0))]));
    }
    if on(y, "limiter", false) {
        out.push(AudioFx::with(AudioFxKind::Limiter, &[(1, get("ceiling", -1.0)), (2, get("limiterRelease", 80.0))]));
    }
    out
}

/// Compressors that listen to another track; known once all tracks are there.
fn side_chains(t: &mut Timeline, v: &Value, tracks: &HashMap<i64, Id>) {
    for (i, x) in v["audioTracks"].as_array().into_iter().flatten().enumerate() {
        let y = &x["mix"]["strip"]["dynamics"];
        let key = y["keyId"].as_str().and_then(|k| k.parse::<i64>().ok()).filter(|_| y["keyKind"] == "track").and_then(|k| tracks.get(&k));
        if let (Some(key), Some(f)) = (key, t.audio.get_mut(i).and_then(|t| t.fx.iter_mut().find(|f| f.kind == AudioFxKind::Compressor))) {
            f.key = Some(*key);
        }
    }
}

fn audio_effect(e: &Value) -> Option<AudioFx> {
    let id = text(e, "type");
    let get = |k: &str, d: f64| {
        let v = e["params"]["values"].as_object().into_iter().flatten().find(|(n, _)| plain(n) == plain(k)).and_then(|x| x.1["base"].as_f64());
        v.unwrap_or(d)
    };
    let mut f = match id.trim_start_matches("audio_") {
        "gain" => AudioFx::with(AudioFxKind::Utility, &[(0, get("gain_db", 0.0))]),
        "eq" => AudioFx::with(
            AudioFxKind::Equalizer,
            &[
                (0, 0.0),
                (5, get("low_freq_hz", 120.0)),
                (6, get("low_gain_db", 0.0)),
                (9, get("mid_freq_hz", 1000.0)),
                (10, get("mid_gain_db", 0.0)),
                (11, get("mid_q", 1.0)),
                (17, get("high_freq_hz", 8000.0)),
                (18, get("high_gain_db", 0.0)),
            ],
        ),
        "highpass" => AudioFx::with(AudioFxKind::Equalizer, &[(1, get("frequency_hz", get("freq_hz", 80.0)))]),
        "lowpass" => AudioFx::with(AudioFxKind::Equalizer, &[(0, 0.0), (20, 5.0), (21, get("frequency_hz", get("freq_hz", 12_000.0)))]),
        "deesser" => AudioFx::new(AudioFxKind::DeEsser),
        "dialogue_leveler" => AudioFx::with(AudioFxKind::Compressor, &[(0, -24.0), (1, 3.0), (2, 20.0), (3, 400.0), (5, 6.0)]),
        name => {
            let k = *AudioFxKind::ALL.iter().find(|k| plain(k.label()) == plain(name))?;
            let mut f = AudioFx::new(k);
            values(k.params(), &mut f.values, &e["params"]);
            f
        }
    };
    f.enabled = on(e, "enabled", true);
    f.repair();
    Some(f)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_project_comes_over() {
        // In the shape the documentation of the file format describes.
        let text = r##"{"formatVersion": 26, "project": {"name":"Demo","width":1280,"height":720,"fps":{"num":25,"den":1}}, "activeTimeline": 2,
        "mediaPool":{"bins":[{"id":"b","name":"Day 1","parentId":""}],"items":[
          {"id":"m1","path":"/v/one.mp4","relativePath":"one.mp4","name":"One","binId":"b","info":{"hasVideo":true,"hasAudio":true,"isStillImage":false,"width":1280,"height":720,"frameRate":{"num":25,"den":1},"durationUs":40000000,"audioChannels":2,"videoCodec":"h264"}}]},
        "timelines":[
          {"uid":1,"compound":true,"name":"Inner","fps":{"num":25,"den":1},"width":1280,"height":720,"videoTracks":[{"id":1,"name":"","clips":[{"id":2,"kind":"solid","name":"Red","start":0,"duration":50,"solidColor":"#ffff0000"}]}],"audioTracks":[],"markIn":-1,"markOut":-1},
          {"uid":2,"name":"Main","fps":{"num":25,"den":1},"width":1280,"height":720,"startTimecode":90000,"markIn":10,"markOut":-1,"markers":[{"frame":5,"name":"M","color":"#ff00ff00"}],
           "mixer":{"buses":[{"id":1},{"id":2,"name":"Fx","strip":{"volume":-3}}],"output":1},
           "videoTracks":[{"id":1,"name":"","clips":[
              {"id":3,"kind":"media","mediaId":"m1","name":"One","start":0,"duration":100,"sourceInUs":1000000,"sourceDurationUs":40000000,"linkGroup":9,
               "transform":{"values":{"posX":{"base":10},"cropL":{"base":128},"opacity":{"base":100,"keys":[{"frame":0,"value":0,"out":"ease"},{"frame":20,"value":100}]}},"statics":{"flipH":true,"compositeMode":"screen"}},
               "effects":[{"id":1,"type":"chroma_key","enabled":true,"params":{}},{"id":2,"type":"made_up","params":{}}],
               "grade":{"nodes":[{"id":1,"type":"corrector","inputs":[0],"params":{"values":{"temperature":{"base":0.25},"gainR":{"base":1.2}}},"curves":{"r":[[0,0.1],[1,1]]}}],"output":1}},
              {"id":4,"kind":"media","mediaId":"m1","name":"One","start":100,"duration":50,"sourceInUs":20000000,"sourceDurationUs":40000000,"retime":{"speed":-2,"pitchCorrection":true},"transitionIn":{"type":"cross_dissolve","duration":10}},
              {"id":5,"kind":"nested","nestedUid":1,"name":"Inner","start":150,"duration":50,"sourceInUs":0,"sourceDurationUs":0}]},
             {"id":6,"name":"T","clips":[{"id":7,"kind":"title","name":"T","start":10,"duration":40,"title":{"values":{"size":{"base":90},"textPosY":{"base":0.1}},"statics":{"text":"नमस्ते","bold":true,"animIn":"fade"}}}]}],
           "audioTracks":[{"id":8,"name":"Voice","muted":true,"mix":{"strip":{"volume":-4.5,"eq":{"on":true,"bands":[{"type":"highpass","on":true,"freq":90,"gain":0,"q":0.7}]},"sends":[{"bus":2,"level":-10}],"dynamics":{"compressor":true,"ratio":5}}},
              "clips":[{"id":10,"kind":"media","mediaId":"m1","name":"One","start":0,"duration":100,"sourceInUs":1000000,"sourceDurationUs":40000000,"linkGroup":9,"fadeIn":12,"audio":{"values":{"volumeDb":{"base":-6}}}}]}],
           "subtitleTracks":[{"id":11,"name":"","clips":[{"id":12,"kind":"subtitle","name":"Hi","start":0,"duration":30,"title":{"statics":{"text":"Hi"}}}]}]}
        ]}"##;
        let mut p = Project::new("x");
        let r = super::super::read(Format::Kinoklip, text, &mut p, &HashMap::new()).unwrap();
        assert_eq!(r.notes, ["The effect “made_up” is not known"]);
        let t = p.timeline_by_id(r.timelines[0]).unwrap();
        assert_eq!((t.name.as_str(), t.width, t.fps, t.start_timecode, t.mark_in, t.mark_out), ("Main", 1280, Rational::new(25, 1), 90000, Some(10), None));
        let v = &t.video[0].clips;
        assert_eq!((v[0].params.at(ParamId::PosX, 0), v[0].params.at(ParamId::CropL, 0), v[0].flip_h, v[0].blend), (10.0, 10.0, true, BlendMode::Screen));
        assert_eq!(v[0].params.anim(ParamId::Opacity).unwrap().keys[0].interp, Interp::EaseOut);
        assert_eq!(v[0].effects[0].kind, EffectKind::ChromaKey);
        let n = &v[0].grade.nodes[0];
        assert_eq!((n.params.at(ParamId::Temperature, 0), n.params.at(ParamId::GainR, 0), n.curves[1].points[0].1), (25.0, 1.2, 0.1));
        // Backwards at double speed: 20 s is the first picture, 16.08 s the last.
        assert!(v[1].reverse && v[1].speed == 2.0 && v[1].source_us(0, t.fps) == 20_000_000);
        assert_eq!(v[1].transition_in.unwrap().duration, 10);
        let inner = p.timeline_by_id(v[2].nested_id().unwrap()).unwrap();
        assert_eq!(inner.video[0].clips[0].kind, ClipKind::Solid([255, 0, 0]));
        assert!(matches!(&t.video[1].clips[0].kind, ClipKind::Title(x) if x.text == "नमस्ते" && x.bold && x.size == 90.0 && (x.y - 0.9).abs() < 1e-6 && x.motion == TitleMotion::FadeLetters));
        let a = &t.audio[0];
        assert!(a.muted && a.gain_db == -4.5 && a.sends[0].bus == t.buses[0].id && t.buses[0].gain_db == -3.0);
        assert_eq!(a.fx.iter().map(|f| f.kind).collect::<Vec<_>>(), [AudioFxKind::Equalizer, AudioFxKind::Compressor]);
        assert!(a.clips[0].link != 0 && a.clips[0].link == v[0].link && a.clips[0].fade_in == 12);
        assert_eq!(t.cues(0)[0].text, "Hi");
        assert_eq!(p.media[0].bin, "Day 1");
    }
}
