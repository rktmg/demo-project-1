// SPDX-License-Identifier: GPL-3.0-or-later
//! The mixer as a whole: whatever effects, buses and nested timelines do, every sound must come
//! out at its own time, the same in one go, in pieces and after a jump.
use std::f32::consts::TAU;
use std::path::PathBuf;
use std::sync::Arc;
use yc_core::edit::SourceEdit;
use yc_core::*;
use yc_media::*;
use yc_render::*;

fn dir() -> PathBuf {
    let d = std::env::temp_dir().join("yc-sound-tests");
    std::fs::create_dir_all(&d).unwrap();
    std::env::set_var("YAMAARCUT_CACHE", d.join("cache"));
    d
}

/// A sound file made of a function of the sample number.
fn sound(name: &str, seconds: f32, f: impl Fn(usize) -> [f32; 2]) -> PathBuf {
    let path = dir().join(format!("{name}.wav"));
    let n = (seconds * 48_000.0) as usize;
    let mut b = Vec::with_capacity(44 + n * 4);
    b.extend(b"RIFF");
    b.extend((36 + n as u32 * 4).to_le_bytes());
    b.extend(b"WAVEfmt ");
    b.extend(16u32.to_le_bytes());
    b.extend([1, 0, 2, 0]);
    b.extend(48_000u32.to_le_bytes());
    b.extend(192_000u32.to_le_bytes());
    b.extend([4, 0, 16, 0]);
    b.extend(b"data");
    b.extend((n as u32 * 4).to_le_bytes());
    for i in 0..n {
        f(i).iter().for_each(|v| b.extend(((v * 32767.0).round() as i16).to_le_bytes()));
    }
    let tmp = path.with_extension(format!("{:?}.tmp", std::thread::current().id()));
    std::fs::write(&tmp, b).unwrap();
    assert!(std::fs::rename(tmp, &path).is_ok() || path.exists());
    path
}

/// Something like speech: tones that come and go.
fn speech() -> PathBuf {
    sound("speech", 12.0, |i| {
        let t = i as f32 / 48_000.0;
        let on = ((t * 3.1).fract() < 0.6) as i32 as f32;
        let v = (1..9).map(|h| (t * TAU * 160.0 * h as f32).sin() / h as f32).sum::<f32>() * 0.18 * on;
        [v, v * 0.8]
    })
}

fn project(files: &[PathBuf]) -> (Project, Vec<Id>) {
    let mut p = Project::new("t");
    let ids = files.iter().map(|f| p.add_media(probe(f).unwrap())).collect();
    (p, ids)
}

/// Puts `source` frames of a sound on an audio track.
fn place(p: &mut Project, media: Id, source: (i64, i64), track: usize, at: i64) -> Id {
    let fps = p.timeline().fps;
    let clips = p.make_clips(media, Some((fps.frames_to_us(source.0), fps.frames_to_us(source.1))), 24);
    while p.timeline().audio.len() <= track {
        p.timeline_mut().add_track(TrackKind::Audio, None);
    }
    p.timeline_mut().source_edit(clips, SourceEdit::Overwrite, Some(0), Some(track), at).unwrap().0[0]
}

struct Desk(PcmStore);

impl Desk {
    fn new() -> Self {
        dir();
        Self(PcmStore::new())
    }
    fn mixer(&self, p: &Project) -> Mixer {
        let m = Mixer::new(self.0.clone());
        m.prepare(p, p.timeline()).iter().for_each(|s| s.wait());
        m
    }
    fn mix(&self, p: &Project, at: i64, n: usize) -> Vec<f32> {
        let mut out = vec![0.0; n * 2];
        self.mixer(p).mix(&Arc::new(p.clone()), p.timeline(), at, &mut out);
        out
    }
}

fn furthest(a: &[f32], b: &[f32]) -> f32 {
    assert_eq!(a.len(), b.len());
    a.iter().zip(b).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max)
}

fn level(x: &[f32]) -> f32 {
    10.0 * (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32 * 2.0).max(1e-12).log10()
}

