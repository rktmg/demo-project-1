// SPDX-License-Identifier: GPL-3.0-or-later
//! CMX 3600 edit decision lists: the lowest picture track and up to four sound tracks, with
//! cuts, dissolves and constant speeds.

use super::*;
use crate::time::{parse_timecode_of, timecode_of};
use std::fmt::Write;

fn is_ntsc(fps: Rational) -> bool {
    crate::time::can_drop(fps)
}

pub fn write(p: &Project, t: &Timeline) -> String {
    let fps = t.fps;
    let drop = t.drop_frame && is_ntsc(fps);
    let tc = |f: i64| timecode_of(f, fps, drop).replace(';', ":");
    let mut out = format!("TITLE: {}\nFCM: {}DROP FRAME\n", t.name, if drop { "" } else { "NON-" });
    let mut number = 0;
    let lists = t.video.first().map(|x| ("V", x)).into_iter().chain(t.audio.iter().take(4).enumerate().map(|(i, x)| (["A", "A2", "A3", "A4"][i], x)));
    let mut events: Vec<(i64, &str, &Track, usize)> = lists.flat_map(|(k, x)| (0..x.clips.len()).map(move |i| (x.clips[i].start, k, x, i))).collect();
    events.sort_by_key(|e| (e.0, e.1));
    for (_, channel, track, i) in events {
        let c = &track.clips[i];
        if !c.enabled {
            continue;
        }
        number += 1;
        let name = |c: &Clip| match &c.kind {
            ClipKind::Title(x) => x.text.replace('\n', " "),
            _ => c.name.clone(),
        };
        // In the source, at the rate of the timeline.
        let span = |c: &Clip, local: i64| fps.us_to_frames_round(c.source_us(0, fps).min(c.source_in_us)) + (local as f64 * c.speed).round() as i64;
        let reel = |c: &Clip| if c.media_id().is_some() { "AX      " } else { "BL      " };
        // A clip that dissolves into the next one ends where the dissolve begins.
        let next = track.clips.get(i + 1).filter(|n| n.start == c.end()).and_then(|n| n.transition_in).map_or(0, |x| x.before_cut());
        let length = (c.duration - next).max(1);
        let (rec_in, rec_out) = (t.start_timecode + c.start, t.start_timecode + c.start + length);
        let (a, b) = (span(c, 0), span(c, length));
        let before = i.checked_sub(1).map(|k| &track.clips[k]).filter(|x| x.end() == c.start);
        let tr = c.transition_in;
        match (tr, before) {
            (Some(x), Some(prev)) if x.before_cut() + x.after_cut() > 0 => {
                // The transition of the list begins at the edit, so the edit moves to its start.
                let back = x.before_cut();
                let at = span(prev, prev.duration - back);
                let _ = writeln!(out, "\n{number:03}  {}{channel:<4}  C        {} {} {} {}", reel(prev), tc(at), tc(at), tc(rec_in - back), tc(rec_in - back));
                let _ = writeln!(out, "{number:03}  {}{channel:<4}  D    {:03} {} {} {} {}", reel(c), x.duration, tc((a - (back as f64 * c.speed) as i64).max(0)), tc(b), tc(rec_in - back), tc(rec_out));
                let _ = writeln!(out, "* FROM CLIP NAME: {}\n* TO CLIP NAME: {}", name(prev), name(c));
                let _ = writeln!(out, "* YAMAARCUT CUT: {}", tc(rec_in));
            }
            _ => {
                let fade = tr.filter(|_| before.is_none());
                if let Some(x) = fade {
                    let _ = writeln!(out, "\n{number:03}  BL      {channel:<4}  C        {z} {z} {r} {r}", z = tc(0), r = tc(rec_in));
                    let _ = writeln!(out, "{number:03}  {}{channel:<4}  D    {:03} {} {} {} {}", reel(c), x.duration, tc(a), tc(b), tc(rec_in), tc(rec_out));
                    let _ = writeln!(out, "* TO CLIP NAME: {}", name(c));
                } else {
                    let _ = writeln!(out, "\n{number:03}  {}{channel:<4}  C        {} {} {} {}", reel(c), tc(a), tc(b), tc(rec_in), tc(rec_out));
                    let _ = writeln!(out, "* FROM CLIP NAME: {}", name(c));
                }
            }
        }
        if let Some(m) = c.media_id().and_then(|m| p.media_item(m)) {
            let _ = writeln!(out, "* SOURCE FILE: {}", m.path.display());
        }
        if c.speed != 1.0 || c.reverse {
            let _ = writeln!(out, "M2   AX       {}{:07.3}                {}", if c.reverse { "-" } else { " " }, fps.as_f64() * c.speed, tc(a));
        }
    }
    out
}

