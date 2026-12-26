// SPDX-License-Identifier: GPL-3.0-or-later
//! Editing with the keys of Vim. The playhead is the cursor, clips are words, and an operator
//! works on the time a movement covers.

use crate::app::*;
use eframe::egui::{Context, Event, Key};
use std::collections::BTreeMap;
use yc_core::edit::Clipboard;
use yc_core::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Normal,
    Visual,
    /// A line that begins with `:` or `/`.
    Line,
    /// The keys of the other set work.
    Pass,
}

#[derive(Default)]
pub struct Vim {
    pub mode: Mode,
    /// What was typed of a command so far.
    pub typed: String,
    pub line: String,
    /// The track the cursor is on.
    pub track: usize,
    anchor: i64,
    marks: BTreeMap<char, i64>,
    registers: BTreeMap<char, Clipboard>,
    macros: BTreeMap<char, Vec<String>>,
    recording: Option<(char, Vec<String>)>,
    last_macro: Option<char>,
    change: Vec<String>,
    search: String,
    playing: usize,
}

/// A command in its parts.
#[derive(Debug, PartialEq)]
struct Parts {
    register: Option<char>,
    count: Option<i64>,
    verb: String,
    /// The movement or object behind an operator, with its own count multiplied in.
    object: String,
}

enum Read {
    More,
    Unknown,
    Done(Parts),
}

const SINGLE: &[&str] = &[
    "h", "l", "j", "k", "0", "$", "|", "w", "b", "e", "W", "B", "E", "^", "{", "}", "G", "x", "X", "D", "p", "P", "s", "J", "~", "r", "R", ">", "<", ".", "u",
    "<C-r>", "M", "<CR>", "v", "V", "n", "N", ":", "/", "o", "<BS>", "<Left>", "<Right>", "<Up>", "<Down>",
];
const DOUBLE: &[&str] = &[
    "gg", "ge", "gt", "gT", "gv", "]]", "[[", "''", "zi", "zo", "zf", "@@", "<Space><Space>", "<Space>u", "<Space>m", "<Space>g", "<Space>j", "<Space>k", "<Space>l",
];
const OBJECTS: &[&str] = &["iw", "aw", "iW", "aW", "ip", "ap", "im", "ir", "it"];
const MOVES: &[&str] = &["h", "l", "0", "$", "w", "b", "e", "W", "B", "E", "^", "{", "}", "gg", "G", "]]", "[["];

/// The first key of a text of keys, `<C-r>` being one.
fn first_key(t: &str) -> Option<(&str, &str)> {
    let end = if t.starts_with('<') && t.len() > 1 && t.contains('>') && !t.starts_with("<<") { t.find('>')? + 1 } else { t.chars().next()?.len_utf8() };
    Some(t.split_at(end))
}

fn number(t: &str) -> (Option<i64>, &str) {
    // A lone 0 is a movement.
    let n = if t.starts_with('0') { 0 } else { t.bytes().take_while(u8::is_ascii_digit).count() };
    (t[..n].parse().ok(), &t[n..])
}

fn read(t: &str) -> Read {
    let mut register = None;
    let mut rest = t;
    if let Some(r) = rest.strip_prefix('"') {
        let Some(c) = r.chars().next() else { return Read::More };
        register = Some(c);
        rest = &r[c.len_utf8()..];
    }
    let (count, rest) = number(rest);
    let done = |verb: &str, object: String, count| Read::Done(Parts { register, count, verb: verb.into(), object });
    let Some((k, after)) = first_key(rest) else { return Read::More };
    if ["d", "c", "y"].contains(&k) {
        let (n, obj) = number(after);
        let count = match (count, n) {
            (Some(a), Some(b)) => Some(a * b),
            (a, b) => a.or(b),
        };
        if obj == k || OBJECTS.contains(&obj) || MOVES.contains(&obj) {
            return done(k, obj.into(), count);
        }
        if let Some(m) = obj.strip_prefix('\'') {
            return if m.is_empty() { Read::More } else { done(k, obj.into(), count) };
        }
        let open = obj.is_empty() || OBJECTS.iter().chain(MOVES).any(|o| o.starts_with(obj));
        return if open { Read::More } else { Read::Unknown };
    }
    // Commands that take one more letter.
    if ["m", "'", "q", "@", "f", "F"].contains(&k) && rest != "''" && rest != "@@" {
        return match after.chars().next() {
            Some(c) => done(k, c.to_string(), count),
            None => Read::More,
        };
    }
    if SINGLE.contains(&rest) || DOUBLE.contains(&rest) || (rest.starts_with("<Space>u") || rest.starts_with("<Space>m")) && after.len() == 2 {
        if rest == "<Space>u" || rest == "<Space>m" {
            return Read::More;
        }
        return done(rest, String::new(), count);
    }
    if DOUBLE.iter().any(|d| d.starts_with(rest)) { Read::More } else { Read::Unknown }
}

