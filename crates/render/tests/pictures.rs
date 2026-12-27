// SPDX-License-Identifier: GPL-3.0-or-later
//! From media file through the timeline into an exported file and back: the right frame, the
//! right colour and the right sample must come out.
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use yc_core::edit::SourceEdit;
use yc_core::*;
use yc_media::*;
use yc_render::*;

fn dir() -> PathBuf {
    let d = std::env::temp_dir().join("yc-render-tests");
    std::fs::create_dir_all(&d).unwrap();
    std::env::set_var("YAMAARCUT_CACHE", d.join("cache"));
    d
}

fn make(name: &str, args: &[&str]) -> PathBuf {
    let p = dir().join(name);
    let tmp = dir().join(format!("{}-{:?}-{name}", std::process::id(), std::thread::current().id()));
    if !p.exists() {
        let out = command(Tool::Ffmpeg).args(["-v", "error", "-y"]).args(args).arg(&tmp).output().unwrap();
        assert!(out.status.success(), "{}", last_lines(&out.stderr, 5));
        assert!(std::fs::rename(tmp, &p).is_ok() || p.exists());
    }
    p
}

/// The processor, or with `YAMAARCUT_GPU=any` a graphics card, real or not.
fn engine() -> Arc<Engine> {
    static ENGINE: std::sync::OnceLock<Arc<Engine>> = std::sync::OnceLock::new();
    ENGINE.get_or_init(|| Arc::new(if std::env::var("YAMAARCUT_GPU").is_ok() { Engine::best(false) } else { Engine::processor() })).clone()
}

fn renderer() -> Renderer {
    Renderer::new(32 << 20, engine())
}

const V1: TrackRef = TrackRef { kind: TrackKind::Video, index: 0 };

/// 24 fps, 160 frames; the picture tells its number, a 1 kHz tone sounds.
fn counter() -> PathBuf {
    let g = "geq=lum='if(lt(X,W/2),20+13*mod(N,16),20+13*mod(floor(N/16),16))':cb=128:cr=128";
    let src = format!("nullsrc=s=320x180:r=24:d=6.6666,{g}");
    make(
        "counter.mp4",
        &[
            "-f", "lavfi", "-i", &src, "-f", "lavfi", "-i", "sine=1000:r=48000:d=6.6666", "-c:v",
            "libx264", "-g", "90", "-crf", "8", "-pix_fmt", "yuv420p", "-c:a", "aac",
        ],
    )
}

/// A decoded frame as 8-bit values.
fn eight(f: &Frame) -> Vec<u8> {
    if f.deep { f.data.chunks_exact(2).map(|b| b[1]).collect() } else { f.data.clone() }
}

fn number(img: &[u8], w: usize, h: usize) -> i64 {
    let v = |x: usize| {
        let p = img[(h / 2 * w + x) * 4 + 1] as f64;
        ((p * 219.0 / 255.0 - 4.0) / 13.0).round() as i64
    };
    v(w / 4) + 16 * v(w * 3 / 4)
}

fn project(file: &Path) -> (Project, Id) {
    let mut p = Project::new("t");
    let t = p.timeline_mut();
    (t.width, t.height) = (320, 180);
    let id = p.add_media(probe(file).unwrap());
    (p, id)
}

fn place(p: &mut Project, media: Id, source: (i64, i64), at: i64) -> Vec<Id> {
    let fps = p.timeline().fps;
    let r = (fps.frames_to_us(source.0), fps.frames_to_us(source.1));
    let clips = p.make_clips(media, Some(r), 24);
    p.timeline_mut().source_edit(clips, SourceEdit::Overwrite, Some(0), Some(0), at).unwrap().0
}

fn run(p: &Project, name: &str, format: Format) -> PathBuf {
    let t = p.timeline();
    let path = dir().join(name);
    let s = ExportSettings::new(path.clone(), format, (t.width, t.height), (0, t.duration()));
    let mut steps = 0;
    export(p, 0, &s, &PcmStore::new(), &engine(), &AtomicBool::new(false), |_| steps += 1).unwrap();
    assert!(steps > 0);
    path
}

