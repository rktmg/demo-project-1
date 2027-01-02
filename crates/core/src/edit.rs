// SPDX-License-Identifier: GPL-3.0-or-later
//! Editing operations on a timeline. Each one either succeeds completely or returns an error;
//! callers work on a copy (`Document::edit`), so a failed one is simply thrown away. Locked
//! tracks are never changed.

use crate::model::*;
use crate::time::Rational;
use std::fmt;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditError {
    NothingSelected,
    Locked,
    NoTrack,
    NoSuchClip,
    NoHandles,
    NotAdjacent,
    NotContinuous,
    LastTrack,
    NoRange,
    NoGap,
    BadValue,
    Busy,
    InTheWay,
}

impl fmt::Display for EditError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            EditError::NothingSelected => "Nothing is selected",
            EditError::Locked => "The track is locked",
            EditError::NoTrack => "No target track is available",
            EditError::NoSuchClip => "The clip no longer exists",
            EditError::NoHandles => "Not enough media beyond the cut (insufficient handles)",
            EditError::NotAdjacent => "The clips do not touch",
            EditError::NotContinuous => "The clips do not continue the same source",
            EditError::LastTrack => "A timeline keeps at least one track of each kind",
            EditError::NoRange => "Set an in and an out point first",
            EditError::NoGap => "There is no gap here",
            EditError::BadValue => "The value is out of range",
            EditError::InTheWay => "Another clip is in the way",
            EditError::Busy => "Finish the current drag first",
        })
    }
}