/// Takes the keys of this picture. Returns false when the ordinary shortcuts should get them.
pub fn handle(app: &mut App, ctx: &Context) -> bool {
    let events = ctx.input(|i| i.events.clone());
    let mut used = false;
    for e in &events {
        let key = match e {
            Event::Text(t) if t == " " => "<Space>".to_string(),
            Event::Text(t) => t.clone(),
            Event::Key { key: Key::Backslash, pressed: true, modifiers, .. } if modifiers.command => {
                app.vim.mode = if app.vim.mode == Mode::Pass { Mode::Normal } else { Mode::Pass };
                app.vim.typed.clear();
                return true;
            }
            Event::Key { key, pressed: true, modifiers, .. } => match key {
                Key::Escape => "<Esc>".into(),
                Key::Enter => "<CR>".into(),
                Key::Backspace => "<BS>".into(),
                Key::ArrowLeft => "<Left>".into(),
                Key::ArrowRight => "<Right>".into(),
                Key::ArrowUp => "<Up>".into(),
                Key::ArrowDown => "<Down>".into(),
                Key::R if modifiers.command => "<C-r>".into(),
                // Ctrl+S and the like stay what they are everywhere.
                k if modifiers.command || k.name().starts_with('F') && k.name().len() > 1 => {
                    super::ui::keys::press(app, crate::commands::Chord::new(*k, *modifiers), false);
                    continue;
                }
                _ => continue,
            },
            _ => continue,
        };
        if app.vim.mode == Mode::Pass {
            return false;
        }
        used = true;
        feed(app, &key);
    }
    app.vim.mode != Mode::Pass || used
}

/// One key.
pub fn feed(app: &mut App, key: &str) {
    if app.vim.mode == Mode::Line {
        return line(app, key);
    }
    if key == "<Esc>" {
        if app.vim.typed.is_empty() {
            app.vim.mode = Mode::Normal;
            app.pick = Pick::None;
        }
        app.vim.typed.clear();
        return;
    }
    if key == "q" && app.vim.typed.is_empty() {
        if let Some((r, keys)) = app.vim.recording.take() {
            app.vim.macros.insert(r, keys);
            return;
        }
    }
    if let Some((_, keys)) = &mut app.vim.recording {
        keys.push(key.into());
    }
    app.vim.typed += key;
    let typed = app.vim.typed.clone();
    if app.vim.mode == Mode::Visual && ["d", "x", "c", "y", "X"].contains(&typed.as_str()) {
        app.vim.typed.clear();
        let (a, b) = visual_range(app);
        let v = if typed == "x" { "d" } else if typed == "X" { "c" } else { &typed };
        operate(app, v, a, b, None);
        app.vim.mode = Mode::Normal;
        app.pick = Pick::None;
        return;
    }
    match read(&typed) {
        Read::More => {}
        Read::Unknown => app.vim.typed.clear(),
        Read::Done(p) => {
            app.vim.typed.clear();
            let changes = ["d", "c", "x", "X", "D", "p", "P", "s", "J", "~", "r", "R", ">", "<"].contains(&p.verb.as_str());
            if changes {
                app.vim.change = keys_of(&typed);
            }
            run(app, p);
            if app.vim.mode == Mode::Visual {
                let (a, b) = visual_range(app);
                app.pick = Pick::Clips(on_track(app, a, b));
            }
        }
    }
}

fn keys_of(t: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = t;
    while let Some((k, r)) = first_key(rest) {
        out.push(k.to_string());
        rest = r;
    }
    out
}

fn visual_range(app: &App) -> (i64, i64) {
    let (a, b) = (app.vim.anchor, app.playhead());
    (a.min(b), a.max(b) + 1)
}

