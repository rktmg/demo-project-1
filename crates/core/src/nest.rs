// SPDX-License-Identifier: GPL-3.0-or-later
//! Timelines inside timelines: compound clips and multicam clips.

use crate::edit::{EditError, EditResult};
use crate::model::*;
use std::sync::Arc;

/// One camera of a multicam clip: its media and where it starts on the common clock.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Angle {
    pub media: Id,
    pub offset_us: i64,
}

impl Project {
    fn free_name(&self, base: &str) -> String {
        let taken = |n: &str| self.timelines.iter().any(|t| t.name == n);
        (1..).map(|i| format!("{base} {i}")).find(|n| !taken(n)).unwrap()
    }

    /// Moves clips of the active timeline into a timeline of their own and puts a clip that
    /// shows it in their place. Returns the new clips.
    pub fn make_compound(&mut self, ids: &[Id]) -> EditResult<Vec<Id>> {
        if ids.is_empty() {
            return Err(EditError::NothingSelected);
        }
        let name = self.free_name("Compound Clip");
        let id = self.new_id();
        let parent = self.timeline_mut();
        let clips = parent.take(ids)?;
        let first = clips.iter().map(|c| c.1.start).min().unwrap();
        let end = clips.iter().map(|c| c.1.end()).max().unwrap();
        let mut inner = Timeline::new(id, name.clone(), parent.fps, parent.width, parent.height);
        (inner.video, inner.audio) = (Vec::new(), Vec::new());
        inner.kind = TimelineKind::Compound;
        inner.start_timecode = 0;
        // Clips and tracks keep their numbers, so new ones must stay clear of them.
        inner.next_id = parent.next_id;
        let mut lowest = [None::<usize>; 3];
        for kind in TrackKind::ALL {
            let mut used: Vec<usize> = clips.iter().filter(|c| c.0.kind == kind).map(|c| c.0.index).collect();
            used.sort_unstable();
            used.dedup();
            lowest[kind as usize] = used.first().copied();
            for old in &used {
                let mut t = Track { clips: Vec::new(), ..parent.track(TrackRef { kind, index: *old }).unwrap().clone() };
                (t.output, t.locked, t.solo, t.muted) = (None, false, false, false);
                t.sends.clear();
                for (_, c) in clips.iter().filter(|c| c.0 == TrackRef { kind, index: *old }) {
                    t.clips.push(Arc::new(Clip { start: c.start - first, ..c.clone() }));
                }
                inner.tracks_mut(kind).push(t);
            }
        }
        for kind in [TrackKind::Video, TrackKind::Audio] {
            if inner.tracks(kind).is_empty() {
                inner.add_track(kind, None);
            }
        }
        inner.tidy();
        let picture = lowest[TrackKind::Video as usize].or(lowest[TrackKind::Subtitle as usize].map(|_| 0));
        let sound = lowest[TrackKind::Audio as usize];
        self.timelines.push(inner);

        let fps = self.timeline().fps;
        let link = self.timeline_mut().new_id();
        let mut new = Vec::new();
        for (kind, at) in [(TrackKind::Video, picture), (TrackKind::Audio, sound)] {
            let Some(mut index) = at else { continue };
            let t = self.timeline_mut();
            while t.track(TrackRef { kind, index }).is_some_and(|t| t.locked || !t.is_empty_in(first, end)) {
                index += 1;
            }
            if t.track(TrackRef { kind, index }).is_none() {
                index = t.add_track(kind, None).index;
            }
            let mut c = Clip::new(ClipKind::Nested { timeline: id }, name.clone(), first, end - first);
            c.source_duration_us = fps.frames_to_us(end - first);
            c.link = if picture.is_some() && sound.is_some() { link } else { 0 };
            new.push((TrackRef { kind, index }, c));
        }
        self.timeline_mut().overwrite(new)
    }

    /// Puts the contents of a compound clip back into the timeline.
    pub fn decompose(&mut self, id: Id) -> EditResult<Vec<Id>> {
        let t = self.timeline();
        let ids = t.with_linked(&[id]);
        let clip = t.clip(id).ok_or(EditError::NoSuchClip)?.clone();
        let nested = clip.nested_id().ok_or(EditError::NoSuchClip)?;
        if clip.speed != 1.0 || clip.reverse || clip.ramp().is_some() {
            return Err(EditError::BadValue);
        }
        let mut inner = self.timeline_by_id(nested).ok_or(EditError::NoSuchClip)?.clone();
        inner.set_fps(t.fps);
        let base = |kind: TrackKind| {
            ids.iter().filter_map(|i| t.find(*i)).find(|f| f.0.kind == kind).map(|f| f.0.index)
        };
        let (video, audio) = (base(TrackKind::Video), base(TrackKind::Audio));
        let from = inner.fps.us_to_frames_round(clip.source_in_us);
        let (a, b) = (from, from + clip.duration);
        for r in inner.track_refs() {
            inner.track_mut(r).unwrap().locked = false;
            inner.cut_range(r, i64::MIN / 2, a)?;
            inner.cut_range(r, b, i64::MAX / 2)?;
        }
        let shift = clip.start - a;
        let parent = self.timeline_mut();
        parent.delete(&ids)?;
        let mut groups = Vec::new();
        let mut put = Vec::new();
        for (kind, base) in [(TrackKind::Video, video), (TrackKind::Audio, audio), (TrackKind::Subtitle, Some(0))] {
            let Some(base) = base else { continue };
            for (k, t) in inner.tracks(kind).iter().enumerate().filter(|t| !t.1.clips.is_empty()) {
                let mut r = TrackRef { kind, index: base + k };
                while parent.track(r).is_none() {
                    r.index = parent.add_track(kind, None).index;
                }
                if parent.track(r).is_some_and(|t| t.locked || !t.is_empty_in(clip.start, clip.end())) {
                    parent.add_track(kind, Some(r.index));
                    put.iter_mut().filter(|p: &&mut (TrackRef, Clip)| p.0.kind == kind && p.0.index >= r.index).for_each(|p| p.0.index += 1);
                }
                for c in &t.clips {
                    let mut c = (**c).clone();
                    c.id = 0;
                    c.start += shift;
                    c.link = parent.fresh_link(c.link, &mut groups);
                    put.push((r, c));
                }
            }
        }
        parent.overwrite(put)
    }

