// SPDX-License-Identifier: GPL-3.0-or-later
//! `demo FOLDER`: builds a project from Sunrise.mp4, Fractal.mp4, Pattern.mp4, Music.wav and
//! Photo.png in a folder, to try the program with.
use std::path::PathBuf;
use yc_core::edit::SourceEdit;
use yc_core::*;

fn main() {
    let dir = PathBuf::from(std::env::args().nth(1).expect("name a folder"));
    let mut d = Document::new(Project::new("Demo"));
    d.edit("Build", |p| {
        let m: Vec<Id> = ["Sunrise.mp4", "Fractal.mp4", "Pattern.mp4", "Music.wav", "Photo.png"]
            .iter()
            .map(|f| p.add_media(yc_media::probe(&dir.join(f)).unwrap()))
            .collect();
        let fps = p.timeline().fps;
        let us = |f: i64| fps.frames_to_us(f);
        let add = |p: &mut Project, m: Id, a: i64, b: i64, at: i64, v: usize, s: usize| {
            let c = p.make_clips(m, Some((us(a), us(b))), 120);
            p.timeline_mut().source_edit(c, SourceEdit::Overwrite, Some(v), Some(s), at).unwrap().0
        };
        add(p, m[0], 24, 144, 0, 0, 0);
        let b = add(p, m[1], 30, 150, 120, 0, 0);
        let c = add(p, m[2], 20, 140, 240, 0, 0);
        add(p, m[0], 150, 250, 360, 0, 0);
        let pip = add(p, m[1], 100, 190, 260, 1, 0);
        let music = add(p, m[3], 0, 460, 0, 0, 1);
        let t = p.timeline_mut();
        t.set_transition(b[0], Edge::Start, TransitionKind::CrossDissolve, 24)?;
        t.set_transition(c[0], Edge::Start, TransitionKind::WipeLeft, 16)?;
        let x = t.clip_mut(pip[0]).unwrap();
        for (id, v) in [(ParamId::ZoomX, 0.35), (ParamId::ZoomY, 0.35), (ParamId::PosX, 560.0), (ParamId::PosY, -300.0)] {
            x.params.set(id, 0, v);
        }
        x.effects.push(Effect::new(EffectKind::Vignette));
        let x = t.clip_mut(music[0]).unwrap();
        (x.fade_in, x.fade_out) = (24, 72);
        x.params.set(ParamId::Volume, 0, -9.0);
        let x = t.clip_mut(b[0]).unwrap();
        let n = x.grade.node_mut(0);
        n.params.set(ParamId::GammaY, 0, 0.12);
        n.params.set(ParamId::GainR, 0, 1.2);
        n.params.set(ParamId::Saturation, 0, 1.25);
        n.curves[0].insert(0.3, 0.24);
        n.curves[0].insert(0.7, 0.78);
        let title = Title { text: "नेपालको कथा\nA film in Rust".into(), size: 110.0, shadow: true, ..Title::default() };
        let mut tc = Clip::new(ClipKind::Title(title), "Title", 24, 84);
        (tc.fade_in, tc.fade_out) = (12, 12);
        let lower = Clip::new(ClipKind::Title(Title { text: "YamAarCut\nEditor".into(), ..Title::lower_third() }), "Lower Third", 380, 72);
        t.overwrite(vec![(TrackRef::video(1), tc), (TrackRef::video(1), lower)])?;
        // Sound: a bus with a room, a ducker, automation.
        let voices = t.add_bus("Voices");
        let room = t.add_bus("Room");
        t.buses[0].fx = vec![AudioFx::with(AudioFxKind::Equalizer, &[(1, 80.0), (4, 1.0), (5, 250.0), (6, -3.0), (13, 3500.0), (14, 3.5), (18, 2.5)]), AudioFx::new(AudioFxKind::Compressor)];
        t.buses[1].fx = vec![AudioFx::with(AudioFxKind::Reverb, &[(0, 1.0), (2, 2.2)])];
        t.audio[0].output = Some(voices);
        t.audio[0].sends = vec![BusSend { bus: room, db: -14.0, pre: false }];
        let key = Some(t.audio[0].id);
        t.audio[1].fx = vec![AudioFx { key, ..AudioFx::new(AudioFxKind::Ducker) }];
        t.audio[1].name = "Music".into();
        let mut a = Anim::new(0.0);
        [(0, 0.0), (140, 0.0), (200, -10.0), (320, -10.0), (380, 2.0)].iter().for_each(|k| a.set_key(k.0, k.1));
        t.audio[1].automation.insert(Auto::Volume, a);
        t.master_fx = vec![AudioFx::new(AudioFxKind::Limiter)];
        // Captions.
        let cue = |a: f64, b: f64, text: &str| subtitles::Cue { start_us: (a * 1e6) as i64, end_us: (b * 1e6) as i64, text: text.into() };
        t.add_captions(&[cue(5.2, 7.4, "यो एउटा परीक्षण हो"), cue(7.6, 9.8, "Every part of the editor\nis written in Rust"), cue(10.2, 13.0, "धन्यवाद!")], 0)?;
        t.subtitle[0].name = "Nepali".into();
        t.toggle_marker(120, [78, 190, 120]);
        t.toggle_marker(300, [240, 190, 70]);
        t.check().map_err(|e| panic!("{e}"))
    })
    .unwrap();
    d.edit("Nested", |p| {
        // Three cameras and a compound clip after the film.
        let ids: Vec<Id> = p.media.iter().filter(|m| m.kind == MediaKind::Video).map(|m| m.id).collect();
        let angles: Vec<_> = ids.iter().map(|m| nest::Angle { media: *m, offset_us: 0 }).collect();
        let id = p.make_multicam(&angles)?;
        let clips = p.make_nested(id, Some((0, 120)));
        let at = p.timeline().duration();
        let new = p.timeline_mut().source_edit(clips, SourceEdit::Overwrite, Some(0), Some(0), at)?.0;
        let right = p.cut_to_angle(new[0], at + 40, 1, true)?;
        p.cut_to_angle(right, at + 80, 2, true)?;
        let last: Vec<Id> = p.timeline().video[0].clips[3..4].iter().map(|c| c.id).collect();
        let all = p.timeline().with_linked(&last);
        p.make_compound(&all)?;
        Ok(())
    })
    .unwrap();
    d.save(&dir.join("Demo.yacut")).unwrap();
}