#[test]
fn exported_cuts_speeds_and_reverse_show_the_right_frames() {
    let (mut p, m) = project(&counter());
    place(&mut p, m, (10, 40), 0);
    place(&mut p, m, (100, 130), 30);
    let fast = place(&mut p, m, (20, 60), 60);
    p.timeline_mut().set_speed(&fast, 2.0, false, false).unwrap();
    let back = place(&mut p, m, (50, 70), 80);
    p.timeline_mut().set_speed(&back, 1.0, true, false).unwrap();
    p.timeline().check().unwrap();
    let mut want: Vec<i64> = (10..40).chain(100..130).collect();
    want.extend((0..20).map(|i| 20 + 2 * i));
    want.extend((50..70).rev());
    // Straight from the renderer.
    let mut r = renderer();
    let shown: Vec<i64> = (0..100)
        .map(|f| number(&r.render(&p, p.timeline(), f, 320, 180).data, 320, 180))
        .collect();
    assert_eq!(shown, want);
    // And from the exported files.
    for (name, format) in [("a.mp4", Format::H264), ("b.mov", Format::ProResHq), ("c.mp4", Format::H265)] {
        let item = probe(&run(&p, name, format)).unwrap();
        assert_eq!((item.fps, item.has_audio), (Rational::new(24, 1), true));
        let mut pool = FramePool::new(1, 1 << 20);
        let got: Vec<i64> = (0..100)
            .map(|f| number(&eight(&pool.get(&item, item.fps.frames_to_us(f), 320, 180).unwrap()), 320, 180))
            .collect();
        assert_eq!(got, want, "{name}");
        assert!((item.duration_us - 100_000_000 / 24).abs() < 60_000, "{}", item.duration_us);
    }
}

#[test]
fn colours_survive_the_export() {
    let mut p = Project::new("t");
    let t = p.timeline_mut();
    (t.width, t.height) = (128, 72);
    let colors = [[255, 0, 0], [0, 255, 0], [0, 0, 255], [200, 150, 120], [16, 16, 16], [255, 255, 255]];
    let clips = colors.iter().enumerate().map(|(i, c)| (V1, Clip::new(ClipKind::Solid(*c), "c", i as i64 * 5, 5)));
    t.overwrite(clips.collect()).unwrap();
    for (name, format) in [("col.mp4", Format::H264), ("col.mov", Format::ProResHq), ("col-d.mov", Format::DnxHrHq)] {
        if format == Format::DnxHrHq {
            // DNxHR needs a larger picture.
            let t = p.timeline_mut();
            (t.width, t.height) = (640, 360);
        }
        let item = probe(&run(&p, name, format)).unwrap();
        let mut pool = FramePool::new(1, 1 << 20);
        for (i, c) in colors.iter().enumerate() {
            let f = pool.get(&item, item.fps.frames_to_us(i as i64 * 5 + 2), 64, 36).unwrap();
            let got = &eight(&f)[(18 * 64 + 32) * 4..][..3];
            for k in 0..3 {
                assert!((got[k] as i32 - c[k] as i32).abs() <= 4, "{name}: {got:?} for {c:?}");
            }
        }
    }
}

#[test]
fn dissolves_titles_and_grades() {
    let mut p = Project::new("t");
    let t = p.timeline_mut();
    (t.width, t.height) = (320, 180);
    let ids = t
        .overwrite(vec![
            (V1, Clip::new(ClipKind::Solid([200, 0, 0]), "a", 0, 40)),
            (V1, Clip::new(ClipKind::Solid([0, 0, 200]), "b", 40, 40)),
        ])
        .unwrap();
    t.set_transition(ids[1], Edge::Start, TransitionKind::CrossDissolve, 20).unwrap();
    let mut r = renderer();
    let mut at = |p: &Project, f: i64| r.render(p, p.timeline(), f, 320, 180).pixel(160, 5);
    assert_eq!(at(&p, 29), [200, 0, 0, 255]);
    assert_eq!(at(&p, 50), [0, 0, 200, 255]);
    let mid = at(&p, 40);
    assert!((mid[0] as i32 - 95).abs() < 3 && (mid[2] as i32 - 105).abs() < 3, "{mid:?}");
    for kind in TransitionKind::VIDEO {
        p.timeline_mut().clip_mut(ids[1]).unwrap().transition_in = Some(Transition::new(*kind, 20));
        (29..51).for_each(|f| assert_eq!(at(&p, f)[3], 255, "{kind:?}"));
    }
    // Reversed, a wipe to the right runs to the left.
    let mut wipe = Transition::new(TransitionKind::WipeRight, 20);
    wipe.reverse = true;
    p.timeline_mut().clip_mut(ids[1]).unwrap().transition_in = Some(wipe);
    let img = renderer().render(&p, p.timeline(), 34, 320, 180);
    assert!(img.pixel(300, 90)[2] == 200 && img.pixel(20, 90)[0] == 200);
    // A Nepali title draws something in the middle and nothing in the corners.
    let title = Title { text: "नमस्ते".into(), size: 60.0, ..Title::default() };
    let v2 = TrackRef::video(1);
    p.timeline_mut().overwrite(vec![(v2, Clip::new(ClipKind::Title(title), "t", 0, 20))]).unwrap();
    let img = r.render(&p, p.timeline(), 5, 320, 180);
    let white = (0..320 * 180).filter(|i| img.data[i * 4 + 1] > 200).count();
    assert!(white > 300, "{white}");
    assert_eq!(img.pixel(2, 2), [200, 0, 0, 255]);
    // Half opacity and a grade on an adjustment clip above.
    let mut adj = Clip::new(ClipKind::Adjustment, "adj", 0, 20);
    adj.grade.node_mut(0).params.set(ParamId::Saturation, 0, 0.0);
    p.timeline_mut().overwrite(vec![(v2, adj)]).unwrap();
    let g = r.render(&p, p.timeline(), 5, 320, 180).pixel(9, 9);
    assert!(g[0] == g[1] && g[1] == g[2] && g[0] > 30, "{g:?}");
}