pub type EditResult<T = ()> = Result<T, EditError>;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Edge {
    Start,
    End,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SourceEdit {
    Insert,
    Overwrite,
    Replace,
    PlaceOnTop,
    Append,
    /// Changes the speed so that the source fills the marked range.
    FitToFill,
    /// Takes the place of the clip under the playhead (or the marked range) at its own length.
    RippleOverwrite,
}

/// Stretches to cut out, for each clip, in frames of the timeline.
pub type Cuts = Vec<(Id, Vec<(i64, i64)>)>;

/// Copied clips with their tracks; starts are relative to the earliest one.
#[derive(Clone, Debug, Default)]
pub struct Clipboard {
    pub clips: Vec<(TrackKind, usize, Clip)>,
}

/// Ranges in order, those that touch as one.
fn merged(ranges: impl IntoIterator<Item = (i64, i64)>) -> Vec<(i64, i64)> {
    let mut v: Vec<(i64, i64)> = ranges.into_iter().filter(|r| r.0 < r.1).collect();
    v.sort_unstable();
    v.dedup_by(|b, a| {
        let touch = b.0 <= a.1;
        if touch {
            a.1 = a.1.max(b.1);
        }
        touch
    });
    v
}

fn min_handle(a: i64, b: i64) -> i64 {
    a.min(b)
}

impl Timeline {
    // ---- helpers ----

    fn open_track(&mut self, r: TrackRef) -> EditResult<&mut Track> {
        let t = self.track_mut(r).ok_or(EditError::NoTrack)?;
        if t.locked { Err(EditError::Locked) } else { Ok(t) }
    }

    fn locate(&self, id: Id) -> EditResult<(TrackRef, usize)> {
        let (r, i) = self.find(id).ok_or(EditError::NoSuchClip)?;
        if self.track(r).is_some_and(|t| t.locked) { Err(EditError::Locked) } else { Ok((r, i)) }
    }

    pub(crate) fn put(&mut self, r: TrackRef, clip: Clip) -> EditResult {
        let t = self.open_track(r)?;
        let i = t.clips.partition_point(|c| c.start < clip.start);
        t.clips.insert(i, Arc::new(clip));
        Ok(())
    }

    /// Empties `a..b` on one track, cutting clips at the ends of the range.
    pub(crate) fn cut_range(&mut self, r: TrackRef, a: i64, b: i64) -> EditResult {
        if a >= b {
            return Ok(());
        }
        let fps = self.fps;
        let mut spare = self.next_id;
        let t = self.open_track(r)?;
        let mut out = Vec::with_capacity(t.clips.len() + 1);
        for c in std::mem::take(&mut t.clips) {
            if c.end() <= a || c.start >= b {
                out.push(c);
                continue;
            }
            let keep_left = c.start < a;
            if keep_left {
                let mut left = (*c).clone();
                left.trim_tail(a - c.end(), fps);
                left.transition_out = None;
                left.fade_out = 0;
                out.push(Arc::new(left));
            }
            if c.end() > b {
                let mut right = (*c).clone();
                right.trim_head(b - c.start, fps);
                right.transition_in = None;
                right.fade_in = 0;
                if keep_left {
                    right.id = spare;
                    spare += 1;
                }
                out.push(Arc::new(right));
            }
        }
        t.clips = out;
        self.next_id = spare;
        Ok(())
    }

    fn split_track(&mut self, r: TrackRef, at: i64) -> EditResult<Option<Id>> {
        let (fps, id) = (self.fps, self.next_id);
        let t = self.open_track(r)?;
        let Some(i) = t.index_at(at).filter(|i| t.clips[*i].start < at) else { return Ok(None) };
        let c = &t.clips[i];
        let (mut left, mut right) = ((**c).clone(), (**c).clone());
        left.trim_tail(at - c.end(), fps);
        left.fade_out = 0;
        left.transition_out = None;
        right.trim_head(at - c.start, fps);
        right.fade_in = 0;
        right.transition_in = None;
        right.id = id;
        // Fades of the whole clip stay with their own end.
        left.fade_in = c.fade_in.min(left.duration);
        right.fade_out = c.fade_out.min(right.duration);
        t.clips[i] = Arc::new(left);
        t.clips.insert(i + 1, Arc::new(right));
        self.next_id += 1;
        Ok(Some(id))
    }

    fn shift_from(&mut self, r: TrackRef, from: i64, by: i64) -> EditResult {
        for c in &mut self.open_track(r)?.clips {
            if c.start >= from {
                Arc::make_mut(c).start += by;
            }
        }
        Ok(())
    }

    fn followers(&self, except: &[TrackRef]) -> Vec<TrackRef> {
        self.track_refs()
            .into_iter()
            .filter(|r| {
                let t = self.track(*r).unwrap();
                !t.locked && t.sync_lock && !except.contains(r)
            })
            .collect()
    }

    /// Opens `len` empty frames at `at` on `tracks` and on every sync-locked track.
    fn open_gap(&mut self, at: i64, len: i64, tracks: &[TrackRef]) -> EditResult {
        for r in tracks.iter().copied().chain(self.followers(tracks)) {
            self.split_track(r, at)?;
            self.shift_from(r, at, len)?;
        }
        Ok(())
    }

    /// Closes the empty range `a..b` on `tracks`; sync-locked tracks that are empty there follow.
    fn close_range(&mut self, a: i64, b: i64, tracks: &[TrackRef]) -> EditResult {
        for r in tracks.iter().copied().chain(self.followers(tracks)) {
            if self.track(r).is_some_and(|t| t.is_empty_in(a, b)) {
                self.shift_from(r, b, a - b)?;
            }
        }
        Ok(())
    }

    pub(crate) fn take(&mut self, ids: &[Id]) -> EditResult<Vec<(TrackRef, Clip)>> {
        for id in ids {
            self.locate(*id)?;
        }
        let mut out = Vec::new();
        for r in self.track_refs() {
            let t = self.track_mut(r).unwrap();
            t.clips.retain(|c| {
                let hit = ids.contains(&c.id);
                if hit {
                    out.push((r, (**c).clone()));
                }
                !hit
            });
        }
        Ok(out)
    }

    /// Restores the rules an operation may have bent: transitions that no longer fit get
    /// shorter or go, and the halves of a cut linked pair become pairs of their own. Callers that
    /// change a clip's timing by hand (its speed curve) call this afterwards.
    pub fn tidy(&mut self) {
        self.tidy_links();
        for r in self.track_refs() {
            for i in 0..self.track(r).unwrap().clips.len() {
                self.tidy_transitions(r, i);
            }
        }
    }

    fn tidy_links(&mut self) {
        let mut members: Vec<(Id, TrackRef, i64, i64, Id)> = Vec::new();
        for r in self.track_refs() {
            for c in &self.track(r).unwrap().clips {
                if c.link != 0 {
                    members.push((c.link, r, c.start, c.end(), c.id));
                }
            }
        }
        members.sort_by_key(|m| (m.0, m.2, m.4));
        let mut changes: Vec<(Id, Id)> = Vec::new();
        for group in members.chunk_by(|a, b| a.0 == b.0) {
            if group.len() == 1 {
                changes.push((group[0].4, 0));
                continue;
            }
            let twice = group.iter().any(|a| group.iter().filter(|b| b.1 == a.1).count() > 1);
            if !twice {
                continue;
            }
            // Runs of clips that overlap in time stay together.
            let (mut run, mut end): (Vec<Id>, i64) = (Vec::new(), i64::MIN);
            let mut runs = Vec::new();
            for m in group {
                if m.2 >= end && !run.is_empty() {
                    runs.push(std::mem::take(&mut run));
                }
                run.push(m.4);
                end = if run.len() == 1 { m.3 } else { end.max(m.3) };
            }
            runs.push(run);
            for run in runs {
                let link = if run.len() > 1 { self.new_id() } else { 0 };
                changes.extend(run.into_iter().map(|id| (id, link)));
            }
        }
        for (id, link) in changes {
            if let Some(c) = self.clip_mut(id) {
                c.link = link;
            }
        }
    }

    /// Frames at the head of clip `i` its own transition uses.
    fn head_use(&self, clips: &[Arc<Clip>], i: usize) -> i64 {
        clips[i].transition_in.map_or(0, |t| {
            if i > 0 && clips[i - 1].end() == clips[i].start { t.after_cut() } else { t.duration }
        })
    }

    fn tail_use(&self, clips: &[Arc<Clip>], i: usize) -> i64 {
        match clips.get(i + 1) {
            Some(n) if n.start == clips[i].end() => n.transition_in.map_or(0, |t| t.before_cut()),
            _ => clips[i].transition_out.map_or(0, |t| t.duration),
        }
    }

    /// Longest transition that fits at an edge of clip `i`, whatever is there now.
    fn transition_room(&self, r: TrackRef, i: usize, edge: Edge, align: Alignment) -> i64 {
        let clips = &self.track(r).unwrap().clips;
        let c = &clips[i];
        let cut = |l: usize, r: usize| {
            let (left, right) = (&clips[l], &clips[r]);
            let before = (left.duration - self.head_use(clips, l)).min(right.handles(self.fps).0);
            let after = (right.duration - self.tail_use(clips, r)).min(left.handles(self.fps).1);
            match align {
                Alignment::Center => before.saturating_mul(2).saturating_add(1).min(after.saturating_mul(2)),
                Alignment::Start => after,
                Alignment::End => before,
            }
            .max(0)
        };
        match edge {
            Edge::Start if i > 0 && clips[i - 1].end() == c.start => cut(i - 1, i),
            Edge::Start => c.duration - self.tail_use(clips, i),
            Edge::End if clips.get(i + 1).is_some_and(|n| n.start == c.end()) => cut(i, i + 1),
            Edge::End => c.duration - self.head_use(clips, i),
        }
    }

    fn tidy_transitions(&mut self, r: TrackRef, i: usize) {
        let clips = &self.track(r).unwrap().clips;
        let touches_next = clips.get(i + 1).is_some_and(|n| n.start == clips[i].end());
        if let Some(t) = clips[i].transition_in {
            let room = self.transition_room(r, i, Edge::Start, t.align);
            if room < t.duration {
                let new = (room >= 2).then_some(Transition { duration: room, ..t });
                Arc::make_mut(&mut self.track_mut(r).unwrap().clips[i]).transition_in = new;
            }
        }
        let Some(t) = self.track(r).unwrap().clips[i].transition_out else { return };
        if touches_next {
            // The cut has one owner, the incoming clip.
            let clips = &mut self.track_mut(r).unwrap().clips;
            Arc::make_mut(&mut clips[i]).transition_out = None;
            if clips[i + 1].transition_in.is_none() {
                Arc::make_mut(&mut clips[i + 1]).transition_in = Some(t);
            }
        } else {
            let room = self.transition_room(r, i, Edge::End, t.align);
            if room < t.duration {
                let new = (room >= 2).then_some(Transition { duration: room, ..t });
                Arc::make_mut(&mut self.track_mut(r).unwrap().clips[i]).transition_out = new;
            }
        }
    }

    // ---- placing sources ----

    /// Puts clips on their tracks at their own starts, over whatever is there.
    pub fn overwrite(&mut self, clips: Vec<(TrackRef, Clip)>) -> EditResult<Vec<Id>> {
        let mut ids = Vec::new();
        for (r, c) in &clips {
            self.cut_range(*r, c.start, c.end())?;
        }
        for (r, mut c) in clips {
            if c.id == 0 {
                c.id = self.new_id();
            }
            ids.push(c.id);
            self.put(r, c)?;
        }
        self.tidy();
        Ok(ids)
    }

    /// A source edit with three-point rules: timeline marks decide place and length, else the
    /// clips go to the playhead. Returns the new clips and the frame after them.
    pub fn source_edit(
        &mut self,
        mut clips: Vec<(TrackKind, Clip)>,
        mode: SourceEdit,
        video_target: Option<usize>,
        audio_target: Option<usize>,
        playhead: i64,
    ) -> EditResult<(Vec<Id>, i64)> {
        let fps = self.fps;
        clips.retain(|(k, _)| match k {
            TrackKind::Video => video_target.is_some(),
            TrackKind::Audio => audio_target.is_some(),
            TrackKind::Subtitle => true,
        });
        let Some(mut len) = clips.iter().map(|c| c.1.duration).max() else {
            return Err(EditError::NoTrack);
        };
        let target = |k: TrackKind| TrackRef {
            kind: k,
            index: match k {
                TrackKind::Video => video_target,
                TrackKind::Audio => audio_target,
                TrackKind::Subtitle => None,
            }
            .unwrap_or(0),
        };
        let mut at = playhead.max(0);
        if mode == SourceEdit::RippleOverwrite {
            let (a, b) = match self.marked_range() {
                Some(r) => r,
                None => clips
                    .iter()
                    .find_map(|(k, _)| self.track(target(*k))?.clip_at(playhead))
                    .map(|c| (c.start, c.end()))
                    .ok_or(EditError::NoSuchClip)?,
            };
            let on: Vec<TrackRef> = clips.iter().map(|c| target(c.0)).collect();
            for r in &on {
                self.cut_range(*r, a, b)?;
            }
            self.close_range(a, b, &on)?;
            (self.mark_in, self.mark_out) = (None, None);
            return self.source_edit(clips, SourceEdit::Insert, video_target, audio_target, a);
        }
        match mode {
            SourceEdit::Append => at = self.duration(),
            SourceEdit::Replace => {
                let old = clips
                    .iter()
                    .find_map(|(k, _)| self.track(target(*k))?.clip_at(playhead))
                    .ok_or(EditError::NoSuchClip)?;
                at = old.start;
                if old.duration > len && clips.iter().any(|c| c.1.source_duration_us > 0) {
                    let room = clips.iter().map(|c| c.1.handles(fps).1).min().unwrap_or(0);
                    len += room.min(old.duration - len);
                } else {
                    len = old.duration;
                }
            }
            SourceEdit::FitToFill => {
                let (a, b) = self.marked_range().ok_or(EditError::NoRange)?;
                for (_, c) in clips.iter_mut().filter(|c| c.1.source_duration_us > 0) {
                    c.speed = (c.speed * c.duration as f64 / (b - a) as f64).clamp(0.01, 100.0);
                    c.duration = b - a;
                }
                (at, len) = (a, b - a);
            }
            _ => match (self.mark_in, self.mark_out) {
                (Some(a), Some(b)) if a < b => {
                    at = a;
                    let still = clips.iter().all(|c| c.1.source_duration_us == 0);
                    len = if still { b - a } else { len.min(b - a) };
                }
                (Some(a), None) => at = a,
                (None, Some(b)) => {
                    len = len.min(b);
                    at = b - len;
                }
                _ => {}
            },
        }
        if len < 1 {
            return Err(EditError::NoRange);
        }
        let backtimed = self.mark_in.is_none() && self.mark_out.is_some();
        let link = if clips.len() > 1 { self.new_id() } else { 0 };
        let mut placed = Vec::new();
        for (k, mut c) in clips {
            if backtimed && c.duration > len {
                c.trim_head(c.duration - len, fps);
            }
            c.trim_tail(len - c.duration, fps);
            c.start = at;
            c.link = link;
            let mut r = target(k);
            if mode == SourceEdit::PlaceOnTop {
                while self.track(r).is_some_and(|t| t.locked || !t.is_empty_in(at, at + len)) {
                    r.index += 1;
                }
            }
            while self.track(r).is_none() {
                self.add_track(k, None);
            }
            placed.push((r, c));
        }
        if mode == SourceEdit::Insert {
            let on: Vec<_> = placed.iter().map(|p| p.0).collect();
            self.open_gap(at, len, &on)?;
        }
        let ids = self.overwrite(placed)?;
        if mode != SourceEdit::Append {
            self.mark_in = None;
            self.mark_out = None;
        }
        Ok((ids, at + len))
    }

    // ---- cutting ----

    /// Splits the given clips at a frame; returns the new right-hand clips.
    pub fn split(&mut self, ids: &[Id], at: i64) -> EditResult<Vec<Id>> {
        let mut out = Vec::new();
        for id in ids {
            let (r, i) = self.locate(*id)?;
            let c = &self.track(r).unwrap().clips[i];
            if c.start < at && at < c.end() {
                out.extend(self.split_track(r, at)?);
            }
        }
        self.tidy();
        Ok(out)
    }

    pub fn clips_at(&self, at: i64) -> Vec<Id> {
        self.all_tracks()
            .filter(|t| t.auto_select && !t.locked)
            .filter_map(|t| t.clip_at(at).map(|c| c.id))
            .collect()
    }

    /// Joins two touching clips that continue the same source.
    pub fn join(&mut self, left: Id, right: Id) -> EditResult {
        let ((r, i), (r2, j)) = (self.locate(left)?, self.locate(right)?);
        let fps = self.fps;
        let t = self.track(r).unwrap();
        if r != r2 || j != i + 1 || t.clips[i].end() != t.clips[j].start {
            return Err(EditError::NotAdjacent);
        }
        let (a, b) = (&t.clips[i], &t.clips[j]);
        let continues = a.source_duration_us == 0 || {
            let expected = a.source_us(a.duration, fps);
            (expected - b.source_us(0, fps)).abs() < fps.frames_to_us(1) / 2
        };
        if a.kind != b.kind || a.speed != b.speed || a.reverse != b.reverse || !continues {
            return Err(EditError::NotContinuous);
        }
        let mut c = (**a).clone();
        c.duration += b.duration;
        if c.reverse {
            c.source_in_us = b.source_in_us;
        }
        c.fade_out = b.fade_out;
        c.transition_out = b.transition_out;
        c.limit_fades();
        let shift = a.duration;
        c.markers.extend(b.markers.iter().map(|m| Marker { frame: m.frame + shift, ..m.clone() }));
        let t = self.track_mut(r).unwrap();
        t.clips[i] = Arc::new(c);
        t.clips.remove(j);
        self.tidy();
        Ok(())
    }

    // ---- removing ----

    pub fn delete(&mut self, ids: &[Id]) -> EditResult {
        if ids.is_empty() {
            return Err(EditError::NothingSelected);
        }
        self.take(ids)?;
        self.tidy();
        Ok(())
    }

    pub fn ripple_delete(&mut self, ids: &[Id]) -> EditResult {
        if ids.is_empty() {
            return Err(EditError::NothingSelected);
        }
        let gone = self.take(ids)?;
        let mut tracks: Vec<TrackRef> = gone.iter().map(|g| g.0).collect();
        tracks.dedup();
        let mut ranges: Vec<(i64, i64)> = gone.iter().map(|g| (g.1.start, g.1.end())).collect();
        ranges.sort_unstable();
        let mut merged: Vec<(i64, i64)> = Vec::new();
        for (a, b) in ranges {
            match merged.last_mut() {
                Some(m) if a <= m.1 => m.1 = m.1.max(b),
                _ => merged.push((a, b)),
            }
        }
        for (a, b) in merged.into_iter().rev() {
            self.close_range(a, b, &tracks)?;
        }
        self.tidy();
        Ok(())
    }

    pub fn close_gap(&mut self, r: TrackRef, frame: i64) -> EditResult {
        let (a, b) = self.open_track(r)?.gap_at(frame).ok_or(EditError::NoGap)?;
        self.close_range(a, b, &[r])?;
        self.tidy();
        Ok(())
    }

    fn command_tracks(&self) -> Vec<TrackRef> {
        self.track_refs()
            .into_iter()
            .filter(|r| self.track(*r).is_some_and(|t| t.auto_select && !t.locked))
            .collect()
    }

    /// Empties the range on the auto-select tracks.
    pub fn lift_range(&mut self, a: i64, b: i64) -> EditResult {
        if a >= b {
            return Err(EditError::NoRange);
        }
        for r in self.command_tracks() {
            self.cut_range(r, a, b)?;
        }
        self.tidy();
        Ok(())
    }

    /// Removes the range on the auto-select tracks and closes it.
    pub fn extract_range(&mut self, a: i64, b: i64) -> EditResult {
        if a >= b {
            return Err(EditError::NoRange);
        }
        let tracks = self.command_tracks();
        for r in &tracks {
            self.cut_range(*r, a, b)?;
        }
        self.close_range(a, b, &tracks)?;
        self.mark_in = None;
        self.mark_out = None;
        self.tidy();
        Ok(())
    }

    /// The cuts that can be closed without taking away a clip that is not being cut: a title or a
    /// sound that lies wholly in a cut keeps it. Returns the others, and how many were kept.
    pub fn removable(&self, cuts: &[(Id, Vec<(i64, i64)>)], linked: bool) -> (Cuts, usize) {
        let group = |id: Id| if linked { self.with_linked(&[id]) } else { vec![id] };
        let own: std::collections::HashSet<Id> = cuts.iter().flat_map(|c| group(c.0)).collect();
        let cuts: Cuts = cuts
            .iter()
            .filter_map(|(id, v)| {
                let c = self.clip(*id)?;
                Some((*id, v.iter().map(|(a, b)| (*a.max(&c.start), *b.min(&c.end()))).filter(|r| r.0 < r.1).collect()))
            })
            .collect();
        let follows = |t: &Track| !t.locked && (t.sync_lock || t.clips.iter().any(|c| own.contains(&c.id)));
        let hit: Vec<(i64, i64)> = merged(cuts.iter().flat_map(|c| c.1.iter().copied()))
            .into_iter()
            .filter(|(a, b)| self.all_tracks().filter(|t| follows(t)).flat_map(|t| &t.clips).any(|c| c.start >= *a && c.end() <= *b && !own.contains(&c.id)))
            .collect();
        let inside = |r: &(i64, i64)| hit.iter().any(|h| h.0 <= r.0 && r.1 <= h.1);
        let kept = cuts.iter().flat_map(|c| &c.1).filter(|r| inside(r)).count();
        (cuts.into_iter().map(|(id, v)| (id, v.into_iter().filter(|r| !inside(r)).collect())).collect(), kept)
    }

    /// Takes stretches out of clips: every stretch is cut free, together with what is linked to
    /// the clip when `linked`, and deleted. When `ripple`, the gaps close and everything else
    /// stays over the moment it was laid over. Returns how many frames went.
    pub fn cut_out(&mut self, cuts: &[(Id, Vec<(i64, i64)>)], linked: bool, ripple: bool) -> EditResult<i64> {
        let cuts = if ripple { self.removable(cuts, linked).0 } else { cuts.to_vec() };
        let (mut gone, mut done, mut tracks) = (Vec::new(), Vec::new(), Vec::new());
        for (id, ranges) in &cuts {
            let mut pieces = if linked { self.with_linked(&[*id]) } else { vec![*id] };
            let c = self.clip(*id).ok_or(EditError::NoSuchClip)?;
            let (start, end) = (c.start, c.end());
            for (a, b) in ranges.iter().map(|(a, b)| (*a.max(&start), *b.min(&end))).filter(|r| r.0 < r.1) {
                for at in [a, b] {
                    let new = self.split(&pieces, at)?;
                    pieces.extend(new);
                }
                done.push((a, b));
            }
            for p in pieces {
                let (r, i) = self.locate(p)?;
                let c = &self.track(r).unwrap().clips[i];
                if done.iter().any(|d| d.0 <= c.start && c.end() <= d.1) {
                    gone.push(p);
                    tracks.push(r);
                }
            }
        }
        if gone.is_empty() {
            return Ok(0);
        }
        gone.sort_unstable();
        gone.dedup();
        self.take(&gone)?;
        let done = merged(done);
        if ripple {
            self.close_ranges(&done, &tracks);
        }
        self.tidy();
        Ok(done.iter().map(|r| r.1 - r.0).sum())
    }

    /// Closes ranges on `tracks` and on every sync-locked track. A clip that lies over a range
    /// stays over the moment it began at. Texts and pictures end where they ended; media keep
    /// their length unless the next clip comes nearer.
    fn close_ranges(&mut self, ranges: &[(i64, i64)], tracks: &[TrackRef]) {
        let map = |f: i64| f - ranges.iter().map(|(a, b)| (f.min(*b) - a).max(0)).sum::<i64>();
        let fps = self.fps;
        for r in self.track_refs() {
            let t = self.track_mut(r).unwrap();
            if t.locked || !(t.sync_lock || tracks.contains(&r)) {
                continue;
            }
            let starts: Vec<i64> = t.clips.iter().map(|c| map(c.start)).chain([i64::MAX]).collect();
            for (i, c) in t.clips.iter_mut().enumerate() {
                let (start, end) = (starts[i], map(c.end()));
                let length = if c.source_duration_us == 0 { end - start } else { c.duration }.min(starts[i + 1].saturating_sub(start)).max(1);
                if (start, length) != (c.start, c.duration) {
                    let c = Arc::make_mut(c);
                    c.start = start;
                    c.trim_tail(length - c.duration, fps);
                }
            }
        }
    }

    /// Removes every gap the auto-select tracks have in common.
    pub fn delete_gaps(&mut self) -> EditResult<usize> {
        let tracks = self.command_tracks();
        let mut spans: Vec<(i64, i64)> = tracks
            .iter()
            .flat_map(|r| self.track(*r).unwrap().clips.iter().map(|c| (c.start, c.end())))
            .collect();
        spans.sort_unstable();
        let (mut gaps, mut end) = (Vec::new(), 0);
        for (a, b) in spans {
            if a > end {
                gaps.push((end, a));
            }
            end = end.max(b);
        }
        for (a, b) in gaps.iter().rev() {
            self.close_range(*a, *b, &tracks)?;
        }
        self.tidy();
        if gaps.is_empty() { Err(EditError::NoGap) } else { Ok(gaps.len()) }
    }

    // ---- moving ----

    /// Moves (or copies) clips by `delta` frames and `track_delta` tracks. Only clips of
    /// `grabbed` kind change track. Going one past the outermost track makes a new one.
    pub fn move_clips(
        &mut self,
        ids: &[Id],
        delta: i64,
        track_delta: i64,
        grabbed: TrackKind,
        copy: bool,
    ) -> EditResult<Vec<Id>> {
        if ids.is_empty() {
            return Err(EditError::NothingSelected);
        }
        let mut clips = if copy {
            let mut v = Vec::new();
            for r in self.track_refs() {
                for c in self.track(r).unwrap().clips.iter().filter(|c| ids.contains(&c.id)) {
                    v.push((r, (**c).clone()));
                }
            }
            v
        } else {
            self.take(ids)?
        };
        let first = clips.iter().map(|c| c.1.start).min().ok_or(EditError::NoSuchClip)?;
        let delta = delta.max(-first);
        let rows = || clips.iter().filter(|c| c.0.kind == grabbed).map(|c| c.0.index as i64);
        let td = match (rows().min(), rows().max()) {
            (Some(lo), Some(hi)) => {
                track_delta.clamp(-lo, self.tracks(grabbed).len() as i64 - hi)
            }
            _ => 0,
        };
        for (r, c) in &mut clips {
            c.start += delta;
            if r.kind == grabbed {
                r.index = (r.index as i64 + td) as usize;
                if r.index >= self.tracks(grabbed).len() {
                    self.add_track(grabbed, None);
                }
            }
        }
        if copy {
            let mut groups: Vec<(Id, Id)> = Vec::new();
            for (_, c) in &mut clips {
                c.id = 0;
                c.link = self.fresh_link(c.link, &mut groups);
            }
        }
        self.overwrite(clips)
    }

    pub(crate) fn fresh_link(&mut self, old: Id, seen: &mut Vec<(Id, Id)>) -> Id {
        if old == 0 {
            return 0;
        }
        if let Some(s) = seen.iter().find(|s| s.0 == old) {
            return s.1;
        }
        let new = self.new_id();
        seen.push((old, new));
        new
    }

    // ---- trimming ----

    /// The clip and, with `linked`, its partners whose same edge is on the same frame.
    pub fn trim_group(&self, id: Id, edge: Edge, linked: bool) -> Vec<Id> {
        let Some(c) = self.clip(id) else { return Vec::new() };
        let at = |c: &Clip| if edge == Edge::Start { c.start } else { c.end() };
        let frame = at(c);
        if !linked {
            return vec![id];
        }
        self.with_linked(&[id])
            .into_iter()
            .filter(|i| self.clip(*i).is_some_and(|c| at(c) == frame) && self.locate(*i).is_ok())
            .collect()
    }

    /// Moves one edge of the clips by up to `delta` frames (positive = to the right) and
    /// returns how far it went. With `ripple` later clips follow, else a gap opens.
    pub fn trim(&mut self, ids: &[Id], edge: Edge, delta: i64, ripple: bool) -> EditResult<i64> {
        let fps = self.fps;
        let (mut lo, mut hi) = (i64::MIN, i64::MAX);
        let mut places = Vec::new();
        for id in ids {
            let (r, i) = self.locate(*id)?;
            let clips = &self.track(r).unwrap().clips;
            let c = &clips[i];
            let (head, tail) = c.handles(fps);
            match edge {
                Edge::Start => {
                    let prev = if i == 0 { 0 } else { clips[i - 1].end() };
                    let room = if ripple { head } else { min_handle(head, c.start - prev) };
                    lo = lo.max(-room);
                    hi = hi.min(c.duration - 1);
                }
                Edge::End => {
                    let next = clips.get(i + 1).map_or(i64::MAX, |n| n.start - c.end());
                    lo = lo.max(1 - c.duration);
                    hi = hi.min(if ripple { tail } else { min_handle(tail, next) });
                }
            }
            places.push((r, i));
        }
        if places.is_empty() {
            return Err(EditError::NothingSelected);
        }
        let d = delta.clamp(lo, hi);
        if d == 0 {
            return Ok(0);
        }
        let tracks: Vec<TrackRef> = places.iter().map(|p| p.0).collect();
        let first = &self.track(places[0].0).unwrap().clips[places[0].1];
        let (start, end) = (first.start, first.end());
        for (r, i) in &places {
            let clips = &mut self.open_track(*r)?.clips;
            let old_end = clips[*i].end();
            let c = Arc::make_mut(&mut clips[*i]);
            let shift = match edge {
                Edge::Start => {
                    c.trim_head(d, fps);
                    -d
                }
                Edge::End => {
                    c.trim_tail(d, fps);
                    d
                }
            };
            if ripple {
                if edge == Edge::Start {
                    c.start -= d;
                }
                for later in clips[i + 1..].iter_mut().filter(|c| c.start >= old_end) {
                    Arc::make_mut(later).start += shift;
                }
            }
        }
        if ripple {
            let others = self.followers(&tracks);
            let longer = if edge == Edge::Start { -d } else { d };
            for r in others {
                if longer > 0 {
                    let at = if edge == Edge::Start { start } else { end };
                    self.split_track(r, at)?;
                    self.shift_from(r, at, longer)?;
                } else {
                    let (a, b) =
                        if edge == Edge::Start { (start, start + d) } else { (end + d, end) };
                    if self.track(r).unwrap().is_empty_in(a, b) {
                        self.shift_from(r, b, a - b)?;
                    }
                }
            }
        }
        self.tidy();
        Ok(d)
    }

    /// Moves the cut between touching clips; nothing else moves.
    pub fn roll(&mut self, left: &[Id], delta: i64) -> EditResult<i64> {
        let fps = self.fps;
        let (mut lo, mut hi) = (i64::MIN, i64::MAX);
        let mut places = Vec::new();
        for id in left {
            let (r, i) = self.locate(*id)?;
            let clips = &self.track(r).unwrap().clips;
            let a = &clips[i];
            let b = clips.get(i + 1).filter(|b| b.start == a.end()).ok_or(EditError::NotAdjacent)?;
            lo = lo.max(1 - a.duration).max(-b.handles(fps).0);
            hi = hi.min(b.duration - 1).min(a.handles(fps).1);
            places.push((r, i));
        }
        if places.is_empty() {
            return Err(EditError::NothingSelected);
        }
        let d = delta.clamp(lo.min(0), hi.max(0));
        for (r, i) in places {
            let clips = &mut self.track_mut(r).unwrap().clips;
            Arc::make_mut(&mut clips[i]).trim_tail(d, fps);
            Arc::make_mut(&mut clips[i + 1]).trim_head(d, fps);
        }
        self.tidy();
        Ok(d)
    }

    /// Changes which part of the media the clips show; positive = later material.
    pub fn slip(&mut self, ids: &[Id], delta: i64) -> EditResult<i64> {
        let fps = self.fps;
        let (mut lo, mut hi) = (i64::MIN, i64::MAX);
        for id in ids {
            self.locate(*id)?;
            let c = self.clip(*id).unwrap();
            if c.source_duration_us == 0 {
                continue;
            }
            let used = c.source_in_us + c.span_us(c.duration, fps);
            let whole = |us: i64| fps.us_to_frames((us.max(0) as f64 / c.speed) as i64 + 1).max(0);
            lo = lo.max(-whole(c.source_in_us));
            hi = hi.min(whole(c.source_duration_us - used));
        }
        if lo == i64::MIN {
            return Ok(0);
        }
        let d = delta.clamp(lo, hi);
        for id in ids {
            let c = self.clip_mut(*id).unwrap();
            if c.source_duration_us > 0 {
                // A speed curve stays with the clip; the media moves under it.
                let by = (fps.frames_to_us(d) as f64 * c.speed).round() as i64;
                c.source_in_us = (c.source_in_us + by).max(0);
            }
        }
        self.tidy();
        Ok(d)
    }

    /// Moves clips between their neighbours, which get longer and shorter to make room.
    pub fn slide(&mut self, ids: &[Id], delta: i64) -> EditResult<i64> {
        let fps = self.fps;
        let (mut lo, mut hi) = (i64::MIN, i64::MAX);
        let mut places = Vec::new();
        for id in ids {
            let (r, i) = self.locate(*id)?;
            let clips = &self.track(r).unwrap().clips;
            let c = &clips[i];
            let prev = i.checked_sub(1).map(|p| &clips[p]);
            let next = clips.get(i + 1);
            if prev.is_some_and(|p| ids.contains(&p.id)) || next.is_some_and(|n| ids.contains(&n.id)) {
                return Err(EditError::NotAdjacent);
            }
            let prev_touches = prev.is_some_and(|p| p.end() == c.start);
            let next_touches = next.is_some_and(|n| n.start == c.end());
            match prev {
                Some(p) if prev_touches => {
                    lo = lo.max(1 - p.duration);
                    hi = hi.min(p.handles(fps).1);
                }
                Some(p) => lo = lo.max(p.end() - c.start),
                None => lo = lo.max(-c.start),
            }
            match next {
                Some(n) if next_touches => {
                    hi = hi.min(n.duration - 1);
                    lo = lo.max(-n.handles(fps).0);
                }
                Some(n) => hi = hi.min(n.start - c.end()),
                None => {}
            }
            places.push((r, i, prev_touches, next_touches));
        }
        if places.is_empty() {
            return Err(EditError::NothingSelected);
        }
        let d = delta.clamp(lo.min(0), hi.max(0));
        for (r, i, prev, next) in places {
            let clips = &mut self.track_mut(r).unwrap().clips;
            if prev {
                Arc::make_mut(&mut clips[i - 1]).trim_tail(d, fps);
            }
            if next {
                Arc::make_mut(&mut clips[i + 1]).trim_head(d, fps);
            }
            Arc::make_mut(&mut clips[i]).start += d;
        }
        self.tidy();
        Ok(d)
    }

    /// Changes speed and direction; the clip keeps its first source frame and gets longer or
    /// shorter. Without `ripple` it stops at the next clip.
    pub fn set_speed(&mut self, ids: &[Id], speed: f64, reverse: bool, ripple: bool) -> EditResult {
        if !(0.01..=100.0).contains(&speed) {
            return Err(EditError::BadValue);
        }
        let fps = self.fps;
        for id in ids {
            let (r, i) = self.locate(*id)?;
            let clips = &self.track(r).unwrap().clips;
            let c = &clips[i];
            if c.source_duration_us == 0 {
                continue;
            }
            let (old, end) = (c.duration, c.end());
            // Rounding up must not reach past the end of the media.
            let room = (c.source_duration_us - c.source_in_us) as f64 / speed;
            let mut len = ((old as f64 * c.speed / speed).round() as i64)
                .min(fps.us_to_frames(room as i64 + 1))
                .max(1);
            if !ripple {
                if let Some(n) = clips.get(i + 1) {
                    len = len.min(n.start - c.start);
                }
            }
            let clips = &mut self.track_mut(r).unwrap().clips;
            let c = Arc::make_mut(&mut clips[i]);
            c.speed = speed;
            c.reverse = reverse;
            c.duration = len;
            // A single fast frame at the very end of the media: show the end.
            let over = c.source_in_us + c.span_us(len, fps) - c.source_duration_us;
            c.source_in_us = (c.source_in_us - over.max(0)).max(0);
            c.limit_fades();
            if ripple {
                clips[i + 1..].iter_mut().for_each(|n| Arc::make_mut(n).start += len - old);
                // Other sync-locked tracks follow only when none of their clips is being retimed.
                let mine: Vec<TrackRef> =
                    ids.iter().filter_map(|i| self.find(*i)).map(|f| f.0).collect();
                if *id == ids[0] {
                    for o in self.followers(&mine) {
                        if len > old {
                            self.split_track(o, end)?;
                            self.shift_from(o, end, len - old)?;
                        } else if self.track(o).unwrap().is_empty_in(end - (old - len), end) {
                            self.shift_from(o, end, len - old)?;
                        }
                    }
                }
            }
        }
        self.tidy();
        Ok(())
    }

    /// Changes places with the neighbour on the same track; the gap between them stays.
    pub fn swap_with(&mut self, id: Id, next: bool, linked: bool) -> EditResult {
        let (r, i) = self.locate(id)?;
        let clips = &self.track(r).unwrap().clips;
        let j = if next { i + 1 } else { i.wrapping_sub(1) };
        if j >= clips.len() {
            return Err(EditError::NotAdjacent);
        }
        let (a, b) = (&clips[i.min(j)], &clips[i.max(j)]);
        // The gap between them stays as it is.
        let (right, left) = (b.end() - a.end(), a.start - b.start);
        let (a, b) = (a.id, b.id);
        let group = |x: Id| if linked { self.with_linked(&[x]) } else { vec![x] };
        let (mut first, mut second) = (group(a), group(b));
        if first.contains(&b) {
            // Both belong to one group; only the two change places.
            (first, second) = (vec![a], vec![b]);
        }
        let mut new = self.clone();
        for (ids, by) in [(first, right), (second, left)] {
            for id in ids {
                let (r, i) = self.locate(id)?;
                let c = new.track_mut(r).unwrap().clips.iter_mut().find(|c| c.id == self.track(r).unwrap().clips[i].id).unwrap();
                Arc::make_mut(c).start += by;
            }
        }
        for t in new.video.iter_mut().chain(&mut new.audio).chain(&mut new.subtitle) {
            t.clips.sort_by_key(|c| c.start);
            if t.clips.first().is_some_and(|c| c.start < 0) || t.clips.windows(2).any(|w| w[0].end() > w[1].start) {
                return Err(EditError::InTheWay);
            }
        }
        new.tidy();
        *self = new;
        Ok(())
    }

    /// Counts the same moments in another frame rate.
    pub fn set_fps(&mut self, new: Rational) {
        let old = self.fps;
        if old == new || !new.is_valid() {
            return;
        }
        let to = |f: i64| new.us_to_frames_round(old.frames_to_us(f));
        let anim = |a: &mut crate::Anim| {
            a.keys.iter_mut().for_each(|k| k.frame = to(k.frame));
            a.keys.dedup_by_key(|k| k.frame);
        };
        self.fps = new;
        for t in self.video.iter_mut().chain(&mut self.audio).chain(&mut self.subtitle) {
            t.automation.values_mut().for_each(anim);
            let mut end = 0;
            for c in &mut t.clips {
                let c = Arc::make_mut(c);
                let (a, b) = (to(c.start).max(end), to(c.end()));
                (c.start, c.duration) = (a, (b - a).max(1));
                (c.fade_in, c.fade_out) = (to(c.fade_in), to(c.fade_out));
                for t in [&mut c.transition_in, &mut c.transition_out].into_iter().flatten() {
                    t.duration = to(t.duration).max(2);
                }
                c.params.each_mut(anim);
                c.effects.iter_mut().flat_map(|e| &mut e.values).for_each(anim);
                c.audio_fx.iter_mut().flat_map(|e| &mut e.values).for_each(anim);
                for n in &mut c.grade.nodes {
                    n.params.each_mut(anim);
                    n.windows.iter_mut().flat_map(|w| &mut w.values).for_each(anim);
                }
                c.markers.iter_mut().for_each(|m| m.frame = to(m.frame));
                if c.source_duration_us > 0 {
                    // Rounding must not reach past the media.
                    let room = c.source_duration_us - c.source_in_us;
                    while c.duration > 1 && c.span_us(c.duration, new) > room + new.frames_to_us(1) / 2 {
                        c.duration -= 1;
                    }
                    let over = c.source_in_us + c.span_us(c.duration, new) - c.source_duration_us;
                    c.source_in_us = (c.source_in_us - over.max(0)).max(0);
                }
                c.limit_fades();
                end = c.end();
            }
        }
        self.markers.iter_mut().for_each(|m| m.frame = to(m.frame));
        self.mark_in = self.mark_in.map(to);
        self.mark_out = self.mark_out.map(to);
        self.start_timecode = self.start_timecode / old.timecode_base() * new.timecode_base();
        self.drop_frame &= crate::time::can_drop(new);
        self.tidy();
    }

    // ---- transitions ----

    /// Adds or replaces the transition at an edge. The length is cut to what fits.
    pub fn set_transition(
        &mut self,
        id: Id,
        edge: Edge,
        kind: TransitionKind,
        duration: i64,
    ) -> EditResult<Id> {
        let (r, i) = self.locate(id)?;
        let kind = match r.kind {
            TrackKind::Subtitle => return Err(EditError::BadValue),
            TrackKind::Audio if !kind.is_audio() => TransitionKind::CrossFade,
            TrackKind::Video if kind.is_audio() => TransitionKind::CrossDissolve,
            _ => kind,
        };
        // A changed length or kind keeps the other settings.
        let c = &self.track(r).unwrap().clips;
        let owner = match edge {
            Edge::Start => c[i].transition_in,
            Edge::End => match c.get(i + 1) {
                Some(n) if n.start == c[i].end() => n.transition_in,
                _ => c[i].transition_out,
            },
        };
        let (align, reverse) = owner.map_or((Alignment::Center, false), |o| (o.align, o.reverse));
        // Media may reach past the cut on one side only: then the transition goes there.
        let ways = [align, Alignment::Center, Alignment::Start, Alignment::End];
        let Some((align, room)) =
            ways.into_iter().map(|a| (a, self.transition_room(r, i, edge, a))).find(|w| w.1 >= 2)
        else {
            return Err(EditError::NoHandles);
        };
        let t = Some(Transition { kind, duration: duration.clamp(2, room), align, reverse });
        let clips = &mut self.track_mut(r).unwrap().clips;
        let cut_after = clips.get(i + 1).is_some_and(|n| n.start == clips[i].end());
        let owner = match edge {
            Edge::Start => i,
            Edge::End if cut_after => i + 1,
            Edge::End => {
                Arc::make_mut(&mut clips[i]).transition_out = t;
                return Ok(clips[i].id);
            }
        };
        Arc::make_mut(&mut clips[owner]).transition_in = t;
        Ok(clips[owner].id)
    }

    pub fn align_transition(&mut self, id: Id, align: Alignment) -> EditResult {
        let (r, i) = self.locate(id)?;
        let t = self.track(r).unwrap().clips[i].transition_in.ok_or(EditError::NoSuchClip)?;
        let room = self.transition_room(r, i, Edge::Start, align);
        if room < 2 {
            return Err(EditError::NoHandles);
        }
        let t = Transition { align, duration: t.duration.min(room), ..t };
        self.clip_mut(id).unwrap().transition_in = Some(t);
        Ok(())
    }

    pub fn remove_transition(&mut self, id: Id, edge: Edge) -> EditResult {
        self.locate(id)?;
        let c = self.clip_mut(id).unwrap();
        match edge {
            Edge::Start => c.transition_in = None,
            Edge::End => c.transition_out = None,
        }
        Ok(())
    }

    // ---- clipboard ----

    pub fn copy(&self, ids: &[Id]) -> Clipboard {
        let mut clips: Vec<(TrackKind, usize, Clip)> = Vec::new();
        for r in self.track_refs() {
            for c in self.track(r).unwrap().clips.iter().filter(|c| ids.contains(&c.id)) {
                clips.push((r.kind, r.index, (**c).clone()));
            }
        }
        let first = clips.iter().map(|c| c.2.start).min().unwrap_or(0);
        clips.iter_mut().for_each(|c| c.2.start -= first);
        Clipboard { clips }
    }

    /// Pastes at a frame on the tracks the clips came from, over what is there or, with
    /// `insert`, making room. Returns the new clips and the frame after them.
    pub fn paste(&mut self, board: &Clipboard, at: i64, insert: bool) -> EditResult<(Vec<Id>, i64)> {
        let len = board.clips.iter().map(|c| c.2.end()).max().ok_or(EditError::NothingSelected)?;
        let mut groups = Vec::new();
        let mut clips = Vec::new();
        for (kind, index, c) in &board.clips {
            while self.tracks(*kind).len() <= *index {
                self.add_track(*kind, None);
            }
            let mut c = c.clone();
            c.id = 0;
            c.link = self.fresh_link(c.link, &mut groups);
            c.start += at;
            clips.push((TrackRef { kind: *kind, index: *index }, c));
        }
        if insert {
            let on: Vec<_> = clips.iter().map(|c| c.0).collect();
            let mut unique = Vec::new();
            on.into_iter().for_each(|r| {
                if !unique.contains(&r) {
                    unique.push(r)
                }
            });
            self.open_gap(at, len, &unique)?;
        }
        Ok((self.overwrite(clips)?, at + len))
    }

    // ---- links, tracks, markers ----

    pub fn link(&mut self, ids: &[Id]) -> EditResult {
        if ids.len() < 2 {
            return Err(EditError::NothingSelected);
        }
        let g = self.new_id();
        for id in ids {
            self.locate(*id)?;
            self.clip_mut(*id).unwrap().link = g;
        }
        self.tidy();
        Ok(())
    }

    pub fn unlink(&mut self, ids: &[Id]) -> EditResult {
        for id in self.with_linked(ids) {
            self.locate(id)?;
            self.clip_mut(id).unwrap().link = 0;
        }
        Ok(())
    }

    pub fn add_track(&mut self, kind: TrackKind, at: Option<usize>) -> TrackRef {
        let track = Track::new(self.new_id());
        let tracks = self.tracks_mut(kind);
        let index = at.unwrap_or(tracks.len()).min(tracks.len());
        tracks.insert(index, track);
        TrackRef { kind, index }
    }

    pub fn delete_track(&mut self, r: TrackRef) -> EditResult {
        self.open_track(r)?;
        if self.tracks(r.kind).len() < 2 && r.kind != TrackKind::Subtitle {
            return Err(EditError::LastTrack);
        }
        self.tracks_mut(r.kind).remove(r.index);
        self.tidy();
        Ok(())
    }

    pub fn delete_empty_tracks(&mut self) {
        for kind in [TrackKind::Video, TrackKind::Audio] {
            let tracks = self.tracks_mut(kind);
            let mut left = tracks.len();
            tracks.retain(|t| {
                let drop = t.clips.is_empty() && !t.locked && left > 1;
                left -= drop as usize;
                !drop
            });
        }
    }

    pub fn swap_tracks(&mut self, kind: TrackKind, a: usize, b: usize) -> EditResult {
        let tracks = self.tracks_mut(kind);
        if a >= tracks.len() || b >= tracks.len() {
            return Err(EditError::NoTrack);
        }
        tracks.swap(a, b);
        Ok(())
    }

    /// M: adds a marker, or removes the one on this frame.
    pub fn toggle_marker(&mut self, frame: i64, color: [u8; 3]) {
        if let Some(i) = self.markers.iter().position(|m| m.frame == frame) {
            self.markers.remove(i);
            return;
        }
        let used = |m: &Marker| m.name.strip_prefix("Marker ")?.parse::<u32>().ok();
        let n = self.markers.iter().filter_map(used).max().unwrap_or(0) + 1;
        let i = self.markers.partition_point(|m| m.frame < frame);
        let marker = Marker { frame, name: format!("Marker {n}"), note: String::new(), color };
        self.markers.insert(i, marker);
    }

    // ---- positions ----

    /// Every frame where a clip of an auto-select track starts or ends.
    pub fn edit_points(&self) -> Vec<i64> {
        let mut v: Vec<i64> = self
            .all_tracks()
            .filter(|t| t.auto_select && !t.locked)
            .flat_map(|t| t.clips.iter().flat_map(|c| [c.start, c.end()]))
            .collect();
        v.sort_unstable();
        v.dedup();
        v
    }

    /// Frames a drag snaps to; `skip` are the clips being dragged.
    pub fn snap_points(&self, skip: &[Id], playhead: Option<i64>) -> Vec<i64> {
        let mut v = vec![0];
        for c in self.clips().filter(|c| !skip.contains(&c.id)) {
            v.extend([c.start, c.end()]);
            v.extend(c.markers.iter().map(|m| c.start + m.frame).filter(|f| c.contains(*f)));
        }
        v.extend(self.markers.iter().map(|m| m.frame));
        v.extend(self.mark_in);
        v.extend(self.mark_out);
        v.extend(playhead);
        v.sort_unstable();
        v.dedup();
        v
    }

    // ---- safety ----

    /// The rules every timeline keeps. Used by the tests and after loading.
    pub fn check(&self) -> Result<(), String> {
        let mut ids = std::collections::HashSet::new();
        for r in self.track_refs() {
            let t = self.track(r).unwrap();
            let mut end = 0;
            for (i, c) in t.clips.iter().enumerate() {
                let at = format!("{} clip {} ({})", r.label(), i, c.name);
                if !ids.insert(c.id) || c.id == 0 || c.id >= self.next_id {
                    return Err(format!("{at}: bad id {}", c.id));
                }
                if c.duration < 1 || c.start < end {
                    return Err(format!("{at}: {}+{} after {end}", c.start, c.duration));
                }
                if c.source_duration_us > 0 {
                    let last = c.source_in_us + c.span_us(c.duration, self.fps);
                    let slack = self.fps.frames_to_us(1) / 2 + 1;
                    let tiny = c.duration == 1 && c.source_in_us == 0;
                    if c.source_in_us < 0 || (last > c.source_duration_us + slack && !tiny) {
                        return Err(format!(
                            "{at}: source {}..{last} of {}",
                            c.source_in_us, c.source_duration_us
                        ));
                    }
                }
                if c.fade_in < 0 || c.fade_out < 0 || c.fade_in + c.fade_out > c.duration {
                    return Err(format!("{at}: fades {} {}", c.fade_in, c.fade_out));
                }
                for (e, tr) in [(Edge::Start, c.transition_in), (Edge::End, c.transition_out)] {
                    if tr.is_some_and(|x| x.duration > self.transition_room(r, i, e, x.align)) {
                        return Err(format!("{at}: transition too long"));
                    }
                }
                end = c.end();
            }
        }
        Ok(())
    }

    pub(crate) fn repair_loaded(&mut self) {
        if !self.fps.is_valid() {
            self.fps = Rational::new(25, 1);
        }
        self.width = self.width.clamp(16, 16384);
        self.height = self.height.clamp(16, 16384);
        let used = self.clips().map(|c| c.id.max(c.link)).chain(self.all_tracks().map(|t| t.id));
        self.next_id = self.next_id.max(used.max().unwrap_or(0) + 1);
        for kind in [TrackKind::Video, TrackKind::Audio] {
            if self.tracks(kind).is_empty() {
                self.add_track(kind, None);
            }
        }
        let fps = self.fps;
        let mut seen = std::collections::HashSet::new();
        let mut next = self.next_id;
        for t in self.video.iter_mut().chain(&mut self.audio).chain(&mut self.subtitle) {
            t.fx.iter_mut().for_each(|f| f.repair());
            t.clips.sort_by_key(|c| c.start);
            let mut end = 0;
            t.clips.retain_mut(|c| {
                let c = Arc::make_mut(c);
                if !c.speed.is_finite() || c.speed <= 0.0 {
                    c.speed = 1.0;
                }
                if c.source_duration_us > 0 {
                    c.source_in_us = c.source_in_us.max(0);
                    let (head, tail) = c.handles(fps);
                    let over = if c.reverse { head } else { tail };
                    let last = c.source_in_us + c.span_us(c.duration, fps);
                    if over == 0 && last > c.source_duration_us {
                        let room = (c.source_duration_us - c.source_in_us) as f64 / c.speed;
                        c.duration = c.duration.min(fps.us_to_frames(room as i64 + 1));
                    }
                }
                if c.id == 0 || !seen.insert(c.id) {
                    c.id = next;
                    seen.insert(next);
                    next += 1;
                }
                c.repair();
                c.limit_fades();
                let ok = c.duration >= 1 && c.start >= end;
                if ok {
                    end = c.end();
                }
                ok
            });
        }
        self.next_id = next.max(self.buses.iter().map(|b| b.id + 1).max().unwrap_or(0));
        self.grade.repair();
        self.master_fx.iter_mut().chain(self.buses.iter_mut().flat_map(|b| &mut b.fx)).for_each(|f| f.repair());
        self.markers.sort_by_key(|m| m.frame);
        self.tidy();
    }
}