/// The track of the cursor.
pub fn cursor(app: &App) -> Option<TrackRef> {
    let refs = tracks(app);
    refs.get(app.vim.track.min(refs.len().saturating_sub(1))).copied()
}

/// From top to bottom as on the screen.
fn tracks(app: &App) -> Vec<TrackRef> {
    let t = app.t();
    let v = (0..t.video.len()).rev().map(TrackRef::video);
    v.chain((0..t.audio.len()).map(TrackRef::audio)).collect()
}

/// Clips of the cursor's track that touch a stretch, with what is linked to them.
fn on_track(app: &App, a: i64, b: i64) -> Vec<Id> {
    let Some(t) = cursor(app).and_then(|r| app.t().track(r)) else { return Vec::new() };
    let ids: Vec<Id> = t.clips.iter().filter(|c| c.start < b && c.end() > a).map(|c| c.id).collect();
    app.with_links(&ids)
}

/// Where a movement leads.
fn target(app: &App, m: &str, n: i64) -> Option<i64> {
    let f = app.playhead();
    let t = app.t();
    let clips = cursor(app).and_then(|r| t.track(r)).map(|t| t.clips.clone()).unwrap_or_default();
    let starts: Vec<i64> = clips.iter().map(|c| c.start).collect();
    let ends: Vec<i64> = clips.iter().map(|c| c.end()).collect();
    let all = t.edit_points();
    let ahead = |v: &[i64]| v.iter().filter(|x| **x > f).nth(n as usize - 1).or(v.iter().filter(|x| **x > f).last()).copied();
    let back = |v: &[i64]| v.iter().rev().filter(|x| **x < f).nth(n as usize - 1).or(v.iter().find(|x| **x < f)).copied();
    let marks: Vec<i64> = t.markers.iter().map(|m| m.frame).collect();
    let second = t.fps.timecode_base();
    Some(match m {
        "h" | "<Left>" | "<BS>" => (f - n).max(0),
        "l" | "<Right>" => f + n,
        "0" | "gg" => 0,
        "$" | "G" => t.duration(),
        "{" => (f - n * second).max(0),
        "}" => f + n * second,
        "^" => *starts.first()?,
        "w" => ahead(&starts).or(ends.last().copied().filter(|e| *e > f))?,
        "b" => back(&starts)?,
        "e" => ahead(&ends)?,
        "ge" => back(&ends)?,
        "W" | "E" => ahead(&all)?,
        "B" => back(&all)?,
        "]]" => ahead(&marks)?,
        "[[" => back(&marks)?,
        m => *app.vim.marks.get(&m.strip_prefix('\'')?.chars().next()?)?,
    })
}

/// The time an object covers.
fn object(app: &App, o: &str, n: i64) -> Option<(i64, i64)> {
    let f = app.playhead();
    let t = app.t();
    let track = cursor(app).and_then(|r| t.track(r))?;
    Some(match o {
        "it" => (track.clips.first()?.start, track.clips.last()?.end()),
        "ir" => t.marked_range()?,
        "im" => {
            let m = |x: &&Marker| x.frame <= f;
            (t.markers.iter().rev().find(m).map_or(0, |m| m.frame), t.markers.iter().find(|m| m.frame > f).map_or(t.duration(), |m| m.frame))
        }
        _ => {
            let i = track.clips.iter().position(|c| c.contains(f))?;
            let last = (i + n as usize - 1).min(track.clips.len() - 1);
            let (mut a, mut b) = (track.clips[i].start, track.clips[last].end());
            if o.ends_with('p') {
                // The run of clips that touch each other.
                while let Some(c) = track.clips.iter().find(|c| c.end() == a) {
                    a = c.start;
                }
                while let Some(c) = track.clips.iter().find(|c| c.start == b) {
                    b = c.end();
                }
            }
            if o.starts_with('a') {
                b = track.clips.iter().find(|c| c.start >= b).map_or(b, |c| c.start);
            }
            (a, b)
        }
    })
}

