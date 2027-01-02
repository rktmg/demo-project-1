// SPDX-License-Identifier: GPL-3.0-or-later
use yc_core::edit::SourceEdit;
use yc_core::*;

const FPS: Rational = Rational::new(24, 1);

fn us(frames: i64) -> i64 {
    FPS.frames_to_us(frames)
}

/// A clip whose media is `media` frames long and which starts `head` frames into it.
fn clip(name: &str, start: i64, len: i64, head: i64, media: i64) -> Clip {
    let mut c = Clip::new(ClipKind::Media { media: 1 }, name, start, len);
    c.source_in_us = us(head);
    c.source_duration_us = us(media);
    c
}

fn timeline(clips: &[(TrackRef, Clip)]) -> (Timeline, Vec<Id>) {
    let mut t = Timeline::new(1, "T", FPS, 1920, 1080);
    let ids = t.overwrite(clips.to_vec()).unwrap();
    t.check().unwrap();
    (t, ids)
}

fn layout(t: &Timeline, r: TrackRef) -> Vec<(String, i64, i64)> {
    t.track(r).unwrap().clips.iter().map(|c| (c.name.clone(), c.start, c.end())).collect()
}

fn l(v: &[(&str, i64, i64)]) -> Vec<(String, i64, i64)> {
    v.iter().map(|x| (x.0.to_string(), x.1, x.2)).collect()
}

const V1: TrackRef = TrackRef { kind: TrackKind::Video, index: 0 };
const V2: TrackRef = TrackRef { kind: TrackKind::Video, index: 1 };
const A1: TrackRef = TrackRef { kind: TrackKind::Audio, index: 0 };
const A2: TrackRef = TrackRef { kind: TrackKind::Audio, index: 1 };

#[test]
fn overwriting_the_middle_leaves_both_ends_with_their_picture() {
    let (mut t, _) = timeline(&[(V1, clip("a", 0, 100, 10, 200))]);
    t.overwrite(vec![(V1, clip("b", 40, 20, 0, 20))]).unwrap();
    t.check().unwrap();
    assert_eq!(layout(&t, V1), l(&[("a", 0, 40), ("b", 40, 60), ("a", 60, 100)]));
    let right = &t.track(V1).unwrap().clips[2];
    assert_eq!(FPS.us_to_frames(right.source_us(0, FPS)), 70);
}

#[test]
fn insert_ripples_only_sync_locked_unlocked_tracks() {
    let (mut t, _) = timeline(&[
        (V1, clip("a", 0, 100, 0, 100)),
        (A1, clip("snd", 50, 50, 0, 50)),
        (A2, clip("music", 0, 100, 0, 100)),
    ]);
    t.audio[1].sync_lock = false;
    t.audio[0].locked = true;
    let c = vec![(TrackKind::Video, clip("n", 0, 10, 0, 30))];
    let (_, end) = t.source_edit(c, SourceEdit::Insert, Some(0), Some(0), 30).unwrap();
    assert_eq!(end, 40);
    assert_eq!(layout(&t, V1), l(&[("a", 0, 30), ("n", 30, 40), ("a", 40, 110)]));
    assert_eq!(layout(&t, A1), l(&[("snd", 50, 100)]));
    assert_eq!(layout(&t, A2), l(&[("music", 0, 100)]));
}

#[test]
fn three_point_rules() {
    let (t0, _) = timeline(&[]);
    let source = || vec![(TrackKind::Video, clip("s", 0, 50, 10, 100))];
    // In only: lands there.
    let mut t = t0.clone();
    t.mark_in = Some(20);
    t.source_edit(source(), SourceEdit::Overwrite, Some(0), None, 0).unwrap();
    assert_eq!(layout(&t, V1), l(&[("s", 20, 70)]));
    // In and out: the range sets the length.
    let mut t = t0.clone();
    t.mark_in = Some(20);
    t.mark_out = Some(30);
    t.source_edit(source(), SourceEdit::Overwrite, Some(0), None, 0).unwrap();
    assert_eq!(layout(&t, V1), l(&[("s", 20, 30)]));
    // Out only: ends there, and a clip that does not fit loses its head.
    let mut t = t0.clone();
    t.mark_out = Some(30);
    t.source_edit(source(), SourceEdit::Overwrite, Some(0), None, 0).unwrap();
    assert_eq!(layout(&t, V1), l(&[("s", 0, 30)]));
    assert_eq!(FPS.us_to_frames(t.video[0].clips[0].source_in_us), 30);
    // No target: refused.
    assert_eq!(
        t.source_edit(source(), SourceEdit::Overwrite, None, None, 0),
        Err(EditError::NoTrack)
    );
}