/// A project that uses everything at once.
fn busy(stretched: bool) -> Project {
    let (mut p, m) = project(&[speech(), sound("bed", 12.0, |i| [(i as f32 * 0.02).sin() * 0.3, (i as f32 * 0.031).sin() * 0.3])]);
    let a = place(&mut p, m[0], (24, 120), 0, 0);
    let b = place(&mut p, m[0], (100, 200), 0, 96);
    let c = place(&mut p, m[1], (10, 210), 1, 10);
    let e = place(&mut p, m[0], (0, 240), 2, 20);
    let t = p.timeline_mut();
    t.set_transition(b, yc_core::edit::Edge::Start, TransitionKind::CrossFade, 20).unwrap();
    t.clip_mut(a).unwrap().audio_fx = vec![AudioFx::new(AudioFxKind::VoiceIsolation), AudioFx::new(AudioFxKind::Reverb)];
    t.clip_mut(c).unwrap().audio_fx = vec![AudioFx::with(AudioFxKind::Equalizer, &[(6, 4.0)])];
    let room = t.add_bus("Room");
    let voices = t.add_bus("Voices");
    t.buses[0].fx = vec![AudioFx::with(AudioFxKind::Reverb, &[(0, 1.0)])];
    t.buses[1].fx = vec![AudioFx::new(AudioFxKind::Compressor), AudioFx::new(AudioFxKind::Limiter)];
    t.audio[0].output = Some(voices);
    t.audio[2].output = Some(voices);
    let duck = AudioFx { key: Some(t.audio[0].id), ..AudioFx::new(AudioFxKind::Ducker) };
    t.audio[1].fx = vec![duck];
    if stretched {
        t.set_speed(&[e], 1.4, false, false).unwrap();
        t.clip_mut(b).unwrap().params.set(ParamId::Pitch, 0, 3.0);
        t.audio[2].fx = vec![AudioFx::new(AudioFxKind::PitchShift)];
        // The echoes of a room move a little, so they are never twice the same.
        t.audio[0].sends = vec![BusSend { bus: room, db: -9.0, pre: false }];
    }
    t.master_fx = vec![AudioFx::new(AudioFxKind::Limiter)];
    p
}

#[test]
fn one_go_pieces_and_a_jump_sound_the_same() {
    let d = Desk::new();
    for stretched in [false, true] {
        let p = busy(stretched);
        let whole = d.mix(&p, 0, 400_000);
        assert!(whole.iter().all(|v| v.is_finite()) && level(&whole) > -20.0);
        let q = Arc::new(p.clone());
        let mut m = d.mixer(&p);
        let (mut parts, mut at) = (vec![0.0; whole.len()], 0);
        for n in [1000, 24, 4096, 333, 9000].into_iter().cycle() {
            let n = n.min(400_000 - at);
            m.mix(&q, q.timeline(), at as i64, &mut parts[at * 2..(at + n) * 2]);
            at += n;
            if at == 400_000 {
                break;
            }
        }
        assert!(furthest(&whole, &parts) < 0.02, "{}", furthest(&whole, &parts));
        // Starting in the middle: only what a compressor or an echo remembers may differ a little.
        let mut late = vec![0.0; 40_000 * 2];
        m.mix(&q, q.timeline(), 300_000, &mut late);
        let there = &whole[300_000 * 2..340_000 * 2];
        let off = late.iter().zip(there).map(|(a, b)| a - b).collect::<Vec<_>>();
        if stretched {
            // The pieces are laid differently, so only the loudness can be compared.
            assert!((level(&late) - level(there)).abs() < 1.0, "{} and {}", level(&late), level(there));
        } else {
            assert!(level(&off) < level(there) - 30.0, "{} under {}", level(&off), level(there));
        }
    }
}

#[test]
fn every_way_keeps_its_time() {
    let d = Desk::new();
    // A click at one second.
    let click = sound("click", 4.0, |i| if i == 48_000 { [0.5, 0.5] } else { [0.0, 0.0] });
    let (mut p, m) = project(&[click]);
    let a = place(&mut p, m[0], (0, 72), 0, 0);
    place(&mut p, m[0], (0, 72), 1, 0);
    let t = p.timeline_mut();
    let slow = t.add_bus("Slow");
    let quick = t.add_bus("Quick");
    t.buses[0].fx = vec![AudioFx::with(AudioFxKind::NoiseReduction, &[(0, 0.0)])];
    t.buses[1].fx = vec![AudioFx::new(AudioFxKind::Limiter)];
    t.audio[0].output = Some(slow);
    t.audio[1].sends = vec![BusSend { bus: quick, db: 0.0, pre: true }];
    t.audio[1].fx = vec![AudioFx::new(AudioFxKind::Limiter)];
    t.clip_mut(a).unwrap().audio_fx = vec![AudioFx::with(AudioFxKind::NoiseReduction, &[(0, 0.0)])];
    t.master_fx = vec![AudioFx::with(AudioFxKind::NoiseReduction, &[(0, 0.0)])];
    // Three ways to the main mix with delays of 4096, 240 and 480 samples, the same click.
    let o = d.mix(&p, 47_000, 2000);
    let peak = (0..2000).max_by(|a, b| o[a * 2].abs().total_cmp(&o[b * 2].abs())).unwrap();
    assert_eq!(peak, 1000);
    assert!((o[2000] - 1.5).abs() < 0.02, "{}", o[2000]);
    assert!(o.iter().enumerate().filter(|(i, _)| i.abs_diff(2000) > 200).all(|(_, v)| v.abs() < 0.02));
}

