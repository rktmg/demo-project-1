// SPDX-License-Identifier: GPL-3.0-or-later
//! `demo FOLDER`: builds a project from Sunrise.mp4, Fractal.mp4, Pattern.mp4, Music.wav and
//! Photo.png in a folder, to try the program with. Files that are not there yet are made with FFmpeg.
use std::path::PathBuf;
use yc_core::edit::SourceEdit;
use yc_core::*;

fn main() {
    let dir = PathBuf::from(std::env::args().nth(1).expect("name a folder"));
    make_media(&dir);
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
        x.name = "Small Picture".into();
        for (id, v) in [(ParamId::ZoomX, 0.35), (ParamId::ZoomY, 0.35), (ParamId::PosX, 560.0), (ParamId::PosY, -300.0)] {
            x.params.set(id, 0, v);
        }
        // It grows in and drifts away.
        let ease = |list: &[(i64, f64)]| {
            let mut a = Anim::new(0.0);
            a.keys = list.iter().map(|k| Key { frame: k.0, value: k.1, interp: Interp::EaseInOut }).collect();
            a
        };
        for id in [ParamId::ZoomX, ParamId::ZoomY] {
            x.params.put(id, ease(&[(0, 0.2), (24, 0.35), (70, 0.35), (88, 0.28)]));
        }
        x.params.put(ParamId::PosX, ease(&[(0, 700.0), (30, 560.0), (88, 480.0)]));
        x.params.put(ParamId::Rotation, ease(&[(0, -12.0), (30, 0.0)]));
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
    d.edit("Composition", |p| {
        // Letters in space with sparks behind them, on a picture that is out of focus.
        let m = p.media.iter().find(|m| m.name.starts_with("Sunrise")).unwrap().id;
        let fps = p.timeline().fps;
        let at = p.timeline().duration();
        let clips = p.make_clips(m, Some((fps.frames_to_us(120), fps.frames_to_us(240))), 120);
        let new = p.timeline_mut().source_edit(clips, SourceEdit::Overwrite, Some(0), Some(0), at)?.0;
        let c = p.timeline_mut().clip_mut(new[0]).unwrap();
        c.name = "Opening".into();
        c.comp = Some(std::sync::Arc::new(opening()));
        Ok(())
    })
    .unwrap();
    d.save(&dir.join("Demo.yacut")).unwrap();
}