#[test]
fn place_on_top_append_and_replace() {
    let (mut t, _) = timeline(&[(V1, clip("a", 0, 50, 0, 50)), (V2, clip("b", 0, 50, 0, 50))]);
    let s = |len| vec![(TrackKind::Video, clip("s", 0, len, 0, 100))];
    t.source_edit(s(10), SourceEdit::PlaceOnTop, Some(0), None, 5).unwrap();
    assert_eq!(t.video.len(), 3);
    assert_eq!(layout(&t, TrackRef::video(2)), l(&[("s", 5, 15)]));
    t.source_edit(s(10), SourceEdit::Append, Some(0), None, 5).unwrap();
    assert_eq!(layout(&t, V1), l(&[("a", 0, 50), ("s", 50, 60)]));
    t.source_edit(s(10), SourceEdit::Replace, Some(0), None, 20).unwrap();
    assert_eq!(layout(&t, V1), l(&[("s", 0, 50), ("s", 50, 60)]));
    t.check().unwrap();
}

#[test]
fn a_cut_linked_pair_becomes_two_pairs() {
    let mut v = clip("v", 0, 100, 0, 100);
    let mut a = clip("a", 0, 100, 0, 100);
    v.link = 90;
    a.link = 90;
    let (mut t, ids) = timeline(&[(V1, v), (A1, a)]);
    let right = t.split(&ids, 40).unwrap();
    assert_eq!(right.len(), 2);
    assert_eq!(t.with_linked(&[right[0]]).len(), 2);
    assert_eq!(t.with_linked(&[ids[0]]).len(), 2);
    assert!(t.with_linked(&[ids[0]]).iter().all(|i| ids.contains(i)));
    // And joins back to what it was.
    t.join(ids[0], right[0]).unwrap();
    assert_eq!(layout(&t, V1), l(&[("v", 0, 100)]));
    // The other half still is two clips, which is no reason to join different sources.
    let other = t.overwrite(vec![(V1, clip("x", 100, 10, 50, 100))]).unwrap();
    assert_eq!(t.join(ids[0], other[0]), Err(EditError::NotContinuous));
}

#[test]
fn ripple_delete_keeps_other_tracks_in_sync_when_they_have_room() {
    let (mut t, ids) = timeline(&[
        (V1, clip("a", 0, 10, 0, 10)),
        (V1, clip("b", 10, 10, 0, 10)),
        (V1, clip("c", 20, 10, 0, 10)),
        (V2, clip("title", 22, 5, 0, 5)),
        (A1, clip("music", 0, 30, 0, 30)),
    ]);
    t.ripple_delete(&[ids[1]]).unwrap();
    assert_eq!(layout(&t, V1), l(&[("a", 0, 10), ("c", 10, 20)]));
    assert_eq!(layout(&t, V2), l(&[("title", 12, 17)]));
    assert_eq!(layout(&t, A1), l(&[("music", 0, 30)]));
}

#[test]
fn trims_stop_at_media_and_neighbours() {
    let (t0, ids) = timeline(&[
        (V1, clip("a", 10, 20, 5, 40)),
        (V1, clip("b", 40, 20, 8, 28)),
    ]);
    // Head: 5 frames of handle.
    let mut t = t0.clone();
    assert_eq!(t.trim(&[ids[0]], Edge::Start, -50, false), Ok(-5));
    // Tail: 15 frames of handle, but only 10 to the neighbour.
    assert_eq!(t.trim(&[ids[0]], Edge::End, 50, false), Ok(10));
    // Rippling, the neighbour moves away.
    let mut t = t0.clone();
    assert_eq!(t.trim(&[ids[0]], Edge::End, 50, true), Ok(15));
    assert_eq!(layout(&t, V1), l(&[("a", 10, 45), ("b", 55, 75)]));
    // At least one frame stays.
    assert_eq!(t.trim(&[ids[1]], Edge::Start, 500, true), Ok(19));
    assert_eq!(layout(&t, V1), l(&[("a", 10, 45), ("b", 55, 56)]));
    t.check().unwrap();
}

