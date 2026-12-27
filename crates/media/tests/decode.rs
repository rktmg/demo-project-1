// SPDX-License-Identifier: GPL-3.0-or-later
//! Runs against real files made with ffmpeg, so a wrong frame or a shifted sound shows.
use std::path::{Path, PathBuf};
use yc_core::{MediaItem, MediaKind, Rational};
use yc_media::*;

fn dir() -> PathBuf {
    let d = std::env::temp_dir().join("yc-media-tests");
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

/// A picture whose left half counts frames in the low 4 bits and whose right half counts in
/// the next 4, as grey steps far enough apart to survive compression.
const COUNTER: &str = "geq=lum='if(lt(X,W/2),20+13*mod(N,16),20+13*mod(floor(N/16),16))':cb=128:cr=128";

fn counter(name: &str, rate: &str, codec: &[&str]) -> PathBuf {
    let src = format!("nullsrc=s=320x180:r={rate}:d=6,{COUNTER}");
    let mut a = vec!["-f", "lavfi", "-i", &src];
    a.extend(codec);
    make(name, &a)
}

fn number(f: &Frame) -> i64 {
    let y = f.h / 2;
    let v = |x: usize| {
        let i = (y * f.w + x) * 4 + 1;
        let p = if f.deep { f.data[i * 2 + 1] } else { f.data[i] } as f64;
        // Video levels were expanded to full range.
        ((p * 219.0 / 255.0 + 16.0 - 20.0) / 13.0).round() as i64
    };
    v(f.w / 4) + 16 * v(f.w * 3 / 4)
}

fn check_exact(path: &Path, rate: Rational) {
    let item = probe(path).unwrap();
    assert_eq!((item.kind, item.fps, item.width), (MediaKind::Video, rate, 320));
    let mut pool = FramePool::new(3, 8 << 20);
    let at = |pool: &mut FramePool, i: i64| {
        let f = pool.get(&item, rate.frames_to_us(i), 160, 90).unwrap_or_else(|| panic!("frame {i}"));
        assert_eq!(number(&f), i, "{path:?} at {rate:?}");
    };
    // In order, jumping about, backwards, and in the middle of nowhere.
    (0..30).for_each(|i| at(&mut pool, i));
    [77, 12, 131, 130, 129, 128, 60, 61, 100, 5, 141].into_iter().for_each(|i| at(&mut pool, i));
    (80..110).rev().for_each(|i| at(&mut pool, i));
    // Far past the end the last picture stays.
    let count = (6.0 * rate.as_f64()).round() as i64;
    let f = pool.get(&item, 60_000_000, 160, 90).unwrap();
    assert!((number(&f) - (count - 1) % 256).abs() <= 1, "{} of {count}", number(&f));
}

#[test]
fn every_frame_is_the_one_asked_for() {
    // Long GOP with B-frames is the hard case.
    let x264 = ["-c:v", "libx264", "-g", "120", "-bf", "3", "-crf", "12", "-pix_fmt", "yuv420p"];
    check_exact(&counter("c24.mp4", "24", &x264), Rational::new(24, 1));
    check_exact(&counter("c2997.mp4", "30000/1001", &x264), Rational::new(30000, 1001));
    check_exact(&counter("c25.mkv", "25", &x264), Rational::new(25, 1));
    let prores = ["-c:v", "prores_ks", "-profile:v", "0"];
    check_exact(&counter("c23976.mov", "24000/1001", &prores), Rational::new(24000, 1001));
}

#[test]
fn deep_colour_and_proxies() {
    let ten = ["-c:v", "prores_ks", "-profile:v", "3", "-pix_fmt", "yuv422p10le"];
    let p = counter("c10bit.mov", "25", &ten);
    let mut item = probe(&p).unwrap();
    assert_eq!(item.depth, 10);
    let mut pool = FramePool::new(2, 8 << 20);
    let f = pool.get(&item, 0, 160, 90).unwrap();
    assert!(f.deep && f.data.len() == 160 * 90 * 8);
    // A proxy shows the same frames at the same times.
    let target = proxy_file(&dir().join("proxies"), &item, 90);
    let mut last = 0.0;
    make_proxy(&item, &target, 90, &std::sync::atomic::AtomicBool::new(false), |x| last = x).unwrap();
    assert!(last > 0.5);
    item.proxy = Some(target);
    item.depth = 8;
    let mut pool = FramePool::new(2, 8 << 20);
    for i in [0, 1, 40, 41, 12, 149, 77] {
        let f = pool.get(&item, item.fps.frames_to_us(i), 160, 90).unwrap();
        assert_eq!(number(&f), i);
    }
}

#[test]
fn finds_cuts_and_lines_up_sound() {
    let cut = make(
        "cuts.mp4",
        &[
            "-f", "lavfi", "-i", "color=red:s=160x90:r=25:d=2", "-f", "lavfi", "-i", "testsrc2=s=160x90:r=25:d=2", "-f",
            "lavfi", "-i", "color=blue:s=160x90:r=25:d=2", "-filter_complex", "[0][1][2]concat=n=3", "-pix_fmt", "yuv420p",
        ],
    );
    let item = probe(&cut).unwrap();
    assert_eq!(scene_cuts(&item, 0, 6_000_000, 0.3).unwrap(), [50, 100]);
    assert_eq!(scene_cuts(&item, 1_000_000, 3_000_000, 0.3).unwrap(), [50]);
    // The same noise bursts, one recording 1.25 s behind the other.
    let burst = "aevalsrc='(random(0)-0.5)*gt(sin(t*7)*sin(t*3.1)*sin(t*1.7),0.35)':s=48000:d=20";
    let a = make("event.wav", &["-f", "lavfi", "-i", burst, "-c:a", "pcm_s16le"]);
    let a2 = make("event-late.wav", &["-ss", "1.25", "-i", a.to_str().unwrap(), "-c:a", "pcm_s16le"]);
    let store = PcmStore::new();
    let (x, y) = (store.open(&probe(&a).unwrap()), store.open(&probe(&a2).unwrap()));
    x.wait();
    y.wait();
    let (us, sure) = offset_between(&x, &y).unwrap();
    assert!((us - 1_250_000).abs() <= 21 && sure > 0.3, "{us} {sure}");
}

#[test]
fn sound_is_sample_exact() {
    // One click at exactly 1.5 s.
    let p = make(
        "click.wav",
        &["-f", "lavfi", "-i", "aevalsrc='if(eq(n,72000),0.9,0)':s=48000:d=3", "-c:a", "pcm_s16le"],
    );
    let store = PcmStore::new();
    let item = probe(&p).unwrap();
    for _ in 0..2 {
        // The second round reads the cache file.
        let pcm = store.open(&item);
        pcm.wait();
        assert!(!pcm.has_failed());
        let mut buf = vec![0.0; 2000];
        pcm.read(71_500, &mut buf);
        let hit: Vec<usize> = (0..1000).filter(|i| buf[i * 2] > 0.88 && buf[i * 2 + 1] > 0.88).collect();
        assert_eq!(hit, [500]);
        // Before the start and after the end is silence.
        pcm.read(-600, &mut buf);
        assert!(buf.iter().all(|v| *v == 0.0));
        pcm.read(1 << 40, &mut buf);
        assert!(pcm.peak(1_495_000, 1_505_000).1 > 0.8);
        assert_eq!(pcm.peak(500_000, 1_000_000), (0.0, 0.0));
        store.forget(&p);
    }
}

#[test]
fn probing_reads_shape_and_refuses_nonsense() {
    let png = make("still.png", &["-f", "lavfi", "-i", "color=red:s=64x32", "-frames:v", "1"]);
    let i: MediaItem = probe(&png).unwrap();
    assert_eq!((i.kind, i.width, i.height, i.has_audio), (MediaKind::Image, 64, 32, false));
    let f = FramePool::new(1, 1 << 20).get(&i, 5_000_000, 64, 32).unwrap();
    assert!(f.data[0] > 250 && f.data[1] < 5 && f.data[3] == 255);
    let text = dir().join("not-media.txt");
    std::fs::write(&text, "hello").unwrap();
    assert!(probe(&text).is_err());
    assert!(probe(Path::new("/nowhere.mp4")).is_err());
}
