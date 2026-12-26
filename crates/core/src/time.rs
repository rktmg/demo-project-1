// SPDX-License-Identifier: GPL-3.0-or-later
//! Exact frame rates and conversions. Timeline positions are whole frames, source positions are
//! microseconds, sound is counted in 48 kHz samples.

use serde::{Deserialize, Serialize};

pub const SAMPLE_RATE: i64 = 48_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rational {
    pub num: i64,
    pub den: i64,
}

fn div_round(a: i128, b: i128) -> i64 {
    // Rounds half away from zero; b > 0.
    (if a >= 0 { (a + b / 2) / b } else { -((-a + b / 2) / b) }) as i64
}

impl Rational {
    pub const fn new(num: i64, den: i64) -> Self {
        Self { num, den }
    }

    pub fn is_valid(self) -> bool {
        self.num > 0 && self.den > 0
    }

    pub fn as_f64(self) -> f64 {
        if self.den == 0 { 0.0 } else { self.num as f64 / self.den as f64 }
    }

    pub fn frames_to_us(self, frames: i64) -> i64 {
        div_round(frames as i128 * 1_000_000 * self.den as i128, self.num as i128)
    }

    /// The frame that is on screen at `us` (floor). A time that `frames_to_us` rounded down by
    /// half a microsecond still belongs to its own frame.
    pub fn us_to_frames(self, us: i64) -> i64 {
        let n = (us as i128 * 2 + 1) * self.num as i128;
        n.div_euclid(2_000_000 * self.den as i128) as i64
    }

    pub fn us_to_frames_round(self, us: i64) -> i64 {
        div_round(us as i128 * self.num as i128, 1_000_000 * self.den as i128)
    }

    pub fn frames_to_samples(self, frames: i64) -> i64 {
        div_round(frames as i128 * SAMPLE_RATE as i128 * self.den as i128, self.num as i128)
    }

    /// Frames counted per timecode second (24 for 23.976, 30 for 29.97).
    pub fn timecode_base(self) -> i64 {
        (self.as_f64().round() as i64).max(1)
    }

    pub fn label(self) -> String {
        let v = self.as_f64();
        if (v - v.round()).abs() < 1e-6 {
            format!("{}", v.round() as i64)
        } else {
            let s = format!("{v:.3}");
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        }
    }
}

/// `HH:MM:SS:FF`, non-drop.
pub fn timecode(frame: i64, fps: Rational) -> String {
    let base = fps.timecode_base();
    let sign = if frame < 0 { "-" } else { "" };
    let f = frame.abs();
    let s = f / base;
    format!("{sign}{:02}:{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60, f % base)
}

/// Drop-frame counting exists for 29.97 and 59.94 only: two (four) frame numbers are left out at
/// the start of every minute but each tenth, so the count keeps up with the clock.
pub fn can_drop(fps: Rational) -> bool {
    fps.den == 1001 && (fps.num == 30_000 || fps.num == 60_000)
}

/// Timecode, with `;` before the frames when it drops.
pub fn timecode_of(frame: i64, fps: Rational, drop: bool) -> String {
    if !drop || !can_drop(fps) {
        return timecode(frame, fps);
    }
    let base = fps.timecode_base();
    let skip = base / 15;
    let (per_minute, per_ten) = (base * 60 - skip, base * 600 - 9 * skip);
    let f = frame.abs();
    let (tens, rest) = (f / per_ten, f % per_ten);
    let minutes = if rest < base * 60 { 0 } else { (rest - base * 60) / per_minute + 1 };
    let number = f + 9 * skip * tens + skip * minutes;
    let mut t = timecode(if frame < 0 { -number } else { number }, fps);
    let at = t.rfind(':').unwrap();
    t.replace_range(at..at + 1, ";");
    t
}

/// The frame a timecode names.
pub fn parse_timecode_of(text: &str, fps: Rational, drop: bool) -> Option<i64> {
    let number = parse_timecode(text, fps)?;
    if !drop || !can_drop(fps) {
        return Some(number);
    }
    let base = fps.timecode_base();
    let minutes = number / (base * 60);
    Some(number - base / 15 * (minutes - minutes / 10))
}

/// Reads `HH:MM:SS:FF`, or bare digits that fill the fields from the right ("1000" is ten
/// seconds).
pub fn parse_timecode(text: &str, fps: Rational) -> Option<i64> {
    let t = text.trim();
    let parts: Vec<i64> = if t.contains([':', ';', '.']) {
        t.split([':', ';', '.'])
            .map(|p| if p.is_empty() { Some(0) } else { p.parse().ok() })
            .collect::<Option<_>>()?
    } else {
        if t.is_empty() || t.len() > 8 || !t.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let n: i64 = t.parse().ok()?;
        vec![n / 1_000_000, n / 10_000 % 100, n / 100 % 100, n % 100]
    };
    if parts.len() > 4 || parts.iter().any(|p| *p < 0) {
        return None;
    }
    let mut f = [0i64; 4];
    f[4 - parts.len()..].copy_from_slice(&parts);
    let base = fps.timecode_base();
    Some(((f[0] * 60 + f[1]) * 60 + f[2]) * base + f[3])
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATES: [Rational; 6] = [
        Rational::new(24, 1),
        Rational::new(24000, 1001),
        Rational::new(25, 1),
        Rational::new(30000, 1001),
        Rational::new(60, 1),
        Rational::new(60000, 1001),
    ];

    #[test]
    fn frames_survive_a_trip_through_microseconds() {
        for r in RATES {
            for f in (0..200_000).step_by(7) {
                assert_eq!(r.us_to_frames(r.frames_to_us(f)), f, "{r:?} frame {f}");
            }
        }
    }

    #[test]
    fn long_timelines_do_not_drift_in_samples() {
        let r = Rational::new(30000, 1001);
        // Exactly 1001 s.
        assert_eq!(r.frames_to_samples(30000), 1001 * 48000);
    }

    #[test]
    fn timecode_round_trip() {
        for r in RATES {
            for f in [0, 1, 23, 24, 1439, 86399, 100_000] {
                assert_eq!(parse_timecode(&timecode(f, r), r), Some(f));
            }
        }
        let r = Rational::new(25, 1);
        assert_eq!(parse_timecode("1000", r), Some(250));
        assert_eq!(parse_timecode("abc", r), None);
        assert_eq!(parse_timecode("", r), None);
    }

    #[test]
    fn drop_frame_keeps_up_with_the_clock() {
        let r = Rational::new(30000, 1001);
        assert_eq!(timecode_of(1799, r, true), "00:00:59;29");
        assert_eq!(timecode_of(1800, r, true), "00:01:00;02");
        // One hour of 29.97 is 107892 frames.
        assert_eq!(timecode_of(107_892, r, true), "01:00:00;00");
        for r in [r, Rational::new(60000, 1001)] {
            for f in (0..300_000).step_by(37).chain(17_970..18_010) {
                let t = timecode_of(f, r, true);
                assert_eq!(parse_timecode_of(&t, r, true), Some(f), "{t}");
            }
        }
        assert_eq!(timecode_of(1800, Rational::new(30, 1), true), "00:01:00:00");
    }
}