#[test]
fn roll_slip_and_slide() {
    let (t0, ids) = timeline(&[
        (V1, clip("a", 0, 20, 0, 30)),
        (V1, clip("b", 20, 20, 10, 40)),
        (V1, clip("c", 40, 20, 4, 40)),
    ]);
    let mut t = t0.clone();
    assert_eq!(t.roll(&[ids[0]], 100), Ok(10));
    assert_eq!(layout(&t, V1), l(&[("a", 0, 30), ("b", 30, 40), ("c", 40, 60)]));
    let mut t = t0.clone();
    assert_eq!(t.slip(&[ids[1]], -100), Ok(-10));
    assert_eq!(t.slip(&[ids[1]], 100), Ok(20));
    assert_eq!(layout(&t, V1), layout(&t0, V1));
    let mut t = t0.clone();
    assert_eq!(t.slide(&[ids[1]], -100), Ok(-4));
    assert_eq!(layout(&t, V1), l(&[("a", 0, 16), ("b", 16, 36), ("c", 36, 60)]));
    t.check().unwrap();
}

#[test]
fn reversed_clips_keep_their_picture_when_cut() {
    let mut c = clip("r", 0, 40, 10, 100);
    c.reverse = true;
    let (mut t, ids) = timeline(&[(V1, c)]);
    let shown = |t: &Timeline, f: i64| {
        let c = t.video[0].clip_at(f).unwrap();
        FPS.us_to_frames(c.source_us(f - c.start, FPS))
    };
    let before: Vec<i64> = (0..40).map(|f| shown(&t, f)).collect();
    assert_eq!((before[0], before[39]), (49, 10));
    let right = t.split(&ids, 15).unwrap();
    assert_eq!((0..40).map(|f| shown(&t, f)).collect::<Vec<_>>(), before);
    t.trim(&ids, Edge::Start, 5, false).unwrap();
    assert_eq!((5..40).map(|f| shown(&t, f)).collect::<Vec<_>>(), before[5..]);
    t.trim(&ids, Edge::Start, -5, false).unwrap();
    t.join(ids[0], right[0]).unwrap();
    assert_eq!((0..40).map(|f| shown(&t, f)).collect::<Vec<_>>(), before);
}

#[test]
fn moving_past_the_top_track_makes_one() {
    let mut v = clip("v", 0, 10, 0, 10);
    let mut a = clip("a", 0, 10, 0, 10);
    v.link = 90;
    a.link = 90;
    let (mut t, ids) = timeline(&[(V1, v), (A1, a), (V2, clip("x", 25, 10, 0, 10))]);
    t.move_clips(&ids[..2], 20, 7, TrackKind::Video, false).unwrap();
    assert_eq!(t.video.len(), 3);
    assert_eq!(layout(&t, TrackRef::video(2)), l(&[("v", 20, 30)]));
    assert_eq!(layout(&t, A1), l(&[("a", 20, 30)]));
    // Never before frame 0.
    t.move_clips(&ids[..2], -500, 0, TrackKind::Video, false).unwrap();
    assert_eq!(layout(&t, A1), l(&[("a", 0, 10)]));
}

#[test]
fn transitions_need_handles_and_shrink_with_their_clips() {
    let (mut t, ids) = timeline(&[
        (V1, clip("a", 0, 40, 0, 50)),
        (V1, clip("b", 40, 40, 6, 46)),
        (V1, clip("c", 80, 40, 0, 40)),
    ]);
    // 10 frames after a's tail, 6 before b's head: at most 13 frames.
    t.set_transition(ids[0], Edge::End, TransitionKind::CrossDissolve, 100).unwrap();
    assert_eq!(t.clip(ids[1]).unwrap().transition_in.unwrap().duration, 13);
    assert_eq!(
        t.set_transition(ids[2], Edge::Start, TransitionKind::CrossDissolve, 10),
        Err(EditError::NoHandles)
    );
    // Shown on both sides of the cut and nowhere else.
    let kinds: Vec<bool> = (0..120)
        .map(|f| matches!(eval::track_layer(&t.video[0], f), Some(eval::Layer::Transition { .. })))
        .collect();
    assert_eq!(kinds.iter().filter(|k| **k).count(), 13);
    assert!(kinds[34] && kinds[46] && !kinds[33] && !kinds[47]);
    t.trim(&[ids[1]], Edge::Start, -3, false).unwrap();
    t.check().unwrap();
    // Moving b away turns the dissolve into a fade from black at its head.
    t.move_clips(&[ids[1]], 200, 0, TrackKind::Video, false).unwrap();
    t.check().unwrap();
    let b = t.clip(ids[1]).unwrap();
    assert!(matches!(
        eval::track_layer(&t.video[0], b.start),
        Some(eval::Layer::Transition { from: None, .. })
    ));
}

