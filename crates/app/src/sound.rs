// SPDX-License-Identifier: GPL-3.0-or-later
//! What the Audio page does besides playing: whose effects are shown, writing automation, and
//! recording a voice onto an armed track.

use crate::app::App;
use crate::audio_in::{Recorder, Take};
use std::collections::BTreeSet;
use std::path::PathBuf;
use std::time::Instant;
use yc_core::*;

/// Whose chain of effects.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Owner {
    Clip(Id),
    Track(Id),
    Bus(Id),
    Main,
}

impl Owner {
    pub fn chain(self, t: &Timeline) -> Option<&Vec<AudioFx>> {
        match self {
            Owner::Clip(id) => t.clip(id).map(|c| &c.audio_fx),
            Owner::Track(id) => t.audio.iter().find(|t| t.id == id).map(|t| &t.fx),
            Owner::Bus(id) => t.bus(id).map(|b| &b.fx),
            Owner::Main => Some(&t.master_fx),
        }
    }

    pub fn chain_mut(self, t: &mut Timeline) -> Option<&mut Vec<AudioFx>> {
        match self {
            Owner::Clip(id) => t.clip_mut(id).map(|c| &mut c.audio_fx),
            Owner::Track(id) => t.audio.iter_mut().find(|t| t.id == id).map(|t| &mut t.fx),
            Owner::Bus(id) => t.buses.iter_mut().find(|b| b.id == id).map(|b| &mut b.fx),
            Owner::Main => Some(&mut t.master_fx),
        }
    }

    pub fn automation(self, t: &mut Timeline) -> Option<&mut Automation> {
        match self {
            Owner::Clip(_) => None,
            Owner::Track(id) => t.audio.iter_mut().find(|t| t.id == id).map(|t| &mut t.automation),
            Owner::Bus(id) => t.buses.iter_mut().find(|b| b.id == id).map(|b| &mut b.automation),
            Owner::Main => Some(&mut t.master_automation),
        }
    }

    pub fn curve(self, t: &Timeline, k: Auto) -> Option<&Anim> {
        match self {
            Owner::Clip(_) => None,
            Owner::Track(id) => t.audio.iter().find(|t| t.id == id)?.automation.get(&k),
            Owner::Bus(id) => t.bus(id)?.automation.get(&k),
            Owner::Main => t.master_automation.get(&k),
        }
    }

    /// The number the mixer knows it by.
    pub fn id(self) -> Id {
        match self {
            Owner::Clip(id) | Owner::Track(id) | Owner::Bus(id) => id,
            Owner::Main => 0,
        }
    }

    pub fn name(self, t: &Timeline) -> String {
        match self {
            Owner::Clip(id) => t.clip(id).map_or(String::new(), |c| c.name.clone()),
            Owner::Track(id) => {
                t.audio.iter().position(|t| t.id == id).map_or(String::new(), |i| t.track_name(TrackRef::audio(i)))
            }
            Owner::Bus(id) => t.bus(id).map_or(String::new(), |b| b.name.clone()),
            Owner::Main => "Main".into(),
        }
    }

    /// Fader, pan.
    pub fn level(self, t: &Timeline) -> (f64, f64) {
        match self {
            Owner::Clip(_) => (0.0, 0.0),
            Owner::Track(id) => t.audio.iter().find(|t| t.id == id).map_or((0.0, 0.0), |t| (t.gain_db, t.pan)),
            Owner::Bus(id) => t.bus(id).map_or((0.0, 0.0), |b| (b.gain_db, b.pan)),
            Owner::Main => (t.master_db, 0.0),
        }
    }

    pub fn set_level(self, t: &mut Timeline, k: Auto, v: f64) {
        match (self, k) {
            (Owner::Track(id), _) => {
                if let Some(t) = t.audio.iter_mut().find(|t| t.id == id) {
                    if k == Auto::Volume { t.gain_db = v } else { t.pan = v }
                }
            }
            (Owner::Bus(id), _) => {
                if let Some(b) = t.buses.iter_mut().find(|b| b.id == id) {
                    if k == Auto::Volume { b.gain_db = v } else { b.pan = v }
                }
            }
            (Owner::Main, Auto::Volume) => t.master_db = v,
            _ => {}
        }
    }
}

pub struct Recording {
    recorder: Recorder,
    track: Id,
    from: i64,
    /// When the frame it starts at was heard.
    began: Option<Instant>,
}

#[derive(Default)]
pub struct SoundState {
    /// The effect whose window is open.
    pub editor: Option<(Owner, usize)>,
    /// Strips whose fader and pan write automation.
    pub write: BTreeSet<Id>,
    /// Where the movement written now began, and the last frame written.
    pub writing: Option<(i64, i64)>,
    /// Tracks that show their automation curve.
    pub show_curves: bool,
    pub recording: Option<Recording>,
    /// Loudness that is aimed for, LUFS.
    pub target: f64,
    /// Level of the microphone while recording.
    pub input: f32,
    pub microphones: Vec<String>,
}

impl App {
    pub fn armed(&self) -> Option<usize> {
        self.t().audio.iter().position(|t| t.armed)
    }

    pub fn is_recording(&self) -> bool {
        self.sound.recording.is_some()
    }

    /// Track and frames of the recording that is going on.
    pub fn recording_span(&self) -> Option<(Id, i64, i64)> {
        self.sound.recording.as_ref().map(|r| (r.track, r.from, self.playhead()))
    }