#[test]
fn solo_mute_and_sends_follow_the_desk() {
    let d = Desk::new();
    let dc = sound("dc", 4.0, |_| [0.2, 0.2]);
    let (mut p, m) = project(&[dc]);
    (0..3).for_each(|i| {
        place(&mut p, m[0], (0, 90), i, 0);
    });
    let t = p.timeline_mut();
    let (x, y) = (t.add_bus("X"), t.add_bus("Y"));
    t.audio[0].output = Some(x);
    t.audio[1].sends = vec![BusSend { bus: y, db: 0.0, pre: false }];
    let near = |p: &Project, want: f32| {
        let o = d.mix(p, 60_000, 10);
        assert!((o[0] - want).abs() < 0.001, "{} instead of {want}", o[0]);
    };
    near(&p, 0.8);
    let with = |f: &dyn Fn(&mut Timeline)| {
        let mut q = p.clone();
        f(q.timeline_mut());
        q
    };
    near(&with(&|t| t.audio[1].muted = true), 0.4);
    near(&with(&|t| t.audio[1].solo = true), 0.4);
    near(&with(&|t| t.buses[0].solo = true), 0.2);
    near(&with(&|t| t.buses[1].solo = true), 0.2);
    near(&with(&|t| t.buses[0].muted = true), 0.6);
    near(&with(&|t| t.audio[1].gain_db = -96.0), 0.4);
    near(&with(&|t| (t.audio[1].gain_db, t.audio[1].sends[0].pre) = (-96.0, true)), 0.6);
    near(&with(&|t| t.remove_bus(x)), 0.8);
    near(&with(&|t| t.remove_bus(y)), 0.6);
    // A fader that moves by itself: 0 dB at frame 0, -12 dB at frame 60, half way at 30.
    let auto = with(&|t| {
        let mut a = Anim::new(0.0);
        a.set_key(0, 0.0);
        a.set_key(60, -12.0);
        t.master_automation.insert(Auto::Volume, a);
    });
    let at = |f: i64| d.mix(&auto, auto.timeline().fps.frames_to_samples(f), 4)[0];
    assert!((at(30) / 0.8 - 0.501).abs() < 0.003 && (at(75) / 0.8 - 0.251).abs() < 0.003);
}

#[test]
fn a_ducker_hears_the_other_track() {
    let d = Desk::new();
    let (mut p, m) = project(&[
        sound("voice", 6.0, |i| if (96_000..192_000).contains(&i) { [(i as f32 * 0.05).sin() * 0.5; 2] } else { [0.0; 2] }),
        sound("dc", 4.0, |_| [0.2, 0.2]),
        sound("low", 6.0, |i| [(i as f32 * 0.01).sin() * 0.4; 2]),
    ]);
    place(&mut p, m[0], (0, 140), 0, 0);
    place(&mut p, m[2], (0, 140), 1, 0);
    let t = p.timeline_mut();
    let key = Some(t.audio[0].id);
    t.audio[0].gain_db = -96.0;
    t.audio[1].fx = vec![AudioFx { key, ..AudioFx::with(AudioFxKind::Ducker, &[(1, 12.0), (4, 200.0)]) }];
    let part = |s: f32| level(&d.mix(&p, (s * 48_000.0) as i64, 9600));
    let (before, during, after) = (part(1.0), part(3.0), part(5.5));
    assert!((before - during - 12.0).abs() < 0.3 && (before - after).abs() < 0.3, "{before} {during} {after}");
    let mut meters = d.mixer(&p);
    let l = meters.mix(&Arc::new(p.clone()), p.timeline(), 144_000, &mut [0.0; 2048]);
    assert!(l.down.iter().any(|r| r.0 == p.timeline().audio[1].id && (r.2 - 12.0).abs() < 0.3), "{:?}", l.down);
}