#[test]
fn locked_tracks_never_change() {
    let (mut t, ids) = timeline(&[(V1, clip("a", 0, 40, 0, 50))]);
    t.video[0].locked = true;
    let before = t.video.clone();
    assert_eq!(t.delete(&ids), Err(EditError::Locked));
    assert_eq!(t.trim(&ids, Edge::End, 5, false), Err(EditError::Locked));
    assert_eq!(t.split(&ids, 5), Err(EditError::Locked));
    assert!(t.lift_range(0, 10).is_ok());
    assert_eq!(t.video, before);
}

#[test]
fn undo_redo_and_gestures() {
    let mut d = Document::new(Project::new("p"));
    let start = d.project().clone();
    d.edit("Add", |p| p.timeline_mut().overwrite(vec![(V1, clip("a", 0, 10, 0, 10))])).unwrap();
    // A failing command changes nothing and leaves no step.
    let r = d.edit("Bad", |p| {
        p.timeline_mut().lift_range(0, 5)?;
        Err::<(), _>(EditError::Locked)
    });
    assert!(r.is_err() && d.undo_name() == Some("Add"));
    let id = d.project().timeline().video[0].clips[0].id;
    d.begin("Move");
    for x in [5, 50, 3] {
        d.update(|p| p.timeline_mut().move_clips(&[id], x, 0, TrackKind::Video, false)).unwrap();
    }
    d.commit();
    assert_eq!(d.project().timeline().clip(id).unwrap().start, 3);
    assert!(d.undo());
    assert_eq!(d.project().timeline().clip(id).unwrap().start, 0);
    assert!(d.undo() && !d.undo());
    assert_eq!(**d.project(), *start);
    assert!(d.redo() && d.redo() && !d.redo());
    assert_eq!(d.project().timeline().clip(id).unwrap().start, 3);
}