/// Copies, takes out (closing the gap) or lifts a stretch of time.
fn operate(app: &mut App, verb: &str, a: i64, b: i64, register: Option<char>) {
    if b <= a {
        return;
    }
    // What is taken is cut to the stretch, on a copy of the timeline.
    let mut cut = app.t().clone();
    let ids = on_track(app, a, b);
    for at in [a, b] {
        let there: Vec<Id> = ids.iter().copied().chain(cut.clips_at(at)).filter(|i| cut.clip(*i).is_some_and(|c| c.start < at && c.end() > at)).collect();
        let _ = cut.split(&there, at);
    }
    let r = cursor(app);
    let inside: Vec<Id> = r.and_then(|r| cut.track(r)).map(|t| t.clips.iter().filter(|c| c.start >= a && c.end() <= b).map(|c| c.id).collect()).unwrap_or_default();
    let inside = cut.with_linked(&inside);
    let board = cut.copy(&inside);
    let name = register.unwrap_or(if verb == "y" { '0' } else { '1' });
    if name != '_' {
        if register.is_none() && verb != "y" {
            // Older deletions move on.
            for i in (1..9u8).rev() {
                if let Some(o) = app.vim.registers.get(&((b'0' + i) as char)).cloned() {
                    app.vim.registers.insert((b'1' + i) as char, o);
                }
            }
        }
        app.vim.registers.insert(name, board.clone());
        app.clipboard = board;
    }
    match verb {
        "d" => drop(app.edit("Ripple Delete", |t| {
            *t = cut.clone();
            t.ripple_delete(&inside)
        })),
        "c" => drop(app.edit("Lift", |t| {
            *t = cut.clone();
            t.delete(&inside)
        })),
        _ => app.say(crate::lang::tr("Copied")),
    }
    app.sync();
    app.go(a);
}

