// SPDX-License-Identifier: GPL-3.0-or-later
//! Compound and multicam clips in the window: making them, going inside and back, choosing
//! and cutting cameras.

use crate::app::*;
use std::collections::HashMap;
use yc_core::nest::Angle;
use yc_core::*;

/// How the cameras of a multicam clip are lined up.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SyncBy {
    #[default]
    Sound,
    Timecode,
    Start,
}

impl SyncBy {
    pub const ALL: [SyncBy; 3] = [SyncBy::Sound, SyncBy::Timecode, SyncBy::Start];
    pub fn label(self) -> &'static str {
        match self {
            SyncBy::Sound => "Sound",
            SyncBy::Timecode => "Timecode",
            SyncBy::Start => "First frame",
        }
    }
}

impl App {
    pub fn make_compound(&mut self) {
        let ids = self.with_links(&self.selected());
        if ids.is_empty() {
            return self.complain("Select the clips first");
        }
        if let Some(new) = self.edit_project("New Compound Clip", |p| p.make_compound(&ids)) {
            self.pick = Pick::Clips(new);
        }
    }

    pub fn decompose(&mut self) {
        let Some(id) = self.selected().into_iter().find(|i| self.t().clip(*i).is_some_and(|c| c.nested_id().is_some())) else {
            return self.complain("Select a compound clip first");
        };
        if let Some(new) = self.edit_project("Decompose in Place", |p| p.decompose(id)) {
            self.pick = Pick::Clips(new);
        }
    }

    /// Shows the inside of a compound or multicam clip in the timeline.
    pub fn open_nested(&mut self, id: Id) {
        let Some(i) = self.doc.project().timelines.iter().position(|t| t.id == id) else { return };
        let from = (self.t().id, self.playhead());
        self.switch_timeline(i);
        self.trail.push(from);
    }

    pub fn open_selected(&mut self) {
        let id = self.selected().into_iter().find_map(|i| self.t().clip(i)?.nested_id());
        match id {
            Some(id) => self.open_nested(id),
            None => self.complain("Select a compound clip first"),
        }
    }

    /// Back to the timeline this one was opened from.
    pub fn leave_nested(&mut self) {
        while let Some((id, frame)) = self.trail.pop() {
            if let Some(i) = self.doc.project().timelines.iter().position(|t| t.id == id) {
                let trail = std::mem::take(&mut self.trail);
                self.switch_timeline(i);
                self.trail = trail;
                self.player.seek(frame);
                return;
            }
        }
    }

    // ---- multicam ----

    pub fn multicam_dialog(&mut self) {
        let project = self.doc.project();
        let picked: Vec<Id> = self.pool_pick.iter().copied().filter(|i| project.media_item(*i).is_some_and(|m| m.kind != MediaKind::Image)).collect();
        if picked.len() < 2 {
            return self.complain("Select two or more recordings in the Media Pool first");
        }
        self.dialog = Some(Dialog::Multicam { media: picked, by: SyncBy::Sound });
    }

    /// Lines the recordings up beside the window and makes the clip when done.
    pub fn make_multicam(&mut self, media: Vec<Id>, by: SyncBy) {
        let project = self.doc.project().clone();
        let items: Vec<_> = media.iter().filter_map(|m| project.media_item(*m).cloned()).collect();
        let store = self.store.clone();
        self.run_job("Line up cameras", Default::default(), Lane::Analysis, move |c| {
            let mut lost = Vec::new();
            let offsets: Vec<i64> = match by {
                SyncBy::Start => vec![0; items.len()],
                SyncBy::Timecode => items.iter().map(|m| m.fps.frames_to_us(m.start_timecode)).collect(),
                SyncBy::Sound => {
                    let sounds: Vec<_> = items.iter().map(|m| m.has_audio.then(|| store.open(m))).collect();
                    for (i, s) in sounds.iter().flatten().enumerate() {
                        while !s.is_done() {
                            if c.stopped() {
                                return Err("Cancelled".into());
                            }
                            std::thread::sleep(std::time::Duration::from_millis(20));
                        }
                        c.progress(i as i64 + 1, 2 * sounds.len() as i64);
                    }
                    // Everything is compared with the longest recording.
                    let base = (0..items.len()).filter(|i| sounds[*i].is_some()).max_by_key(|i| items[*i].duration_us).ok_or("None of these recordings has sound")?;
                    let mut out = vec![0; items.len()];
                    for i in (0..items.len()).filter(|i| *i != base) {
                        let found = sounds[i].as_ref().and_then(|s| yc_media::offset_between(sounds[base].as_ref().unwrap(), s));
                        match found.filter(|f| f.1 > 0.25) {
                            Some((us, _)) => out[i] = us,
                            None => lost.push(items[i].name.clone()),
                        }
                        c.progress((items.len() + i + 1) as i64, 2 * items.len() as i64);
                    }
                    out
                }
            };
            let angles: Vec<Angle> = items.iter().zip(offsets).map(|(m, offset_us)| Angle { media: m.id, offset_us }).collect();
            Ok(Box::new(move |a: &mut App| {
                let made = a.edit_project("New Multicam Clip", |p| {
                    let id = p.make_multicam(&angles)?;
                    let clips = p.make_nested(id, None);
                    let t = p.timeline_mut();
                    let at = t.duration();
                    t.source_edit(clips, edit::SourceEdit::Overwrite, Some(0), Some(0), at).map(|r| r.0)
                });
                if let Some(ids) = made {
                    let at = ids.first().and_then(|i| a.t().clip(*i)).map_or(0, |c| c.start);
                    a.pick = Pick::Clips(ids);
                    a.player.seek(at);
                    a.view.fit_next = true;
                    a.multicam_view = true;
                }
                if !lost.is_empty() {
                    a.complain(format!("No common sound found for: {}", lost.join(", ")));
                }
            }))
        });
    }