struct Event {
    channel: String,
    kind: char,
    length: i64,
    times: [i64; 4],
    from: String,
    to: String,
    file: String,
    speed: Option<f64>,
    cut: Option<i64>,
    black: bool,
}

pub fn read(text: &str, d: &mut Desk) -> Result<(), String> {
    let drop = text.lines().any(|l| l.trim().eq_ignore_ascii_case("FCM: DROP FRAME"));
    let name = text.lines().find_map(|l| l.trim().strip_prefix("TITLE:")).unwrap_or("Imported").trim().to_string();
    // The list does not say its rate; the largest frame number gives a hint.
    let most = text
        .split_whitespace()
        .filter(|w| w.len() == 11 && w.matches([':', ';']).count() == 3)
        .filter_map(|w| w[9..].parse::<i64>().ok())
        .max()
        .ok_or("There are no edits in this list")?;
    let known = d.known.values().find(|m| m.kind == MediaKind::Video && m.fps.timecode_base() > most).map(|m| m.fps);
    let fps = known.unwrap_or(match (drop, most) {
        (true, 0..=29) => Rational::new(30000, 1001),
        (true, _) => Rational::new(60000, 1001),
        (_, 0..=23) => Rational::new(24, 1),
        (_, 24) => Rational::new(25, 1),
        (_, 25..=29) => Rational::new(30, 1),
        (_, 30..=49) => Rational::new(50, 1),
        _ => Rational::new(60, 1),
    });
    let time = |w: &str| parse_timecode_of(&w.replace(';', ":"), fps, drop);
    let mut events: Vec<Event> = Vec::new();
    for l in text.lines() {
        let w: Vec<&str> = l.split_whitespace().collect();
        let times: Vec<i64> = w.iter().rev().take(4).rev().filter_map(|x| time(x)).collect();
        if w.len() >= 8 && times.len() == 4 && w[0].chars().all(|c| c.is_ascii_digit()) {
            let kind = w[3].chars().next().unwrap_or('C');
            events.push(Event {
                channel: w[2].to_uppercase(),
                kind,
                length: w.get(4).and_then(|x| x.parse().ok()).unwrap_or(0),
                times: [times[0], times[1], times[2], times[3]],
                from: String::new(),
                to: String::new(),
                file: String::new(),
                speed: None,
                cut: None,
                black: w[1].eq_ignore_ascii_case("BL"),
            });
            continue;
        }
        let Some(e) = events.last_mut() else { continue };
        let note = l.trim().trim_start_matches('*').trim();
        if w.first() == Some(&"M2") {
            e.speed = w.iter().skip(1).find_map(|x| x.parse::<f64>().ok()).map(|v| v / fps.as_f64());
        } else if let Some(n) = note.strip_prefix("FROM CLIP NAME:") {
            e.from = n.trim().into();
        } else if let Some(n) = note.strip_prefix("TO CLIP NAME:") {
            e.to = n.trim().into();
        } else if let Some(n) = note.strip_prefix("SOURCE FILE:") {
            e.file = n.trim().into();
        } else if let Some(n) = note.strip_prefix("YAMAARCUT CUT:") {
            e.cut = time(n.trim());
        }
    }
    if events.is_empty() {
        return Err("There are no edits in this list".into());
    }
    let zero = events.iter().map(|e| e.times[2]).min().unwrap_or(0);
    // Lists usually begin at a full hour, with a little black before the first edit perhaps.
    let hour = 3600 * fps.timecode_base();
    let zero = zero / hour * hour;
    let size = d.known.values().find(|m| m.has_video() && m.width > 0).map_or((1920, 1080), |m| (m.width, m.height));
    let mut t = d.timeline(&name, fps, size.0, size.1);
    (t.start_timecode, t.drop_frame) = (zero, drop);
    let mut joins = Vec::new();
    for e in &events {
        let [a, b, r0, r1] = e.times;
        if r1 <= r0 || e.black {
            continue;
        }
        let title = if e.kind == 'C' || e.to.is_empty() { &e.from } else { &e.to };
        let title = if title.is_empty() { "unknown" } else { title };
        let path = if e.file.is_empty() { PathBuf::from(title) } else { PathBuf::from(&e.file) };
        let sound_only = !e.channel.contains('V') && !e.channel.contains('B');
        let id = d.media(&path, |m| {
            if sound_only && m.kind == MediaKind::Image {
                m.kind = MediaKind::Audio;
            }
            (m.name, m.has_audio, m.channels, m.fps) = (title.to_string(), true, 2, fps);
            (m.width, m.height) = size;
        });
        let m = d.item(id).clone();
        let speed = e.speed.filter(|s| *s != 0.0).unwrap_or(1.0);
        // The list tells the edit where the transition begins; the cut lies further on.
        let start = e.cut.map_or(r0, |c| c.clamp(r0, r1 - 1));
        let from = a + ((start - r0) as f64 * speed.abs()).round() as i64;
        let first = if a >= m.start_timecode && m.start_timecode > 0 { m.start_timecode } else { 0 };
        let mut c = media_clip(id, title, start - zero, r1 - start, fps.frames_to_us((from - first).max(0)));
        (c.speed, c.reverse) = ((speed.abs() * 1000.0).round() / 1000.0, speed < 0.0);
        let _ = b;
        let mut tracks = Vec::new();
        if e.channel.contains('V') || e.channel == "B" {
            tracks.push(TrackRef::video(0));
        }
        if let Some(n) = e.channel.trim_end_matches("/V").strip_prefix('A').or(e.channel.split_once('/').and_then(|x| x.0.strip_prefix('A'))) {
            if n == "A" {
                tracks.extend([TrackRef::audio(0), TrackRef::audio(1)]);
            } else {
                tracks.push(TrackRef::audio(n.parse::<usize>().unwrap_or(1).max(1) - 1));
            }
        } else if e.channel == "B" {
            tracks.push(TrackRef::audio(0));
        }
        for r in tracks {
            if start > r0 {
                // Our own lists tell the cut; the clip before goes on up to it.
                let last = t.track(r).and_then(|x| x.clips.iter().find(|x| x.end() == r0 - zero)).map(|x| x.id);
                if let Some(x) = last.and_then(|id| t.clip_mut(id)) {
                    x.duration += start - r0;
                    let mut y = x.clone();
                    d.settle(&mut y, fps);
                    *x = y;
                }
            }
            d.put(&mut t, r, vec![c.clone()]);
            if e.kind == 'D' && e.length > 1 {
                joins.push((r, c.start, start - r0, e.length - (start - r0)));
            }
        }
        if e.kind != 'C' && e.kind != 'D' {
            d.note("Wipes are taken over as cuts");
        }
    }
    for (r, cut, before, after) in joins {
        join(&mut t, r, cut, TransitionKind::CrossDissolve, before, after);
    }
    let id = d.finish(t);
    d.out.timelines.push(id);
    Ok(())
}