fn run(app: &mut App, p: Parts) {
    let n = p.count.unwrap_or(1).clamp(1, 100_000);
    app.viewer = Viewer::Timeline;
    match p.verb.as_str() {
        v @ ("d" | "c" | "y") => {
            let r = if p.object == v {
                object(app, "iw", n)
            } else if OBJECTS.contains(&p.object.as_str()) {
                object(app, &p.object, n)
            } else {
                target(app, &p.object, n).map(|to| (to.min(app.playhead()), to.max(app.playhead())))
            };
            if let Some((a, b)) = r {
                operate(app, v, a, b, p.register);
            }
        }
        "x" | "X" => {
            if let Some((a, b)) = object(app, "iw", n) {
                operate(app, if p.verb == "x" { "d" } else { "c" }, a, b, p.register);
            }
        }
        "D" => {
            if let Some((_, b)) = object(app, "iw", 1) {
                let f = app.playhead();
                operate(app, "d", f, b, p.register);
            }
        }
        "p" | "P" => {
            if let Some(b) = p.register.and_then(|r| app.vim.registers.get(&r)).cloned() {
                app.clipboard = b;
            }
            for _ in 0..n.min(200) {
                app.paste(p.verb == "p");
            }
        }
        "j" | "<Down>" => app.vim.track = (app.vim.track + n as usize).min(tracks(app).len().saturating_sub(1)),
        "k" | "<Up>" => app.vim.track = app.vim.track.saturating_sub(n as usize),
        "G" if p.count.is_some() => app.vim.track = (n as usize - 1).min(tracks(app).len().saturating_sub(1)),
        "|" => app.go(n - 1),
        "s" => {
            let at = app.playhead();
            let ids = on_track(app, at, at + 1);
            app.edit("Split", |t| t.split(&ids, at));
        }
        "J" => app.join(),
        "~" => {
            let f = app.playhead();
            app.pick = Pick::Clips(on_track(app, f, f + 1));
            app.toggle_enabled();
        }
        "r" => app.run("replace"),
        "R" => app.run("overwrite"),
        ">" | "<" => {
            let f = app.playhead();
            if app.selected().is_empty() {
                app.pick = Pick::Clips(on_track(app, f, f + 1));
            }
            app.nudge(if p.verb == ">" { n } else { -n });
        }
        "." => {
            let keys = app.vim.change.clone();
            for _ in 0..n.min(200) {
                play(app, &keys);
            }
            app.vim.change = keys;
        }
        "u" => (0..n).for_each(|_| app.run("undo")),
        "<C-r>" => (0..n).for_each(|_| app.run("redo")),
        "M" => app.toggle_marker(),
        "<CR>" | "<Space><Space>" => app.toggle_play(1.0),
        "v" | "V" => {
            app.vim.anchor = app.playhead();
            app.vim.mode = if app.vim.mode == Mode::Visual { Mode::Normal } else { Mode::Visual };
            if let (true, Some((a, b))) = (p.verb == "V", object(app, "iw", 1)) {
                app.vim.anchor = a;
                app.go(b - 1);
            }
        }
        "o" => {
            let f = app.playhead();
            let to = std::mem::replace(&mut app.vim.anchor, f);
            app.go(to);
        }
        "m" => {
            let f = app.playhead();
            app.vim.marks.extend(p.object.chars().next().map(|c| (c, f)));
        }
        "'" => {
            if let Some(f) = target(app, &format!("'{}", p.object), 1) {
                let from = app.playhead();
                app.vim.marks.insert('\'', from);
                app.go(f);
            }
        }
        "''" => {
            if let Some(f) = app.vim.marks.insert('\'', app.playhead()) {
                app.go(f);
            }
        }
        "f" | "F" => {
            let c = p.object.to_lowercase();
            jump(app, &|n| n.to_lowercase().starts_with(&c), p.verb == "f");
        }
        "n" | "N" => {
            let s = app.vim.search.clone();
            jump(app, &|n| n.to_lowercase().contains(&s), p.verb == "n");
        }
        "q" => app.vim.recording = p.object.chars().next().map(|c| (c, Vec::new())),
        "@" | "@@" => {
            let c = p.object.chars().next().or(app.vim.last_macro);
            if let Some(keys) = c.and_then(|c| app.vim.macros.get(&c)).cloned() {
                app.vim.last_macro = c;
                for _ in 0..n.min(500) {
                    play(app, &keys);
                }
            }
        }
        ":" | "/" => {
            app.vim.mode = Mode::Line;
            app.vim.line = p.verb;
        }
        "zi" => app.run("zoom-in"),
        "zo" => app.run("zoom-out"),
        "zf" => app.run("zoom-fit"),
        "gt" | "gT" => {
            let i = Page::ALL.iter().position(|x| x.0 == app.page).unwrap_or(0) as i64;
            let to = match (p.count, p.verb.as_str()) {
                (Some(n), "gt") => n - 1,
                (_, "gt") => i + 1,
                _ => i - 1,
            };
            app.page = Page::ALL[to.rem_euclid(Page::ALL.len() as i64) as usize].0;
        }
        "gv" => app.vim.mode = Mode::Visual,
        "<Space>us" => app.run("snapping"),
        "<Space>ul" => app.run("linked"),
        "<Space>uL" => app.run("loop"),
        "<Space>mi" => app.run("mark-in"),
        "<Space>mo" => app.run("mark-out"),
        "<Space>mx" => app.run("clear-marks"),
        "<Space>mc" => app.run("mark-clip"),
        "<Space>mp" => app.run("play-range"),
        "<Space>g" | "<Space>j" => app.run("slower"),
        "<Space>k" => app.run("stop"),
        "<Space>l" => app.run("faster"),
        m => {
            if let Some(f) = target(app, m, n) {
                app.go(f);
            }
        }
    }
}

fn play(app: &mut App, keys: &[String]) {
    // A macro that plays itself has to end somewhere.
    if app.vim.playing > 20 {
        return;
    }
    app.vim.playing += 1;
    let recording = app.vim.recording.take();
    for k in keys {
        app.sync();
        feed(app, k);
    }
    app.sync();
    app.vim.recording = recording;
    app.vim.playing -= 1;
}

/// To the next clip whose name fits, on any track.
fn jump(app: &mut App, fits: &dyn Fn(&str) -> bool, ahead: bool) {
    let f = app.playhead();
    let mut v: Vec<i64> = app.t().clips().filter(|c| fits(&c.name)).map(|c| c.start).collect();
    v.sort_unstable();
    let to = if ahead { v.iter().find(|x| **x > f).or(v.first()) } else { v.iter().rev().find(|x| **x < f).or(v.last()) };
    match to {
        Some(t) => app.go(*t),
        None => app.complain(crate::lang::tr("No clip with that name")),
    }
}