fn opening() -> Comp {
    let mut c = Comp { nodes: Vec::new(), next_id: 1 };
    let set = |c: &mut Comp, id: Id, list: &[(&str, f64)]| {
        let n = c.node_mut(id).unwrap();
        for (l, v) in list {
            let i = n.index_of(l).unwrap_or_else(|| panic!("{l}"));
            n.values[i].base = *v;
        }
    };
    let tint = |c: &mut Comp, id: Id, label: &str, rgb: [f64; 3]| {
        let n = c.node_mut(id).unwrap();
        let i = n.index_of(label).unwrap();
        for (k, v) in rgb.iter().enumerate() {
            n.values[i + k].base = *v;
        }
    };
    let keys = |c: &mut Comp, id: Id, label: &str, list: &[(i64, f64)]| {
        let n = c.node_mut(id).unwrap();
        let i = n.index_of(label).unwrap();
        n.values[i].keys = list.iter().map(|k| Key { frame: k.0, value: k.1, interp: Interp::EaseInOut }).collect();
    };
    let media = c.add(NodeKind::MediaIn, 0.0, 0.0);
    let blur = c.add(NodeKind::Fx(EffectKind::GaussianBlur), 160.0, 0.0);
    set(&mut c, blur, &[("Radius", 26.0)]);
    let ring = c.add(NodeKind::Ellipse, 160.0, -80.0);
    set(&mut c, ring, &[("Width", 1.1), ("Height", 0.7), ("Soft Edge", 0.35), ("Invert", 1.0)]);
    let sparks = c.add(NodeKind::Particles, 160.0, 80.0);
    set(&mut c, sparks, &[("Per Second", 140.0), ("Emitter Width", 1.6), ("Speed", 0.3), ("Gravity", -0.05), ("Size", 16.0), ("Turbulence", 0.5), ("Lifetime", 3.0)]);
    let over = c.add(NodeKind::Merge, 340.0, 0.0);
    let title = c.add(NodeKind::Text3D, 340.0, 170.0);
    c.node_mut(title).unwrap().title = Some(Box::new(Title { text: "YamAarCut".into(), bold: true, ..Title::default() }));
    set(&mut c, title, &[("Depth", 0.3), ("Size", 0.95), ("Shine", 0.5)]);
    let torus = c.add(NodeKind::Shape3D, 340.0, 230.0);
    set(&mut c, torus, &[("Shape", 5.0), ("Size", 3.0), ("Height", 0.35), ("Rotate X", 78.0), ("Z", -0.6), ("Shine", 0.6)]);
    tint(&mut c, title, "Color", [0.93, 0.95, 1.0]);
    tint(&mut c, title, "Side Color", [0.20, 0.42, 0.75]);
    tint(&mut c, torus, "Color", [0.95, 0.55, 0.16]);
    let light = c.add(NodeKind::PointLight, 340.0, 290.0);
    set(&mut c, light, &[("X", -2.0), ("Y", 2.5), ("Z", 3.0), ("Intensity", 0.7)]);
    let soft = c.add(NodeKind::AmbientLight, 340.0, 350.0);
    set(&mut c, soft, &[("Intensity", 0.25)]);
    let camera = c.add(NodeKind::Camera3D, 340.0, 410.0);
    set(&mut c, camera, &[("Look at Target", 1.0), ("Y", 0.35), ("Z", 2.7)]);
    keys(&mut c, camera, "X", &[(0, -2.2), (110, 1.0)]);
    let scene = c.add(NodeKind::Merge3D, 520.0, 260.0);
    let render = c.add(NodeKind::Render3D, 680.0, 170.0);
    let last = c.add(NodeKind::Merge, 680.0, 0.0);
    let glow = c.add(NodeKind::Fx(EffectKind::Glow), 840.0, 0.0);
    set(&mut c, glow, &[("Strength", 0.5), ("Threshold", 0.8)]);
    let out = c.add(NodeKind::MediaOut, 1000.0, 0.0);
    for (from, to, i) in [
        (media, blur, 0), (ring, blur, 1), (blur, over, 0), (sparks, over, 1), (over, last, 0), (title, scene, 0), (torus, scene, 1), (light, scene, 2),
        (soft, scene, 3), (camera, scene, 4), (scene, render, 0), (render, last, 1), (last, glow, 0), (glow, out, 0),
    ] {
        c.connect(from, to, i).unwrap();
    }
    c
}

/// Test pictures and sounds from FFmpeg's own generators.
fn make_media(dir: &std::path::Path) {
    std::fs::create_dir_all(dir).unwrap();
    let h264 = "-c:v libx264 -pix_fmt yuv420p -c:a aac -shortest";
    let files = [
        ("Sunrise.mp4", "-f lavfi -i gradients=s=1280x720:r=24:d=12:speed=0.03 -f lavfi -i sine=330:d=12", h264),
        ("Fractal.mp4", "-f lavfi -i mandelbrot=s=1280x720:r=24 -t 10", "-c:v libx264 -pix_fmt yuv420p"),
        ("Pattern.mp4", "-f lavfi -i testsrc=s=1280x720:r=24:d=8 -f lavfi -i sine=440:beep_factor=4:d=8", h264),
        ("Music.wav", "-f lavfi -i sine=220:beep_factor=3:r=48000:d=40", "-ac 2"),
        ("Photo.png", "-f lavfi -i gradients=s=1600x900:d=1", "-frames:v 1"),
    ];
    for (name, from, to) in files {
        let path = dir.join(name);
        if path.exists() {
            continue;
        }
        let ok = yc_media::command(yc_media::Tool::Ffmpeg)
            .args(["-v", "error", "-y"])
            .args(from.split(' '))
            .args(to.split(' '))
            .arg(&path)
            .status()
            .expect("FFmpeg is needed");
        assert!(ok.success(), "{name} could not be made");
    }
}