#[test]
fn compound_and_multicam_clips_show_their_insides() {
    let mut p = Project::new("t");
    let t = p.timeline_mut();
    (t.width, t.height) = (320, 180);
    let mut small = Clip::new(ClipKind::Solid([0, 200, 0]), "small", 10, 30);
    small.params.set(ParamId::ZoomX, 0, 0.5);
    small.params.set(ParamId::ZoomY, 0, 0.5);
    let ids = t
        .overwrite(vec![(V1, Clip::new(ClipKind::Solid([200, 0, 0]), "a", 10, 30)), (TrackRef::video(1), small)])
        .unwrap();
    let mut r = renderer();
    let plain = r.render(&p, p.timeline(), 20, 320, 180);
    let id = p.make_compound(&ids).unwrap()[0];
    let nested = r.render(&p, p.timeline(), 20, 320, 180);
    assert_eq!(plain, nested, "the same picture as before");
    // Zoomed out, the inside keeps its alpha: the frame around it is black.
    let c = p.timeline_mut().clip_mut(id).unwrap();
    c.params.set(ParamId::ZoomX, 0, 0.25);
    c.params.set(ParamId::ZoomY, 0, 0.25);
    let img = r.render(&p, p.timeline(), 20, 320, 180);
    assert_eq!((img.pixel(5, 5), img.pixel(160, 90)), ([0, 0, 0, 255], [0, 200, 0, 255]));
    assert_eq!(img.pixel(125, 72), [200, 0, 0, 255]);
}

#[test]
fn captions_blanking_and_timeline_grade_come_last() {
    let mut p = Project::new("t");
    let t = p.timeline_mut();
    (t.width, t.height) = (640, 360);
    t.overwrite(vec![(V1, Clip::new(ClipKind::Solid([90, 90, 90]), "a", 0, 50))]).unwrap();
    let mut r = renderer();
    t.add_captions(&subtitles::parse("1\n00:00:00,000 --> 00:00:01,000\nनमस्ते\n"), 0).unwrap();
    let white = |i: &Picture| (0..640 * 360).filter(|k| i.data[k * 4] > 230).count();
    let img = r.render(&p, p.timeline(), 10, 640, 360);
    assert!(white(&img) > 100 && img.pixel(5, 5) == [90, 90, 90, 255], "{}", white(&img));
    assert_eq!(white(&r.render(&p, p.timeline(), 40, 640, 360)), 0);
    // A grade over everything does not touch the subtitles.
    p.timeline_mut().grade.node_mut(0).params.set(ParamId::GainY, 0, 0.0);
    p.timeline_mut().blanking = 2.39;
    let img = r.render(&p, p.timeline(), 10, 640, 360);
    assert!(white(&img) > 100 && img.pixel(5, 180) == [0, 0, 0, 255]);
    assert_eq!(img.pixel(320, 5), [0, 0, 0, 255]);
}