#[test]
fn nested_sound_is_the_same_sound() {
    let d = Desk::new();
    let (mut p, m) = project(&[speech()]);
    let a = place(&mut p, m[0], (24, 100), 0, 10);
    let b = place(&mut p, m[0], (10, 60), 1, 40);
    p.timeline_mut().clip_mut(a).unwrap().audio_fx = vec![AudioFx::new(AudioFxKind::Compressor)];
    p.timeline_mut().audio[1].fx = vec![AudioFx::new(AudioFxKind::Limiter)];
    let flat = d.mix(&p, 0, 240_000);
    let new = p.make_compound(&[a, b]).unwrap();
    let nested = d.mix(&p, 0, 240_000);
    assert!(furthest(&flat, &nested) < 0.01, "{}", furthest(&flat, &nested));
    // The pitch stays when it plays faster, and backwards twice is forwards.
    p.timeline_mut().set_speed(&new, 2.0, false, false).unwrap();
    let fast = d.mix(&p, 0, 120_000);
    assert!((level(&fast[60_000..120_000]) - level(&flat[60_000..240_000])).abs() < 2.0);
    p.timeline_mut().set_speed(&new, 1.0, true, false).unwrap();
    let back = d.mix(&p, 0, 240_000);
    let c = p.timeline().clip(*new.last().unwrap()).unwrap();
    let (s, e) = (p.timeline().fps.frames_to_samples(c.start) as usize, p.timeline().fps.frames_to_samples(c.end()) as usize);
    let turned: Vec<f32> = (s..e).rev().flat_map(|i| [flat[i * 2], flat[i * 2 + 1]]).collect();
    assert!(level(&turned.iter().zip(&back[s * 2..e * 2]).map(|(a, b)| a - b).collect::<Vec<_>>()) < level(&turned) - 20.0);
}

#[test]
fn speed_keeps_the_pitch_unless_it_is_a_tape() {
    let d = Desk::new();
    let (mut p, m) = project(&[sound("a440", 8.0, |i| [(i as f32 * 440.0 * TAU / 48_000.0).sin() * 0.5; 2])]);
    let a = place(&mut p, m[0], (0, 160), 0, 0);
    let pitch = |p: &Project| {
        let o = d.mix(p, 24_000, 48_000);
        let up = o.chunks_exact(2).map(|s| s[0]).collect::<Vec<_>>().windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count();
        up as i32
    };
    for (speed, back) in [(2.0, false), (0.6, false), (1.5, true)] {
        p.timeline_mut().set_speed(&[a], speed, back, false).unwrap();
        assert!((pitch(&p) - 440).abs() <= 3, "{} at {speed}", pitch(&p));
        p.timeline_mut().clip_mut(a).unwrap().tape = true;
        assert!((pitch(&p) - (440.0 * speed) as i32).abs() <= 3, "tape: {} at {speed}", pitch(&p));
        p.timeline_mut().clip_mut(a).unwrap().tape = false;
    }
    p.timeline_mut().set_speed(&[a], 1.0, false, false).unwrap();
    p.timeline_mut().clip_mut(a).unwrap().params.set(ParamId::Pitch, 0, 12.0);
    assert!((pitch(&p) - 880).abs() <= 4, "{}", pitch(&p));
}

#[test]
fn exports_reach_the_wanted_loudness() {
    let d = Desk::new();
    let (mut p, m) = project(&[speech()]);
    place(&mut p, m[0], (0, 240), 0, 0);
    p.timeline_mut().master_db = -14.0;
    for want in [-14.0, -23.0] {
        let out = dir().join(format!("loud{want}.wav"));
        let mut s = ExportSettings::new(out.clone(), Format::Wav, (320, 180), (0, 240));
        s.loudness = Some(want);
        let r = export(&p, 0, &s, &d.0, &Arc::new(Engine::processor()), &std::sync::atomic::AtomicBool::new(false), |_| ()).unwrap();
        assert!((r.loudness - want).abs() < 0.3 && r.peak <= -0.9, "{r:?}");
        // The meter of ffmpeg, made by others, must agree.
        let log = command(Tool::Ffmpeg).args(["-nostats", "-i"]).arg(&out).args(["-af", "ebur128=peak=true", "-f", "null", "-"]).output().unwrap().stderr;
        let log = String::from_utf8_lossy(&log).into_owned();
        let last = log.rfind("Integrated loudness").unwrap();
        let number = |name: &str| log[last..].split(name).nth(1).unwrap().split_whitespace().next().unwrap().parse::<f64>().unwrap();
        assert!((number("I:") - want).abs() < 0.4, "{}", number("I:"));
        assert!(number("Peak:") <= -0.8 && (number("Peak:") - r.peak).abs() < 0.3, "{} and {r:?}", number("Peak:"));
        assert_eq!(probe(&out).unwrap().duration_us, 10_000_000);
    }
}