    /// Makes a multicam timeline: every angle on a track of its own, lined up by the offsets.
    pub fn make_multicam(&mut self, angles: &[Angle]) -> EditResult<Id> {
        let items: Vec<(Angle, Arc<MediaItem>)> =
            angles.iter().filter_map(|a| Some((*a, self.media_item(a.media)?.clone()))).collect();
        let first = items.iter().find(|i| i.1.kind == MediaKind::Video).ok_or(EditError::NothingSelected)?;
        let (fps, w, h) = (first.1.fps, first.1.width.max(16), first.1.height.max(16));
        let zero = items.iter().map(|i| i.0.offset_us).min().unwrap_or(0);
        let id = self.new_id();
        let mut t = Timeline::new(id, self.free_name("Multicam"), fps, w, h);
        t.kind = TimelineKind::Multicam;
        t.start_timecode = 0;
        (t.video, t.audio) = (Vec::new(), Vec::new());
        for (angle, item) in &items {
            let start = fps.us_to_frames_round(angle.offset_us - zero);
            let len = fps.us_to_frames(item.duration_us + 1).max(1);
            let mut c = Clip::new(ClipKind::Media { media: item.id }, item.name.clone(), start, len);
            c.source_duration_us = item.duration_us.max(fps.frames_to_us(1));
            let kinds = [(TrackKind::Video, item.has_video()), (TrackKind::Audio, item.has_audio)];
            for kind in kinds.into_iter().filter(|k| k.1).map(|k| k.0) {
                let r = t.add_track(kind, None);
                t.track_mut(r).unwrap().name = item.name.clone();
                t.overwrite(vec![(r, c.clone())])?;
            }
        }
        if t.audio.is_empty() {
            t.add_track(TrackKind::Audio, None);
        }
        // One sound at a time: the first camera's, until another is chosen.
        self.timelines.push(t);
        Ok(id)
    }

    /// Number of angles a multicam clip can show.
    pub fn angles(&self, clip: &Clip) -> usize {
        clip.nested_id()
            .and_then(|n| self.timeline_by_id(n))
            .filter(|t| t.kind == TimelineKind::Multicam)
            .map_or(0, |t| t.video.len())
    }