#[test]
fn every_format_makes_a_file_that_opens() {
    let mut p = Project::new("t");
    let t = p.timeline_mut();
    (t.width, t.height) = (640, 360);
    let mut c = Clip::new(ClipKind::Solid([200, 150, 120]), "a", 0, 12);
    c.params.set(ParamId::CropL, 0, 50.0);
    t.overwrite(vec![(V1, c)]).unwrap();
    t.add_captions(&subtitles::parse("1\n00:00:00,000 --> 00:00:00,400\nHello\n"), 0).unwrap();
    for f in Format::ALL.iter().filter(|f| f.is_available()) {
        let path = dir().join(format!("all-{}{}{}", f.name(), if f.is_sequence() { "" } else { "." }, if f.is_sequence() { "" } else { f.extension() }));
        let mut s = ExportSettings::new(path.clone(), *f, (640, 360), (0, 12));
        s.subtitles = Subtitles::Track;
        export(&p, 0, &s, &PcmStore::new(), &engine(), &AtomicBool::new(false), |_| ()).unwrap_or_else(|e| panic!("{f:?}: {e}"));
        let shown = if f.is_sequence() {
            let mut files: Vec<_> = std::fs::read_dir(&path).unwrap().flatten().map(|f| f.path()).collect();
            files.sort();
            assert_eq!(files.len(), 12, "{f:?}");
            files.remove(0)
        } else {
            path
        };
        let item = probe(&shown).unwrap_or_else(|e| panic!("{f:?}: {e}"));
        assert_eq!((item.has_audio, item.kind != MediaKind::Audio), (f.has_sound(), f.has_picture()), "{f:?}");
        if !f.has_picture() {
            continue;
        }
        assert_eq!((item.width, item.height), (640, 360), "{f:?}");
        assert_eq!(item.depth > 8, f.is_deep(), "{f:?}");
        let mut pool = FramePool::new(1, 1 << 20);
        let d = eight(&pool.get(&item, 0, 640, 360).unwrap());
        let at = |x: usize| [0, 1, 2, 3].map(|c| d[(100 * 640 + x) * 4 + c] as i32);
        let (left, right) = (at(100), at(500));
        assert!((0..3).all(|c| (right[c] - [200, 150, 120][c]).abs() <= 5), "{f:?}: {right:?}");
        assert!(left[3] == if f.has_alpha() { 0 } else { 255 }, "{f:?}: {left:?}");
    }
}

#[test]
fn deep_colour_survives_a_grade() {
    // A dark ramp stretched four times shows more steps than 8 bits would have.
    let ramp = "geq=r='X*64':g='X*64':b='X*64'";
    let src = make(
        "ramp10.mkv",
        &["-f", "lavfi", "-i", &format!("nullsrc=s=256x144:r=24:d=1,format=gbrp16le,{ramp}"), "-c:v", "ffv1", "-pix_fmt", "gbrp10le"],
    );
    let (mut p, m) = project(&src);
    let t = p.timeline_mut();
    (t.width, t.height) = (256, 144);
    let id = place(&mut p, m, (0, 10), 0)[0];
    p.timeline_mut().clip_mut(id).unwrap().grade.node_mut(0).params.set(ParamId::GainY, 0, 4.0);
    let out = run(&p, "ramp-out.mov", Format::ProResHq);
    let item = probe(&out).unwrap();
    let mut pool = FramePool::new(1, 1 << 20);
    let f = pool.get(&item, 0, 256, 144).unwrap();
    assert!(f.deep);
    let row: std::collections::BTreeSet<u16> =
        (0..256).map(|x| u16::from_le_bytes([f.data[(72 * 256 + x) * 8 + 2], f.data[(72 * 256 + x) * 8 + 3]]) >> 6).collect();
    assert!(row.len() > 180, "{} steps", row.len());
}