#[test]
fn projects_survive_saving() {
    let dir = std::env::temp_dir().join(format!("yc-save-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("film.yacut");
    let mut d = Document::new(Project::new("p"));
    d.edit("Add", |p| {
        let mut c = clip("a", 0, 10, 0, 10);
        c.params.set(ParamId::ZoomX, 0, 2.0);
        c.effects.push(Effect::new(EffectKind::GaussianBlur));
        c.grade.node_mut(0).curves[1].insert(0.5, 0.6);
        c.comp = Some(Comp::for_clip(true).into());
        p.timeline_mut().overwrite(vec![(V1, c)])
    })
    .unwrap();
    assert!(d.is_modified());
    d.save(&file).unwrap();
    assert!(!d.is_modified());
    let loaded = Document::load(&file).unwrap();
    assert_eq!(**loaded.project(), **d.project());
    // Garbage and newer formats are refused with a message.
    std::fs::write(dir.join("x.yacut"), "{\"format\": 99}").unwrap();
    assert!(Document::load(&dir.join("x.yacut")).err().unwrap().contains("newer"));
    std::fs::write(dir.join("y.yacut"), "hello").unwrap();
    assert!(Document::load(&dir.join("y.yacut")).is_err());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn grades_of_the_first_format_move_into_a_node() {
    let mut p = Project::new("p");
    let mut c = clip("a", 0, 10, 0, 10);
    c.params.set(ParamId::ZoomX, 0, 2.0);
    c.params.set(ParamId::GainR, 0, 1.5);
    c.curves[0].insert(0.5, 0.6);
    p.timeline_mut().overwrite(vec![(V1, c)]).unwrap();
    p.format = 1;
    let file = std::env::temp_dir().join(format!("yc-old-{}.yacut", std::process::id()));
    std::fs::write(&file, serde_json::to_string(&p).unwrap()).unwrap();
    let d = Document::load(&file).unwrap();
    std::fs::remove_file(&file).unwrap();
    let c = &d.project().timeline().video[0].clips[0];
    assert_eq!(c.params.at(ParamId::ZoomX, 0), 2.0);
    assert_eq!(c.params.at(ParamId::GainR, 0), 1.0);
    assert_eq!(c.grade.nodes[0].params.at(ParamId::GainR, 0), 1.5);
    assert_eq!(c.grade.nodes[0].curves[0].points.len(), 3);
    assert_eq!(d.project().format, 2);
}

struct Rng(u64);
impl Rng {
    fn below(&mut self, n: i64) -> i64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as i64 % n
    }
    fn range(&mut self, a: i64, b: i64) -> i64 {
        a + self.below(b - a + 1)
    }
}

/// Thousands of random edits in a row: whatever happens, clips never overlap, never leave
/// their media, and transitions always have the frames they show.
#[test]
fn random_edits_keep_every_rule() {
    for seed in 1..=400u64 {
        let mut g = Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut d = Document::new(Project::new("p"));
        if seed % 2 == 0 {
            d.edit("fps", |p| {
                p.timeline_mut().fps = Rational::new(30000, 1001);
                Ok(())
            })
            .unwrap();
        }
        for step in 0..250 {
            let t = d.project().timeline().clone();
            let all: Vec<Id> = t.clips().map(|c| c.id).collect();
            let pick = |g: &mut Rng| all.get(g.below(all.len().max(1) as i64) as usize).copied();
            let one = pick(&mut g).unwrap_or(0);
            let ids = if g.below(3) > 0 { t.with_linked(&[one]) } else { vec![one] };
            let at = g.range(0, 400);
            let delta = g.range(-60, 60);
            let edge = if g.below(2) == 0 { Edge::Start } else { Edge::End };
            let op = g.below(26);
            let (len, head) = (g.range(1, 80), g.range(0, 40));
            let (x, y, z) = (g.range(-2, 2), g.range(1, 40), g.below(5));
            let r = d.edit("op", |p| {
                if op == 25 {
                    let t = p.timeline();
                    let ids: Vec<Id> = ids.iter().copied().filter(|i| t.clip(*i).is_some_and(|c| c.nested_id().is_none())).collect();
                    let new = p.make_compound(&ids)?;
                    p.timelines.last().unwrap().check().map_err(|e| panic!("inner: {e}"))?;
                    return if z < 2 { Ok(()) } else { p.decompose(new[0]).map(|_| ()) };
                }
                let t = p.timeline_mut();
                let fps = t.fps;
                match op {
                    0..=3 => {
                        let mut c = clip("n", 0, len, 0, 1);
                        c.source_in_us = fps.frames_to_us(head);
                        c.source_duration_us = fps.frames_to_us(head + len + y);
                        c.reverse = z == 0;
                        let c = vec![(TrackKind::Video, c.clone()), (TrackKind::Audio, c)];
                        let mode = [
                            SourceEdit::Insert,
                            SourceEdit::Overwrite,
                            SourceEdit::PlaceOnTop,
                            SourceEdit::Append,
                            SourceEdit::Replace,
                        ][z as usize];
                        t.source_edit(c, mode, Some(0), Some(0), at).map(|_| ())
                    }
                    4 => t.split(&ids, at).map(|_| ()),
                    5 => t.delete(&ids),
                    6 => t.ripple_delete(&ids),
                    7 => {
                        let k = if z < 3 { TrackKind::Video } else { TrackKind::Audio };
                        t.move_clips(&ids, delta, x, k, z == 1).map(|_| ())
                    }
                    8 => t.trim(&t.trim_group(one, edge, true).clone(), edge, delta, false).map(|_| ()),
                    9 => t.trim(&t.trim_group(one, edge, true).clone(), edge, delta, true).map(|_| ()),
                    10 => t.roll(&[one], delta).map(|_| ()),
                    11 => t.slip(&ids, delta).map(|_| ()),
                    12 => t.slide(&ids, delta).map(|_| ()),
                    13 => t.set_transition(one, edge, TransitionKind::CrossDissolve, y).map(|_| ()),
                    14 => t.set_speed(&ids, [0.5, 0.73, 1.0, 2.0, 3.1][z as usize], x > 0, y > 20),
                    15 => {
                        let b = t.copy(&ids);
                        t.paste(&b, at, z > 2).map(|_| ())
                    }
                    16 => t.extract_range(at, at + y),
                    17 => t.delete_gaps().map(|_| ()),
                    18 if y % 2 == 0 => t.swap_with(one, z > 2, y % 4 == 0),
                    18 => {
                        // Stretches of a clip and what is linked to it; the rest has to follow.
                        let c = t.clip(one).ok_or(EditError::NoSuchClip)?;
                        let v = vec![(c.start + x.abs() % 9, c.start + x.abs() % 9 + 1 + y % 7), (c.start + 20, c.start + 31)];
                        t.cut_out(&[(one, v)], z > 1, z != 4).map(|_| ())
                    }
                    19 => {
                        let r = [(24, 1), (25, 1), (30000, 1001), (60, 1), (24000, 1001)][z as usize];
                        // Not too often: a very high rate makes everything long.
                        if y < 8 {
                            t.set_fps(Rational::new(r.0, r.1));
                        }
                        Ok(())
                    }
                    20 => {
                        let c = t.clip(one).ok_or(EditError::NoSuchClip)?;
                        let (len, room) = (c.duration, c.source_duration_us - c.source_in_us);
                        let t = t.clip_mut(one).unwrap();
                        let mut a = Anim::new(100.0);
                        a.set_key(0, 60.0 + y as f64);
                        a.set_key(len.max(2) / 2, 20.0 + y as f64 * 2.0);
                        t.params.put(ParamId::Speed, a);
                        // The inspector refuses a curve the media is too short for.
                        if t.source_duration_us > 0 && t.span_us(len, fps) > room {
                            return Err(EditError::NoHandles);
                        }
                        p.timeline_mut().tidy();
                        Ok(())
                    }
                    21 => t.align_transition(one, [Alignment::Center, Alignment::Start, Alignment::End][z as usize % 3]),
                    22 => {
                        t.mark_in = Some(at);
                        t.mark_out = Some(at + y);
                        let c = vec![(TrackKind::Video, clip("f", 0, len, head, head + len))];
                        let mode = if z > 1 { SourceEdit::FitToFill } else { SourceEdit::RippleOverwrite };
                        t.source_edit(c, mode, Some(0), None, at).map(|_| ())
                    }
                    23 => {
                        let c = Timeline::caption("hello", 0, len);
                        t.source_edit(vec![(TrackKind::Subtitle, c)], SourceEdit::Overwrite, None, None, at).map(|_| ())
                    }
                    _ => t.lift_range(at, at + y),
                }
            });
            let after = d.project().timeline();
            after.check().unwrap_or_else(|e| panic!("seed {seed} step {step} op {op} {r:?}: {e}"));
        }
        // Undo leads back to the empty project.
        while d.undo() {}
        assert_eq!(d.project().timeline().duration(), 0);
    }
}

#[test]
fn stretches_are_cut_out_of_a_pair_and_closed() {
    let (mut t, ids) = timeline(&[
        (V1, clip("a", 10, 100, 0, 200)),
        (A1, clip("a", 10, 100, 0, 200)),
        (V1, clip("b", 110, 20, 0, 20)),
    ]);
    t.link(&ids[..2]).unwrap();
    // One at the very start, one inside, one that reaches past the end.
    let n = t.cut_out(&[(ids[1], vec![(50, 60), (0, 20), (100, 400)])], true, true).unwrap();
    t.check().unwrap();
    assert_eq!(n, 30);
    assert_eq!(layout(&t, V1), l(&[("a", 10, 40), ("a", 40, 80), ("b", 80, 100)]));
    assert_eq!(layout(&t, A1), l(&[("a", 10, 40), ("a", 40, 80)]));
    let second = &t.track(A1).unwrap().clips[1];
    assert_eq!(FPS.us_to_frames(second.source_us(0, FPS)), 50);
    // Without closing, the rest stays where it is.
    let id = t.track(V1).unwrap().clips[2].id;
    assert_eq!(t.cut_out(&[(id, vec![(85, 90)])], true, false).unwrap(), 5);
    assert_eq!(layout(&t, V1)[2..], l(&[("b", 80, 85), ("b", 90, 100)]));
    assert_eq!(t.cut_out(&[(id, vec![(95, 90)])], true, true).unwrap(), 0);
}

#[test]
fn media_goes_into_folders_and_out_again() {
    let mut p = Project::new("p");
    let id = p.add_media(MediaItem::stub("/a.mp4".into(), MediaKind::Video));
    let a = p.add_folder("Interviews");
    assert_eq!((a.as_str(), p.add_folder("Interviews").as_str()), ("Interviews", "Interviews 2"));
    p.move_to_folder(&[id], &a);
    p.rename_folder(&a, "Talks");
    assert_eq!((p.media[0].bin.as_str(), p.folders()), ("Talks", vec!["Interviews 2".into(), "Talks".to_string()]));
    p.rename_folder("Talks", "");
    assert_eq!((p.media[0].bin.as_str(), p.folders().len()), ("", 1));
}

#[test]
fn a_wide_film_becomes_an_upright_one() {
    let mut p = Project::new("p");
    let mut m = MediaItem::stub("/a.mp4".into(), MediaKind::Video);
    (m.width, m.height, m.duration_us) = (1920, 1080, 10_000_000);
    let id = p.add_media(m);
    let mut full = Clip::new(ClipKind::Media { media: id }, "full", 0, 50);
    full.params.set(ParamId::PosX, 0, 192.0);
    let mut small = Clip::new(ClipKind::Media { media: id }, "small", 0, 50);
    small.params.set(ParamId::ZoomX, 0, 0.3);
    small.params.set(ParamId::ZoomY, 0, 0.3);
    p.timeline_mut().overwrite(vec![(V1, full), (V2, small)]).unwrap();
    p.reframe(1080, 1920, true);
    let t = p.timeline();
    assert_eq!((t.width, t.height), (1080, 1920));
    let z = |r: TrackRef| t.track(r).unwrap().clips[0].params.at(ParamId::ZoomY, 0);
    // 1080 wide it would be 607.5 high; to fill 1920 it is 3.16 times as large.
    assert!((z(V1) - 1920.0 / 607.5).abs() < 1e-6, "{}", z(V1));
    assert_eq!(z(V2), 0.3);
    assert!((t.video[0].clips[0].params.at(ParamId::PosX, 0) - 108.0).abs() < 1e-9);
    // And back again.
    p.reframe(1920, 1080, true);
    assert!((p.timeline().video[0].clips[0].params.at(ParamId::ZoomX, 0) - 1.0).abs() < 1e-6);
}

#[test]
fn linked_clips_change_places_together() {
    // The sound of the middle clip is missing, so the neighbours differ on the two tracks.
    let (mut t, ids) = timeline(&[
        (V1, clip("a", 0, 100, 0, 300)),
        (A1, clip("a", 0, 100, 0, 300)),
        (V1, clip("b", 100, 60, 0, 300)),
        (V1, clip("c", 160, 50, 0, 300)),
        (A1, clip("c", 160, 50, 0, 300)),
    ]);
    t.link(&[ids[0], ids[1]]).unwrap();
    t.link(&[ids[3], ids[4]]).unwrap();
    let first = t.clone();
    t.swap_with(ids[0], true, true).unwrap();
    t.check().unwrap();
    assert_eq!(layout(&t, V1), l(&[("b", 0, 60), ("a", 60, 160), ("c", 160, 210)]));
    assert_eq!(layout(&t, A1), l(&[("a", 60, 160), ("c", 160, 210)]));
    t.swap_with(ids[1], false, true).unwrap_err();
    t.swap_with(ids[0], false, true).unwrap();
    assert_eq!(t, first);
    // Both with sound.
    t.swap_with(ids[2], true, true).unwrap();
    assert_eq!(layout(&t, V1), l(&[("a", 0, 100), ("c", 100, 150), ("b", 150, 210)]));
    assert_eq!(layout(&t, A1), l(&[("a", 0, 100), ("c", 100, 150)]));
    // A sound in the way: nothing moves, and it is told.
    let (mut t, ids) = timeline(&[(V1, clip("a", 0, 100, 0, 300)), (A1, clip("a", 0, 100, 0, 300)), (V1, clip("b", 100, 60, 0, 300)), (A1, clip("x", 110, 300, 0, 300))]);
    t.link(&ids[..2]).unwrap();
    let before = t.clone();
    assert_eq!(t.swap_with(ids[0], true, true), Err(EditError::InTheWay));
    assert_eq!(t, before);
    // Without linked selection only the picture goes.
    t.swap_with(ids[0], true, false).unwrap();
    assert_eq!(layout(&t, A1)[0], l(&[("a", 0, 100)])[0]);
}

#[test]
fn texts_stay_over_their_words_when_stretches_go() {
    let text = |name: &str, a: i64, b: i64| {
        let mut c = clip(name, a, b - a, 0, 0);
        (c.kind, c.source_duration_us) = (ClipKind::Caption(name.into()), 0);
        c
    };
    let (mut t, ids) = timeline(&[
        (V1, clip("talk", 0, 300, 0, 300)),
        (A1, clip("talk", 0, 300, 0, 300)),
        (V2, text("over", 30, 70)),
        (V2, text("words", 110, 130)),
        (V2, text("in a pause", 205, 215)),
        (V2, text("end", 250, 290)),
        (A2, clip("music", 0, 290, 0, 290)),
    ]);
    t.link(&ids[..2]).unwrap();
    let cuts = vec![(ids[1], vec![(40, 60), (150, 170), (200, 220), (240, 260)])];
    let (left, kept) = t.removable(&cuts, true);
    assert_eq!((left[0].1.as_slice(), kept), ([(40, 60), (150, 170), (240, 260)].as_slice(), 1));
    assert_eq!(t.cut_out(&cuts, true, true).unwrap(), 60);
    t.check().unwrap();
    assert_eq!(layout(&t, V1), l(&[("talk", 0, 40), ("talk", 40, 130), ("talk", 130, 200), ("talk", 200, 240)]));
    assert_eq!(layout(&t, V1), layout(&t, A1));
    assert_eq!(layout(&t, V2), l(&[("over", 30, 50), ("words", 90, 110), ("in a pause", 165, 175), ("end", 200, 230)]));
    assert_eq!(layout(&t, A2), l(&[("music", 0, 290)]));
}

#[test]
fn texts_in_node_graphs_fit_another_shape() {
    let mut p = Project::new("p");
    let mut c = Clip::new(ClipKind::Composition, "c", 0, 50);
    let mut g = Comp::for_clip(false);
    let first = g.last().unwrap();
    let text = g.add_after(first, NodeKind::Text);
    g.add_scene(None);
    let render = g.nodes.iter().find(|n| n.kind == NodeKind::Render3D).unwrap().id;
    let merge = g.add_after(g.last().unwrap(), NodeKind::Merge);
    g.connect(render, merge, 1).unwrap();
    c.comp = Some(std::sync::Arc::new(g.clone()));
    p.timeline_mut().overwrite(vec![(V1, c)]).unwrap();
    p.timeline_mut().width = 1920;
    p.timeline_mut().height = 1080;
    p.reframe(1080, 1920, true);
    let now = p.timeline().video[0].clips[0].comp.clone().unwrap();
    let k = (9.0f64 / 16.0).powi(2);
    let fit: Vec<_> = now.nodes.iter().filter(|n| n.name.starts_with("Fit Text")).collect();
    assert_eq!(fit.len(), 1);
    assert!((fit[0].get("Size", 0) - k).abs() < 1e-9);
    assert!(now.users(text).iter().all(|u| u.0 == fit[0].id));
    let view = |c: &Comp| c.nodes.iter().find(|n| n.kind == NodeKind::Camera3D).map(|n| (n.name.clone(), (n.get("Angle of View", 0) / 2.0).to_radians().tan())).unwrap();
    assert!((view(&now).1 * k - view(&g).1).abs() < 1e-9);
    // Wider than it ever was: nothing grows.
    p.reframe(2560, 1080, true);
    let back = p.timeline().video[0].clips[0].comp.clone().unwrap();
    assert_eq!((back.nodes.len(), view(&back).0), (g.nodes.len(), view(&g).0));
    assert!((view(&back).1 - view(&g).1).abs() < 1e-9);
}

/// Whoever reads the copy of a project while it is saved finds a whole one.
#[test]
fn the_copy_of_a_project_is_never_half_written() {
    let dir = std::env::temp_dir().join(format!("yc-bak-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let f = dir.join("film.yacut");
    let mut p = Project::new("film");
    for i in 0..3000 {
        p.add_media(MediaItem::stub(format!("/media/number {i}.mp4").into(), MediaKind::Video));
    }
    document::write_project(&p, &f).unwrap();
    document::write_project(&p, &f).unwrap();
    let stop = std::sync::atomic::AtomicBool::new(false);
    std::thread::scope(|s| {
        s.spawn(|| {
            (0..40).for_each(|_| document::write_project(&p, &f).unwrap());
            stop.store(true, std::sync::atomic::Ordering::Release);
        });
        while !stop.load(std::sync::atomic::Ordering::Acquire) {
            // Windows may refuse the moment a file is replaced; what is read has to be whole.
            if let Ok(t) = std::fs::read(dir.join("film.yacut.bak")) {
                assert_eq!(t.last(), Some(&b'}'));
            }
        }
    });
    assert!(Document::load(&dir.join("film.yacut.bak")).is_ok());
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 2);
    std::fs::remove_dir_all(dir).unwrap();
}