fn line(app: &mut App, key: &str) {
    match key {
        "<Esc>" => app.vim.mode = Mode::Normal,
        "<BS>" => {
            app.vim.line.pop();
            if app.vim.line.is_empty() {
                app.vim.mode = Mode::Normal;
            }
        }
        "<Space>" => app.vim.line.push(' '),
        "<CR>" => {
            app.vim.mode = Mode::Normal;
            let l = std::mem::take(&mut app.vim.line);
            match l.strip_prefix('/') {
                Some(s) => {
                    app.vim.search = s.to_lowercase();
                    let s = app.vim.search.clone();
                    jump(app, &|n| n.to_lowercase().contains(&s), true);
                }
                None => command(app, l.trim_start_matches(':').trim()),
            }
        }
        k if !k.starts_with('<') || k == "<" => app.vim.line += k,
        _ => {}
    }
}

fn command(app: &mut App, l: &str) {
    let words: Vec<&str> = l.split_whitespace().collect();
    match words[..] {
        [] => {}
        ["w"] => app.run("save"),
        ["q"] => app.run("quit"),
        ["wq" | "x"] => app.save(Some(After::Quit)),
        ["q!"] => app.quit_now = true,
        ["e"] => app.run("open"),
        ["clip", what, v] => {
            use ParamId::*;
            let p = [("volume", Volume), ("pan", Pan), ("opacity", Opacity), ("zoom", ZoomX), ("rotation", Rotation), ("x", PosX), ("y", PosY), ("saturation", Saturation)];
            let (Some((_, id)), Ok(v)) = (p.iter().find(|p| p.0 == what), v.parse::<f64>()) else { return app.complain(format!("{}: {l}", crate::lang::tr("Not a command"))) };
            let f = app.playhead();
            let ids = if app.selected().is_empty() { on_track(app, f, f + 1) } else { app.selected() };
            let i = id.info();
            app.edit("Change Clip", |t| {
                for c in ids {
                    let c = t.clip_mut(c).ok_or(EditError::NoSuchClip)?;
                    let v = v.clamp(i.min, i.max);
                    if *id == Saturation {
                        c.grade.node_mut(0).params.set(*id, 0, v);
                        continue;
                    }
                    let at = (f - c.start).max(0);
                    c.params.set(*id, at, v);
                    if *id == ZoomX {
                        c.params.set(ZoomY, at, v);
                    }
                }
                Ok(())
            });
        }
        _ => {
            if let Some(f) = l.parse::<i64>().ok().or_else(|| time::parse_timecode(l, app.t().fps).map(|f| if f >= app.t().start_timecode { f - app.t().start_timecode } else { f })) {
                return app.go(f);
            }
            // Any command by its id.
            if crate::commands::find(l).is_some() { app.run(l) } else { app.complain(format!("{}: {l}", crate::lang::tr("Not a command"))) }
        }
    }
}

/// What the bottom line shows.
pub fn status(app: &App) -> String {
    let v = &app.vim;
    let mode = match v.mode {
        Mode::Normal => "NORMAL",
        Mode::Visual => "VISUAL",
        Mode::Pass => "PASS  Ctrl+\\",
        Mode::Line => return format!("{}▏", v.line),
    };
    let track = cursor(app).map_or(String::new(), |r| r.label());
    let rec = v.recording.as_ref().map_or(String::new(), |r| format!("  @{}", r.0));
    format!("{mode}  {track}{rec}  {}", v.typed.replace("<Space>", "␣"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn commands_are_read_with_counts_registers_and_objects() {
        let p = |t: &str| match read(t) {
            Read::Done(p) => (p.register, p.count, p.verb, p.object),
            Read::More => (None, None, "more".into(), String::new()),
            Read::Unknown => (None, None, "?".into(), String::new()),
        };
        assert_eq!(p("\"a2d3w"), (Some('a'), Some(6), "d".into(), "w".into()));
        assert_eq!(p("dd").3, "d");
        assert_eq!(p("dap").3, "ap");
        assert_eq!(p("10l"), (None, Some(10), "l".into(), String::new()));
        for t in ["d", "\"", "3", "g", "da", "'", "<Space>", "<Space>u", "dg", "["] {
            assert_eq!(p(t).2, "more", "{t}");
        }
        assert_eq!((p("dz").2, p("0").2, p("<Space>us").2, p("''").2, p("ma").3), ("?".into(), "0".into(), "<Space>us".into(), "''".into(), "a".into()));
        assert_eq!(keys_of("d<Space><C-r>x"), ["d", "<Space>", "<C-r>", "x"]);
    }
}