#[test]
fn sound_mixes_exactly() {
    // Left 0.5, right 0.25, constant: gains can be read off directly.
    let wav = make("dc.wav", &["-f", "lavfi", "-i", "aevalsrc=0.5|0.25:s=48000:d=10", "-c:a", "pcm_s16le"]);
    let (mut p, m) = project(&wav);
    let a = place(&mut p, m, (24, 72), 0)[0];
    let b = place(&mut p, m, (24, 72), 48)[0];
    let store = PcmStore::new();
    Mixer::new(store.clone()).prepare(&p, p.timeline()).iter().for_each(|s| s.wait());
    let mix = |p: &Project, at: i64, n: usize| {
        let mut out = vec![0.0; n * 2];
        let p = Arc::new(p.clone());
        let l = Mixer::new(store.clone()).mix(&p, p.timeline(), at, &mut out);
        (out, l)
    };
    let near = |a: f32, b: f32| (a - b).abs() < 0.002;
    // Plain: starts and ends on the sample, nothing at the cut.
    let end = 96 * 2000;
    let (o, _) = mix(&p, end - 100, 200);
    assert!(near(o[198], 0.5) && near(o[199], 0.25) && o[200] == 0.0);
    let (o, l) = mix(&p, 48 * 2000 - 500, 1000);
    assert!(o.chunks(2).all(|s| near(s[0], 0.5)) && near(l.master[0], 0.5) && near(l.tracks[0][1], 0.25));
    // Blocks of any size give the same sound.
    let (whole, _) = mix(&p, 0, 4096);
    let parts: Vec<f32> = [0, 1000, 1001, 3000].windows(2).flat_map(|w| mix(&p, w[0], (w[1] - w[0]) as usize).0).collect();
    assert!(whole.iter().zip(&parts).all(|(a, b)| near(*a, *b)));
    // Volume, pan, mute, solo, master.
    let mut q = p.clone();
    q.timeline_mut().clip_mut(a).unwrap().params.set(ParamId::Volume, 0, -6.0206);
    q.timeline_mut().audio[0].pan = 1.0;
    let (o, _) = mix(&q, 10_000, 10);
    assert!(near(o[0], 0.0) && near(o[1], 0.125));
    q.timeline_mut().audio[1].solo = true;
    assert!(mix(&q, 10_000, 10).0.iter().all(|v| *v == 0.0));
    // An equal-power crossfade of the same sound swells to 1.414 in the middle.
    p.timeline_mut().set_transition(b, Edge::Start, TransitionKind::CrossFade, 24).unwrap();
    assert!(near(mix(&p, 48 * 2000, 2).0[1], 0.25 * 2f32.sqrt()));
    assert!(near(mix(&p, 34 * 2000, 2).0[0], 0.5) && near(mix(&p, 62 * 2000, 2).0[0], 0.5));
    // Double speed keeps the level.
    p.timeline_mut().set_speed(&[b], 2.0, false, false).unwrap();
    assert!(near(mix(&p, 66 * 2000, 2).0[0], 0.5));
}

#[test]
fn picture_and_sound_stay_together() {
    // White flash and click at 2.0 s in a black, silent file.
    let f = make(
        "sync.mov",
        &[
            "-f", "lavfi", "-i", "color=black:s=160x90:r=24:d=4,drawbox=c=white:t=fill:enable='eq(n,48)'",
            "-f", "lavfi", "-i", "aevalsrc='if(eq(n,96000),0.9,0)':s=48000:d=4", "-c:v", "prores_ks", "-c:a", "pcm_s16le",
        ],
    );
    let (mut p, m) = project(&f);
    place(&mut p, m, (40, 60), 100);
    let out = probe(&run(&p, "sync-out.mov", Format::ProResHq)).unwrap();
    let mut pool = FramePool::new(1, 1 << 20);
    let bright: Vec<i64> = (0..120)
        .filter(|i| eight(&pool.get(&out, out.fps.frames_to_us(*i), 160, 90).unwrap())[4 * 8000] > 128)
        .collect();
    assert_eq!(bright, [108]);
    let pcm = PcmStore::new().open(&out);
    pcm.wait();
    let mut s = vec![0.0; 240_000 * 2];
    pcm.read(0, &mut s);
    let click: Vec<usize> = (0..240_000).filter(|i| s[i * 2] > 0.4).collect();
    assert_eq!(click, [108 * 2000]);
}

#[test]
fn a_cancelled_or_refused_export_leaves_files_alone() {
    let src = counter();
    let (mut p, m) = project(&src);
    place(&mut p, m, (0, 100), 0);
    let path = dir().join("keep.mp4");
    std::fs::write(&path, "old").unwrap();
    let mut s = ExportSettings::new(path.clone(), Format::H264, (320, 180), (0, 100));
    let cancel = AtomicBool::new(false);
    let r = export(&p, 0, &s, &PcmStore::new(), &engine(), &cancel, |x| {
        if x.done == 5 {
            cancel.store(true, std::sync::atomic::Ordering::Relaxed)
        }
    });
    assert_eq!(r, Err(ExportError::Cancelled));
    assert_eq!(std::fs::read(&path).unwrap(), b"old");
    let left = std::fs::read_dir(dir()).unwrap().flatten().filter(|f| f.file_name().to_string_lossy().starts_with(".keep."));
    assert_eq!(left.count(), 0);
    s.path = src.clone();
    let r = export(&p, 0, &s, &PcmStore::new(), &engine(), &AtomicBool::new(false), |_| ());
    assert!(matches!(r, Err(ExportError::Failed(e)) if e.contains("source file")));
}
