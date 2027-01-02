// SPDX-License-Identifier: GPL-3.0-or-later
//! Tools that take a tedious part of editing over: pauses, beats, loudness, captions from
//! speech, other shapes of a film, missing files, earlier versions of a project.

use crate::app::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use yc_core::*;
use yc_media::{Pcm, PcmStore, Speech, SpeechFile};
use yc_render::{Loudness, Mixer};

/// The name of markers that stand for a beat.
pub const BEAT: &str = "Beat";

/// Waits until a sound is read completely.
fn wait(s: &Pcm, c: &crate::jobs::Control) -> Result<(), String> {
    while !s.is_done() {
        if c.stopped() {
            return Err("Cancelled".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    if s.has_failed() { Err("The sound could not be read".into()) } else { Ok(()) }
}

/// What came of evening out: a clip with high peaks cannot be made as loud as the others.
fn told(target: f64, reached: &[f64]) -> String {
    let clips = |n: usize| format!("{n} clip{}", if n == 1 { "" } else { "s" });
    let low: Vec<f64> = reached.iter().copied().filter(|l| *l < target - 0.1).collect();
    let good = reached.len() - low.len();
    let mut text = Vec::new();
    if good > 0 {
        text.push(format!("{} brought to {target:.0} LUFS", clips(good)));
    }
    if !low.is_empty() {
        let least = low.iter().copied().fold(f64::MAX, f64::min);
        let reached = if low.len() == 1 { format!("{least:.1}") } else { format!("{least:.1} or more") };
        text.push(format!("{} only to {reached} LUFS, because louder peaks would be cut off", clips(low.len())));
    }
    text.join(", ")
}

// ---- pauses ----

/// A clip that was listened to: its loudness at every frame.
pub struct Heard {
    pub clip: Arc<Clip>,
    pub levels: Vec<f32>,
}

/// The open tool: what was heard, and what counts as a pause.
pub struct PauseTool {
    pub heard: Vec<Heard>,
    pub below_db: f32,
    pub shortest_s: f64,
    pub keep_s: f64,
    pub ripple: bool,
}

impl PauseTool {
    /// The pauses on the timeline, clip by clip, and how many of them have to stay because
    /// something else lies in them. Clips that changed since are left out.
    pub fn found(&self, t: &Timeline, linked: bool) -> (edit::Cuts, usize) {
        let frames = |s: f64| (s * t.fps.as_f64()).round() as usize;
        let p = yc_media::Pauses { below_db: self.below_db, shortest: frames(self.shortest_s), keep: frames(self.keep_s) };
        let same = |h: &&Heard| {
            t.clip(h.clip.id).is_some_and(|c| (c.start, c.duration, c.source_in_us, c.speed, c.reverse) == (h.clip.start, h.clip.duration, h.clip.source_in_us, h.clip.speed, h.clip.reverse))
        };
        let heard: Vec<&Heard> = self.heard.iter().filter(same).collect();
        let list: edit::Cuts = heard
            .iter()
            .map(|h| {
                let from = h.clip.start;
                let mut levels = h.levels.clone();
                if self.ripple {
                    // Time goes for all tracks at once: where another voice speaks it stays.
                    for o in heard.iter().filter(|o| o.clip.id != h.clip.id) {
                        for (i, l) in levels.iter_mut().enumerate() {
                            if let Some(x) = usize::try_from(from + i as i64 - o.clip.start).ok().and_then(|k| o.levels.get(k)) {
                                *l = l.max(*x);
                            }
                        }
                    }
                }
                (h.clip.id, yc_media::pauses(&levels, &p).into_iter().map(|(a, b)| (from + a as i64, from + b as i64)).collect())
            })
            .collect();
        if self.ripple { t.removable(&list, linked) } else { (list, 0) }
    }
}

impl App {
    /// The chosen clips with sound, and their media.
    fn sounds(&self) -> Vec<(Arc<Clip>, Arc<MediaItem>)> {
        let (t, p) = (self.t(), self.doc.project());
        self.with_links(&self.selected())
            .into_iter()
            .filter(|i| t.find(*i).is_some_and(|f| f.0.kind == TrackKind::Audio && !t.track(f.0).unwrap().locked))
            .filter_map(|i| {
                let c = t.clip(i)?.clone();
                let m = p.media_item(c.media_id()?).filter(|m| m.has_audio)?.clone();
                Some((c, m))
            })
            .collect()
    }

    pub fn has_sounds(&self) -> bool {
        !self.sounds().is_empty()
    }

    /// Listens to the chosen clips and opens the tool.
    pub fn find_pauses(&mut self) {
        // Sounds that belong together are cut together, so one of them is enough.
        let mut links = std::collections::HashSet::new();
        let mut list = self.sounds();
        list.retain(|x| x.0.link == 0 || links.insert(x.0.link));
        if list.is_empty() {
            return self.complain("Select a clip with sound first");
        }
        let (store, fps) = (self.store.clone(), self.t().fps);
        self.run_job("Listen for pauses", PathBuf::new(), Lane::Analysis, move |c| {
            let total: i64 = list.iter().map(|x| x.0.duration).sum();
            let (mut heard, mut done) = (Vec::new(), 0);
            for (clip, m) in list {
                let pcm = store.open(&m);
                wait(&pcm, c)?;
                let mut levels = Vec::with_capacity(clip.duration as usize);
                for f in 0..clip.duration {
                    if f % 500 == 0 {
                        if c.stopped() {
                            return Err("Cancelled".into());
                        }
                        c.progress(done + f, total);
                    }
                    let (a, b) = (clip.source_us(f, fps), clip.source_us(f + 1, fps));
                    levels.push(yc_media::level(&pcm, a.min(b), a.max(b)));
                }
                done += clip.duration;
                heard.push(Heard { clip, levels });
            }
            let all: Vec<f32> = heard.iter().flat_map(|h| &h.levels).copied().collect();
            let below_db = yc_media::suggest(&all);
            Ok(Box::new(move |a: &mut App| {
                let old = a.pauses.take();
                let (shortest_s, keep_s, ripple) = old.map_or((0.5, 0.12, true), |o| (o.shortest_s, o.keep_s, o.ripple));
                a.pauses = Some(PauseTool { heard, below_db, shortest_s, keep_s, ripple });
            }))
        });
    }

    /// Cuts the pauses out, as one step.
    pub fn remove_pauses(&mut self) {
        let Some(tool) = self.pauses.take() else { return };
        let linked = self.linked;
        let (cuts, kept) = tool.found(self.t(), linked);
        // Two voices that pause together have one pause.
        let n = cuts.iter().flat_map(|c| &c.1).collect::<std::collections::HashSet<_>>().len();
        if n == 0 {
            return self.complain("There is no pause to cut out");
        }
        let fixed = self.t().video.iter().chain(&self.t().audio).chain(&self.t().subtitle).any(|t| (t.locked || !t.sync_lock) && !t.clips.is_empty());
        if let Some(frames) = self.edit("Remove Pauses", |t| t.cut_out(&cuts, linked, tool.ripple)) {
            let s = frames as f64 / self.t().fps.as_f64();
            let mut text = format!("Cut out {n} {}, {s:.1} seconds", if n == 1 { "pause" } else { "pauses" });
            if kept > 0 {
                text += &format!(". {kept} stayed, because a title or sound lies in them");
            }
            if tool.ripple && fixed {
                text += ". Locked tracks and tracks without sync lock did not move";
            }
            self.say(text);
        }
    }

    // ---- beats ----

    /// Puts a marker on every beat of the chosen clips. Cuts and clips snap to them.
    pub fn find_beats(&mut self) {
        let list = self.sounds();
        if list.is_empty() {
            return self.complain("Select a clip with music first");
        }
        let (store, fps) = (self.store.clone(), self.t().fps);
        self.run_job("Find the beat", PathBuf::new(), Lane::Analysis, move |c| {
            let mut found = Vec::new();
            for (clip, m) in &list {
                let pcm = store.open(m);
                wait(&pcm, c)?;
                let (a, b) = (clip.source_in_us, clip.source_in_us + clip.span_us(clip.duration, fps));
                let Some(beats) = yc_media::beats(&pcm, a, b, &|| c.stopped(), &mut |k| c.part(k)) else { continue };
                // From times of the source to frames of the clip, whatever its speed.
                let mut at = Vec::new();
                let mut f = 0;
                let times: Vec<i64> = if clip.reverse { beats.at_us.iter().rev().copied().collect() } else { beats.at_us.clone() };
                for us in times {
                    while f < clip.duration && if clip.reverse { clip.source_us(f, fps) > us } else { clip.source_us(f, fps) < us } {
                        f += 1;
                    }
                    if f < clip.duration {
                        // The frame that is nearer.
                        let near = f > 0 && (clip.source_us(f - 1, fps) - us).abs() < (clip.source_us(f, fps) - us).abs();
                        at.push(if near { f - 1 } else { f });
                    }
                }
                at.dedup();
                found.push((clip.id, beats.bpm * clip.speed as f32, at));
            }
            if c.stopped() {
                return Err("Cancelled".into());
            }
            if found.is_empty() {
                return Err("No steady beat was found".into());
            }
            Ok(Box::new(move |a: &mut App| {
                let done = a.edit("Find the Beat", |t| {
                    for (id, _, at) in &found {
                        let c = t.clip_mut(*id).ok_or(EditError::NoSuchClip)?;
                        c.markers.retain(|m| m.name != BEAT);
                        c.markers.extend(at.iter().map(|f| Marker { frame: *f, name: BEAT.into(), note: String::new(), color: crate::theme::MARKER_COLORS[5] }));
                        c.markers.sort_by_key(|m| m.frame);
                    }
                    Ok(())
                });
                if done.is_some() {
                    let n: usize = found.iter().map(|f| f.2.len()).sum();
                    a.say(format!("{n} beats at {:.0} per minute. Clips and cuts snap to them.", found[0].1));
                }
            }))
        });
    }

    pub fn has_beats(&self) -> bool {
        self.with_links(&self.selected()).iter().any(|i| self.t().clip(*i).is_some_and(|c| c.markers.iter().any(|m| m.name == BEAT)))
    }

    pub fn forget_beats(&mut self) {
        let ids = self.with_links(&self.selected());
        self.edit("Remove Beats", |t| {
            for id in &ids {
                if let Some(c) = t.clip_mut(*id) {
                    c.markers.retain(|m| m.name != BEAT);
                }
            }
            Ok(())
        });
    }

    // ---- loudness ----

    /// Sets the volume of the chosen clips so that they are equally loud, without clipping.
    pub fn even_loudness(&mut self, target: f64) {
        let list = self.sounds();
        if list.is_empty() {
            return self.complain("Select clips with sound first");
        }
        let (store, fps) = (self.store.clone(), self.t().fps);
        self.run_job("Measure loudness", PathBuf::new(), Lane::Analysis, move |c| {
            let (mut gains, n) = (Vec::new(), list.len() as i64);
            for (i, (clip, m)) in list.iter().enumerate() {
                let pcm = store.open(m);
                wait(&pcm, c)?;
                let (mut at, end) = (clip.source_in_us * 48 / 1000, (clip.source_in_us + clip.span_us(clip.duration, fps)) * 48 / 1000);
                let (mut meter, mut buf) = (Loudness::default(), vec![0.0; 9600]);
                while at < end {
                    if c.stopped() {
                        return Err("Cancelled".into());
                    }
                    let k = ((end - at) as usize * 2).min(buf.len());
                    pcm.read(at, &mut buf[..k]);
                    meter.push(&buf[..k]);
                    at += (k / 2) as i64;
                }
                c.progress(i as i64 + 1, n);
                // Below this there is nothing to hear.
                if meter.integrated() > -65.0 {
                    // The loudest place stays a decibel under the limit.
                    let (want, most) = (target - meter.integrated(), -1.0 - meter.true_peak());
                    gains.push((clip.id, want.min(most), meter.integrated() + want.min(most)));
                }
            }
            if gains.is_empty() {
                return Err("These clips are silent".into());
            }
            Ok(Box::new(move |a: &mut App| {
                let done = a.edit("Even Out Loudness", |t| {
                    for (id, db, _) in &gains {
                        t.clip_mut(*id).ok_or(EditError::NoSuchClip)?.params.modify(ParamId::Volume, |v| {
                            // A curve moves as a whole and keeps its shape.
                            let first = v.keys.first().map_or(*db, |k| db - k.value);
                            v.base = (db * 10.0).round() / 10.0;
                            v.keys.iter_mut().for_each(|k| k.value = (k.value + first).clamp(-96.0, 24.0));
                        });
                    }
                    Ok(())
                });
                if done.is_some() {
                    a.say(told(target, &gains.iter().map(|g| g.2).collect::<Vec<_>>()));
                }
            }))
        });
    }

    // ---- captions from speech ----

    /// The program for it: the chosen one, or one that is installed.
    pub fn speech_program(&self) -> Option<PathBuf> {
        let own = &self.prefs.speech_program;
        if !own.as_os_str().is_empty() { Some(own.clone()).filter(|p| p.is_file()) } else { yc_media::find_speech_program() }
    }

    pub fn captions_from_speech(&mut self, track: Option<usize>, translate: bool, letters: u32) {
        let Some(program) = self.speech_program() else { return self.complain("The speech program was not found") };
        let model = self.prefs.speech_model.clone();
        if !model.is_file() {
            return self.complain("Choose a speech model first");
        }
        let t = self.t();
        let range = t.marked_range().unwrap_or((0, t.duration()));
        if range.0 >= range.1 {
            return self.complain("The timeline is empty");
        }
        let speech = Speech { program, model, language: self.prefs.speech_language.clone(), translate, letters };
        let mut p = (**self.doc.project()).clone();
        if let Some(only) = track {
            for (i, x) in p.timeline_mut().audio.iter_mut().enumerate() {
                (x.muted, x.solo) = (i != only, false);
            }
        }
        let (p, store, timeline) = (Arc::new(p), self.store.clone(), self.t().id);
        self.run_job("Captions from speech", PathBuf::new(), Lane::Analysis, move |c| {
            let wav = yc_media::cache_dir().join(format!("speech-{}-{}.wav", std::process::id(), now()));
            std::fs::create_dir_all(wav.parent().unwrap()).map_err(|e| e.to_string())?;
            let r = mixdown(&p, range, &store, &wav, c).and_then(|_| yc_media::transcribe(&wav, &speech, &c.cancel, |k| c.part(0.15 + 0.85 * k)));
            let _ = std::fs::remove_file(&wav);
            let cues = yc_media::only_speech(r?);
            if cues.is_empty() {
                return Err("No speech was heard".into());
            }
            Ok(Box::new(move |a: &mut App| {
                if a.t().id != timeline {
                    return a.complain("Another timeline is open now; the captions were not added");
                }
                let n = cues.len();
                if a.edit("Captions from Speech", |t| t.add_captions(&cues, range.0)).is_some() {
                    a.prefs.layout.shelf = crate::prefs::Shelf::Captions;
                    a.say(format!("{n} captions. Read them through: names and numbers are often misheard."));
                }
            }))
        });
    }

    // ---- other shapes ----

    /// Turns the film into another shape, as a timeline of its own when `copy`.
    pub fn reframe(&mut self, width: u32, height: u32, fill: bool, copy: bool) {
        let done = self.edit_project("Change Shape", |p| {
            if copy {
                let mut t = p.timeline().clone();
                t.id = p.new_id();
                t.name = format!("{} {}", t.name, shape(width, height));
                p.timelines.push(t);
                p.active = p.timelines.len() - 1;
            }
            p.reframe(width, height, fill);
            Ok(())
        });
        if done.is_some() {
            if copy {
                self.after_switch();
            }
            self.say(format!("The film is {width}×{height} now"));
        }
    }

    // ---- missing files ----

    /// Looks for every missing file by its name in a folder and the folders inside it.
    pub fn find_missing(&mut self, folder: PathBuf) {
        let lost: Vec<_> = self.doc.project().media.iter().filter(|m| !m.path.exists()).cloned().collect();
        if lost.is_empty() {
            return self.say("No media are missing");
        }
        self.run_job("Look for missing media", folder.clone(), Lane::Analysis, move |c| {
            let mut wanted: HashMap<std::ffi::OsString, Vec<Arc<MediaItem>>> = HashMap::new();
            for m in lost {
                wanted.entry(m.path.file_name().unwrap_or_default().to_os_string()).or_default().push(m);
            }
            let total = wanted.values().map(Vec::len).sum::<usize>();
            let (mut dirs, mut found, mut seen) = (vec![(folder, 0)], Vec::new(), 0);
            while let Some((d, depth)) = dirs.pop() {
                for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
                    seen += 1;
                    if c.stopped() {
                        return Err("Cancelled".into());
                    }
                    let Ok(kind) = e.file_type() else { continue };
                    if kind.is_dir() && depth < 12 {
                        dirs.push((e.path(), depth + 1));
                    } else if let Some(list) = (!kind.is_dir()).then(|| wanted.get(&e.file_name())).flatten() {
                        // Of the same name and not the same length is another file.
                        if let Ok(new) = yc_media::probe(&e.path()) {
                            let (right, rest): (Vec<_>, Vec<_>) = list.iter().cloned().partition(|m| m.kind == new.kind && (m.duration_us - new.duration_us).abs() < 500_000);
                            found.extend(right.into_iter().map(|m| (m.id, new.clone())));
                            if rest.is_empty() { wanted.remove(&e.file_name()) } else { wanted.insert(e.file_name(), rest) };
                        }
                    }
                }
                if wanted.is_empty() || seen > 400_000 {
                    break;
                }
            }
            if found.is_empty() {
                return Err("None of the missing files is in this folder".into());
            }
            Ok(Box::new(move |a: &mut App| {
                let n = found.len();
                a.relink_all(found);
                a.say(format!("Found {n} of {total} missing files"));
            }))
        });
    }

    // ---- earlier versions ----

    fn backup_dir(&self) -> Option<PathBuf> {
        self.data_dir.as_ref().map(|d| d.join("backups"))
    }

    /// Keeps the project as it is now among the earlier versions of its file.
    pub fn keep_version(&self) {
        let (Some(dir), Some(path), true) = (self.backup_dir(), self.doc.path.clone(), self.prefs.backups > 0) else { return };
        let (p, most) = (self.doc.project().clone(), self.prefs.backups);
        std::thread::spawn(move || store_version(&dir, &path, &p, most));
    }

    /// Earlier versions of the open project: when they were kept, newest first.
    pub fn versions(&self) -> Vec<(u64, PathBuf)> {
        let (Some(dir), Some(path)) = (self.backup_dir(), &self.doc.path) else { return Vec::new() };
        list_versions(&dir, path)
    }

    /// Opens an earlier version as the unsaved state of the project, so saving replaces the file
    /// and not saving changes nothing.
    pub fn open_version(&mut self, file: &Path) {
        let path = self.doc.path.clone();
        self.keep_version();
        if !self.recover(file) {
            return;
        }
        self.doc.path = path;
        self.say("This is the earlier version. Save to keep it, or open the project again to go back.");
    }
}

/// Writes the sound of a stretch of the timeline for the speech program.
fn mixdown(p: &Arc<Project>, range: (i64, i64), store: &PcmStore, wav: &Path, c: &crate::jobs::Control) -> Result<(), String> {
    let t = p.timeline();
    let mut mixer = Mixer::new(store.clone());
    for s in mixer.prepare(p, t) {
        wait(&s, c)?;
    }
    let mut out = SpeechFile::create(wav)?;
    let (first, last) = (t.fps.frames_to_samples(range.0), t.fps.frames_to_samples(range.1));
    let mut block = vec![0.0f32; 4096];
    let mut at = first;
    while at < last {
        if c.stopped() {
            return Err("Cancelled".into());
        }
        let n = ((last - at) as usize).min(2048);
        mixer.mix(p, t, at, &mut block[..n * 2]);
        out.write(&block[..n * 2])?;
        at += n as i64;
        c.part(0.15 * (at - first) as f32 / (last - first) as f32);
    }
    out.finish()
}

/// 16:9, 9:16 and so on.
pub fn shape(w: u32, h: u32) -> String {
    let r = w as f64 / h.max(1) as f64;
    let known = [(16, 9), (9, 16), (1, 1), (4, 5), (5, 4), (4, 3), (3, 4), (21, 9)];
    known.iter().find(|(a, b)| (r / (*a as f64 / *b as f64) - 1.0).abs() < 0.015).map_or(format!("{w}×{h}"), |(a, b)| format!("{a}:{b}"))
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// The folder of a project's versions: its name, and a number made from its path.
fn version_dir(dir: &Path, project: &Path) -> PathBuf {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    project.hash(&mut h);
    dir.join(format!("{}-{:08x}", project.file_stem().unwrap_or_default().to_string_lossy(), h.finish() as u32))
}

fn list_versions(dir: &Path, project: &Path) -> Vec<(u64, PathBuf)> {
    let files = std::fs::read_dir(version_dir(dir, project)).into_iter().flatten().flatten().map(|e| e.path());
    let mut v: Vec<(u64, PathBuf)> = files.filter(|p| p.extension().is_some_and(|e| e == PROJECT_EXT)).filter_map(|p| Some((p.file_stem()?.to_str()?.parse().ok()?, p.clone()))).collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.0));
    v
}

fn store_version(dir: &Path, project: &Path, p: &Project, most: usize) {
    let folder = version_dir(dir, project);
    let _ = std::fs::create_dir_all(&folder);
    let _ = yc_core::document::write_project(p, &folder.join(format!("{}.{PROJECT_EXT}", now())));
    for (_, old) in list_versions(dir, project).into_iter().skip(most.max(1)) {
        let _ = std::fs::remove_file(old);
    }
}

/// "5 minutes ago", for a list of versions.
pub fn ago(then: u64) -> String {
    let s = now().saturating_sub(then);
    let text = |n: u64, what: &str| format!("{n} {what}{} ago", if n == 1 { "" } else { "s" });
    match s {
        0..60 => "Just now".into(),
        60..3600 => text(s / 60, "minute"),
        3600..86400 => text(s / 3600, "hour"),
        _ => text(s / 86400, "day"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_are_kept_and_the_oldest_go() {
        let dir = std::env::temp_dir().join(format!("yc-versions-{}", std::process::id()));
        let file = Path::new("/films/one.yacut");
        let folder = version_dir(&dir, file);
        std::fs::create_dir_all(&folder).unwrap();
        for t in [100, 200, 300] {
            std::fs::write(folder.join(format!("{t}.{PROJECT_EXT}")), "{}").unwrap();
        }
        store_version(&dir, file, &Project::new("one"), 3);
        let v = list_versions(&dir, file);
        assert_eq!(v.iter().map(|x| x.0).skip(1).collect::<Vec<_>>(), [300, 200]);
        assert!(Document::load(&v[0].1).is_ok());
        // Another project of the same name has its own.
        assert!(list_versions(&dir, Path::new("/other/one.yacut")).is_empty());
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn loudness_is_told_as_it_came_out() {
        assert_eq!(told(-16.0, &[-16.0]), "1 clip brought to -16 LUFS");
        assert_eq!(told(-16.0, &[-16.0, -16.04, -19.3]), "2 clips brought to -16 LUFS, 1 clip only to -19.3 LUFS, because louder peaks would be cut off");
        assert_eq!(told(-16.0, &[-17.0, -18.2]), "2 clips only to -18.2 or more LUFS, because louder peaks would be cut off");
    }

    #[test]
    fn shapes_have_names() {
        assert_eq!([shape(1920, 1080), shape(1080, 1920), shape(1080, 1350), shape(1000, 333)], ["16:9", "9:16", "4:5", "1000×333"]);
    }
}