    /// Where recordings go: next to the project, or with the program's own files.
    fn recording_file(&self) -> PathBuf {
        let folder = match &self.doc.path {
            Some(p) => p.with_file_name(format!("{} Recordings", p.file_stem().unwrap_or_default().to_string_lossy())),
            None => self.data_dir.clone().unwrap_or_else(std::env::temp_dir).join("Recordings"),
        };
        (1..).map(|i| folder.join(format!("Voice {i:03}.wav"))).find(|p| !p.exists()).unwrap()
    }

    pub fn toggle_record(&mut self) {
        if self.is_recording() {
            return self.stop_recording();
        }
        let Some(i) = self.armed().or(self.audio_target) else { return self.complain("Choose a track to record on") };
        let Some(track) = self.t().audio.get(i).filter(|t| !t.locked).map(|t| t.id) else {
            return self.complain("The track is locked");
        };
        self.pause_all();
        let file = self.recording_file();
        match Recorder::start(&self.prefs.microphone, &file) {
            Ok(recorder) => {
                let from = self.playhead();
                self.sound.recording = Some(Recording { recorder, track, from, began: None });
                // Past the last clip as well.
                let end = from + 6 * 3600 * self.t().fps.timecode_base();
                self.player.play(1.0, Some((0, end)));
            }
            Err(e) => self.complain(format!("Cannot record: {e}")),
        }
    }

    pub fn stop_recording(&mut self) {
        self.pause_all();
        let Some(r) = self.sound.recording.take() else { return };
        self.sound.input = 0.0;
        match r.recorder.stop() {
            Ok(take) => self.lay_recording(take, r.track, r.from, r.began),
            Err(e) => self.complain(format!("Recording failed: {e}")),
        }
    }

    /// Puts a recording on its track, so that it lies where it was spoken.
    pub fn lay_recording(&mut self, take: Take, track: Id, from: i64, began: Option<Instant>) {
        let item = match yc_media::probe(&take.file) {
            Ok(i) => i,
            Err(e) => return self.complain(format!("Cannot read the recording: {e}")),
        };
        // The microphone runs before the first picture shows; that part stays in the file.
        let lead = began.map_or(0, |b| b.saturating_duration_since(take.first).as_micros() as i64);
        if lead + 100_000 > item.duration_us {
            return self.say("The recording was too short");
        }
        let id = self.edit_project("Record", |p| {
            let media = p.add_media(item);
            let range = (lead, p.media_item(media).unwrap().duration_us);
            let clips = p.make_clips(media, Some(range), 1);
            let t = p.timeline_mut();
            let index = t.audio.iter().position(|t| t.id == track).ok_or(EditError::NoTrack)?;
            t.source_edit(clips, edit::SourceEdit::Overwrite, None, Some(index), from).map(|r| r.0)
        });
        if let Some(ids) = id {
            self.pick = crate::app::Pick::Clips(ids);
            self.player.seek(from);
        }
    }

    /// Called for every picture of the window.
    pub fn sync_sound(&mut self) {
        let began = self.player.began();
        let playing = self.player.is_playing();
        let Some(r) = &mut self.sound.recording else { return };
        if r.began.is_none() {
            r.began = began.map(|b| b.0);
        }
        self.sound.input = r.recorder.level().max(self.sound.input * 0.8);
        if r.recorder.has_failed() || !playing {
            self.stop_recording();
        }
    }

    /// Sets a fader or pan. With automation on, the movement is recorded over the frames that
    /// pass meanwhile.
    pub fn move_strip(&mut self, owner: Owner, k: Auto, v: f64, live: bool) {
        let label = if k == Auto::Volume { "Track Level" } else { "Pan" };
        let writing = self.sound.write.contains(&owner.id());
        let moving = owner.curve(self.t(), k).is_some_and(|a| a.is_animated());
        let now = self.playhead();
        if !writing {
            let shift = owner.curve(self.t(), k).map_or(0.0, |a| a.at(now));
            // The fader shows the sum; what the curve does not make up stays in the fader.
            let v = if moving { v - shift } else { v };
            return crate::ui::inspector::change_timeline(self, label, live, |t| owner.set_level(t, k, v));
        }
        let (from, last) = *self.sound.writing.get_or_insert((now, now));
        crate::ui::inspector::change_timeline(self, "Write Automation", live, |t| {
            let base = if k == Auto::Volume { owner.level(t).0 } else { owner.level(t).1 };
            let Some(a) = owner.automation(t) else { return };
            let a = a.entry(k).or_default();
            if !a.is_animated() {
                // Before the first movement everything stays as it was.
                a.set_key(from.min(now), a.base);
            }
            a.keys.retain(|x| x.frame <= last.min(now) || x.frame > now);
            let (lo, hi) = if k == Auto::Volume { (-96.0, 24.0) } else { (-2.0, 2.0) };
            a.set_key(now, (v - base).clamp(lo, hi));
        });
        self.sound.writing = Some((from, now));
        if !live {
            self.end_writing(owner, k);
        }
    }

    /// Ends a movement: keys that straight lines replace go.
    pub fn end_writing(&mut self, owner: Owner, k: Auto) {
        if let Some((from, to)) = self.sound.writing.take() {
            if self.doc.in_gesture() {
                let now = self.doc.project().clone();
                let _ = self.doc.update(|p| {
                    *p = (*now).clone();
                    if let Some(a) = owner.automation(p.timeline_mut()).and_then(|a| a.get_mut(&k)) {
                        a.simplify(from..=to, if k == Auto::Volume { 0.25 } else { 0.01 });
                    }
                    Ok(())
                });
            }
        }
        self.doc.commit();
    }
}