    /// Shows another angle from a frame on: cuts there, or changes the whole clip.
    pub fn cut_to_angle(&mut self, id: Id, at: i64, angle: usize, cut: bool) -> EditResult<Id> {
        let c = self.timeline().clip(id).ok_or(EditError::NoSuchClip)?.clone();
        if angle >= self.angles(&c) {
            return Err(EditError::BadValue);
        }
        if c.angle == Some(angle) {
            return Ok(id);
        }
        let t = self.timeline_mut();
        let mut target = id;
        if cut && c.start < at && at < c.end() {
            target = t.split(&[id], at)?.first().copied().unwrap_or(id);
        }
        t.clip_mut(target).ok_or(EditError::NoSuchClip)?.angle = Some(angle);
        Ok(target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::Rational;

    const FPS: Rational = Rational::new(24, 1);

    fn clip(name: &str, start: i64, len: i64) -> Clip {
        let mut c = Clip::new(ClipKind::Media { media: 1 }, name, start, len);
        c.source_duration_us = FPS.frames_to_us(len + 20);
        c.source_in_us = FPS.frames_to_us(10);
        c
    }

    fn names(t: &Timeline, kind: TrackKind) -> Vec<Vec<(String, i64, i64)>> {
        t.tracks(kind).iter().map(|t| t.clips.iter().map(|c| (c.name.clone(), c.start, c.end())).collect()).collect()
    }

    #[test]
    fn a_compound_clip_opens_up_to_what_it_was() {
        let mut p = Project::new("p");
        let ids = p
            .timeline_mut()
            .overwrite(vec![
                (TrackRef::video(0), clip("a", 0, 50)),
                (TrackRef::video(0), clip("b", 50, 50)),
                (TrackRef::video(1), clip("c", 60, 20)),
                (TrackRef::audio(0), clip("s", 50, 50)),
            ])
            .unwrap();
        let before = (names(p.timeline(), TrackKind::Video), names(p.timeline(), TrackKind::Audio));
        let new = p.make_compound(&ids[1..]).unwrap();
        p.timelines.iter().for_each(|t| t.check().unwrap());
        assert_eq!(names(p.timeline(), TrackKind::Video)[0].len(), 2);
        assert_eq!(p.timeline().with_linked(&new[..1]).len(), 2);
        assert_eq!(names(&p.timelines[1], TrackKind::Video), [vec![("b".into(), 0, 50)], vec![("c".into(), 10, 30)]]);
        assert!(p.reaches(1, p.timelines[1].id) && !p.reaches(p.timelines[1].id, 1));
        assert!(p.make_nested(1, None).is_empty(), "a timeline cannot hold itself");
        // Trimmed, it brings back only what it showed.
        let mut q = p.clone();
        q.timeline_mut().trim(&new, crate::Edge::Start, 15, false).unwrap();
        q.decompose(new[0]).unwrap();
        q.timeline().check().unwrap();
        assert_eq!(names(q.timeline(), TrackKind::Video)[0][1], ("b".into(), 65, 100));
        assert_eq!(names(q.timeline(), TrackKind::Video)[1][0], ("c".into(), 65, 80));
        p.decompose(new[0]).unwrap();
        assert_eq!((names(p.timeline(), TrackKind::Video), names(p.timeline(), TrackKind::Audio)), before);
    }

    #[test]
    fn multicam_lines_up_and_cuts() {
        let mut p = Project::new("p");
        let item = |n: &str| {
            let mut m = MediaItem::stub(n.into(), MediaKind::Video);
            (m.width, m.height, m.has_audio, m.fps) = (640, 360, true, FPS);
            m.duration_us = 10_000_000;
            m
        };
        let ids: Vec<Id> = ["a.mp4", "b.mp4", "c.mp4"].iter().map(|n| p.add_media(item(n))).collect();
        let angles: Vec<Angle> = ids.iter().zip([0, 1_000_000, -500_000]).map(|(m, o)| Angle { media: *m, offset_us: o }).collect();
        let id = p.make_multicam(&angles).unwrap();
        let t = p.timeline_by_id(id).unwrap();
        t.check().unwrap();
        assert_eq!(t.video.iter().map(|t| t.clips[0].start).collect::<Vec<_>>(), [12, 36, 0]);
        let clips = p.make_nested(id, None);
        assert_eq!(clips.len(), 2);
        let (new, _) = p.timeline_mut().source_edit(clips, crate::edit::SourceEdit::Append, Some(0), Some(0), 0).unwrap();
        let right = p.cut_to_angle(new[0], 100, 2, true).unwrap();
        assert_ne!(right, new[0]);
        assert_eq!(p.timeline().clip(right).unwrap().angle, Some(2));
        assert_eq!(p.timeline().audio[0].clips.len(), 1, "the sound is not cut");
        assert_eq!(p.cut_to_angle(right, 120, 9, true), Err(EditError::BadValue));
        p.timeline().check().unwrap();
    }

    #[test]
    fn another_frame_rate_keeps_the_moments() {
        let mut t = Timeline::new(1, "T", FPS, 1920, 1080);
        t.overwrite(vec![(TrackRef::video(0), clip("a", 0, 48)), (TrackRef::video(0), clip("b", 48, 24))]).unwrap();
        t.set_fps(Rational::new(30, 1));
        t.check().unwrap();
        assert_eq!(names(&t, TrackKind::Video)[0], [("a".into(), 0, 60), ("b".into(), 60, 90)]);
        t.set_fps(Rational::new(30000, 1001));
        t.check().unwrap();
        t.set_fps(FPS);
        assert_eq!(names(&t, TrackKind::Video)[0], [("a".into(), 0, 48), ("b".into(), 48, 72)]);
    }

    #[test]
    fn a_speed_curve_covers_the_right_media() {
        let mut c = clip("a", 0, 100);
        c.source_duration_us = FPS.frames_to_us(1000);
        let mut a = crate::Anim::new(100.0);
        a.set_key(0, 100.0);
        a.set_key(100, 300.0);
        c.params.put(crate::ParamId::Speed, a);
        // From 1x to 3x is 2x on average.
        let span = FPS.us_to_frames_round(c.span_us(100, FPS));
        assert!((span - 200).abs() <= 1, "{span}");
        assert_eq!(FPS.us_to_frames_round(c.span_us(-10, FPS)), -10);
        // Cutting it anywhere shows the same pictures.
        let shown: Vec<i64> = (0..100).map(|f| c.source_us(f, FPS)).collect();
        let mut right = c.clone();
        right.trim_head(37, FPS);
        for f in 0..63 {
            assert!((right.source_us(f, FPS) - shown[f as usize + 37]).abs() < 50, "{f}");
        }
    }
}