    /// The multicam clip under the playhead, topmost first, and its cameras.
    pub fn multicam_at(&self, frame: i64) -> Option<(Id, usize)> {
        let p = self.doc.project();
        let t = p.timeline();
        t.video.iter().rev().filter(|t| t.enabled && !t.locked).filter_map(|t| t.clip_at(frame)).find_map(|c| {
            let n = p.angles(c);
            (n > 0).then_some((c.id, n))
        })
    }

    /// Shows a camera from the playhead on. `cut` leaves what comes before as it is; the sound
    /// follows when `sound` is set.
    pub fn choose_angle(&mut self, angle: usize, cut: bool) {
        let at = self.playhead();
        let Some((id, n)) = self.multicam_at(at) else { return self.complain("There is no multicam clip under the playhead") };
        if angle >= n {
            return;
        }
        let sound = self.multicam_sound;
        self.edit_project("Switch Angle", |p| {
            let link = p.timeline().clip(id).map_or(0, |c| c.link);
            let audio: Vec<Id> = p.timeline().audio.iter().filter(|t| !t.locked).filter_map(|t| t.clip_at(at)).filter(|c| link != 0 && c.link == link).map(|c| c.id).collect();
            if cut {
                // Picture and sound are cut together, so they stay a pair.
                let mut both = vec![id];
                both.extend(&audio);
                let right = p.timeline_mut().split(&both, at)?;
                let target = right.first().copied().unwrap_or(id);
                p.cut_to_angle(target, at, angle, false)?;
                if sound {
                    for a in right.iter().skip(1).copied().chain(audio.iter().copied().filter(|_| right.is_empty())) {
                        p.timeline_mut().clip_mut(a).ok_or(EditError::NoSuchClip)?.angle = Some(angle);
                    }
                }
            } else {
                p.cut_to_angle(id, at, angle, false)?;
                if sound {
                    for a in audio {
                        p.timeline_mut().clip_mut(a).ok_or(EditError::NoSuchClip)?.angle = Some(angle);
                    }
                }
            }
            Ok(())
        });
    }

    /// Puts linked sound that was recorded apart under its picture: selected clips are lined up
    /// by what is heard in them.
    pub fn sync_by_sound(&mut self) {
        let t = self.t();
        let ids = self.selected();
        let clips: Vec<_> = ids.iter().filter_map(|i| t.clip(*i).cloned()).filter(|c| c.media_id().is_some()).collect();
        let mut by_media: HashMap<Id, std::sync::Arc<Clip>> = HashMap::new();
        for c in clips {
            by_media.entry(c.media_id().unwrap()).or_insert(c);
        }
        let project = self.doc.project().clone();
        let mut list: Vec<_> = by_media.into_values().filter_map(|c| Some((project.media_item(c.media_id()?)?.clone(), c))).filter(|x| x.0.has_audio).collect();
        if list.len() < 2 {
            return self.complain("Select clips of two or more recordings with sound");
        }
        list.sort_by_key(|x| (!x.0.has_video(), x.1.start));
        let store = self.store.clone();
        self.run_job("Line up by sound", Default::default(), Lane::Analysis, move |c| {
            let sounds: Vec<_> = list.iter().map(|x| store.open(&x.0)).collect();
            for s in &sounds {
                while !s.is_done() && !c.stopped() {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                }
            }
            let mut moves = Vec::new();
            for i in 1..list.len() {
                let (us, sure) = yc_media::offset_between(&sounds[0], &sounds[i]).ok_or("No common sound was found")?;
                if sure < 0.25 {
                    return Err("No common sound was found".into());
                }
                moves.push((list[0].1.id, list[i].1.id, us));
            }
            Ok(Box::new(move |a: &mut App| {
                a.edit("Line Up by Sound", |t| {
                    for (base, id, us) in &moves {
                        let (b, c) = (t.clip(*base).ok_or(EditError::NoSuchClip)?.clone(), t.clip(*id).ok_or(EditError::NoSuchClip)?.clone());
                        // Where the first sample of each recording would lie on the timeline.
                        let zero = t.fps.frames_to_us(b.start) - b.source_in_us;
                        let want = t.fps.us_to_frames_round(zero + us + c.source_in_us);
                        let group = t.with_linked(&[*id]);
                        t.move_clips(&group, want - c.start, 0, t.find(*id).unwrap().0.kind, false)?;
                    }
                    Ok(())
                });
            }))
        });
    }
}
