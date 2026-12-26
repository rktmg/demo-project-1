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
        std::fs::rename(tmp, &p).unwrap();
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
        let p = f.data[(y * f.w + x) * 4 + 1] as f64;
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
