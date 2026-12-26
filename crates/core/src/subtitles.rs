// SPDX-License-Identifier: GPL-3.0-or-later
//! Subtitle files: SubRip and WebVTT.

use crate::edit::EditResult;
use crate::model::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Cue {
    pub start_us: i64,
    pub end_us: i64,
    pub text: String,
}

fn parse_time(t: &str) -> Option<i64> {
    let t = t.trim();
    let (clock, milli) = t.split_once([',', '.'])?;
    let mut s = 0i64;
    for p in clock.split(':') {
        s = s * 60 + p.trim().parse::<i64>().ok()?;
    }
    let digits: String = milli.chars().take_while(char::is_ascii_digit).take(6).collect();
    let us = digits.parse::<i64>().ok()? * 10i64.pow(6 - digits.len() as u32);
    Some(s * 1_000_000 + us)
}

/// Takes styling tags out; plain text is what the look of the track applies to.
fn clean(line: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    let mut rest = line.chars().peekable();
    while let Some(c) = rest.next() {
        match c {
            // "a < b" is text, "<i>" is a tag.
            '<' if rest.peek().is_some_and(|n| n.is_alphabetic() || *n == '/') => depth += 1,
            '{' if rest.peek() == Some(&'\\') => depth += 1,
            '>' | '}' if depth > 0 => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&nbsp;", " ")
}

/// Reads SRT or WebVTT; both are blocks with a line of two times.
pub fn parse(text: &str) -> Vec<Cue> {
    let text = text.trim_start_matches('\u{feff}').replace("\r\n", "\n").replace('\r', "\n");
    let mut out = Vec::new();
    for block in text.split("\n\n") {
        let mut lines = block.lines().skip_while(|l| !l.contains("-->"));
        let Some((a, b)) = lines.next().and_then(|l| l.split_once("-->")) else { continue };
        let end = b.split_whitespace().next().unwrap_or("");
        let (Some(start_us), Some(end_us)) = (parse_time(a), parse_time(end)) else { continue };
        let text = lines.map(clean).collect::<Vec<_>>().join("\n").trim().to_string();
        if !text.is_empty() && end_us > start_us {
            out.push(Cue { start_us, end_us, text });
        }
    }
    out.sort_by_key(|c| c.start_us);
    out
}

fn stamp(us: i64, point: char) -> String {
    let ms = (us.max(0) + 500) / 1000;
    format!("{:02}:{:02}:{:02}{point}{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

pub fn to_srt(cues: &[Cue]) -> String {
    let block = |(i, c): (usize, &Cue)| {
        format!("{}\n{} --> {}\n{}\n\n", i + 1, stamp(c.start_us, ','), stamp(c.end_us, ','), c.text)
    };
    cues.iter().enumerate().map(block).collect()
}

pub fn to_vtt(cues: &[Cue]) -> String {
    let block = |c: &Cue| {
        let text = c.text.replace('&', "&amp;").replace('<', "&lt;");
        format!("{} --> {}\n{text}\n\n", stamp(c.start_us, '.'), stamp(c.end_us, '.'))
    };
    "WEBVTT\n\n".to_string() + &cues.iter().map(block).collect::<String>()
}

impl Timeline {
    /// The captions of a subtitle track, in time order.
    pub fn cues(&self, track: usize) -> Vec<Cue> {
        let Some(t) = self.subtitle.get(track) else { return Vec::new() };
        t.clips
            .iter()
            .filter(|c| c.enabled)
            .filter_map(|c| match &c.kind {
                ClipKind::Caption(text) => Some(Cue {
                    start_us: self.fps.frames_to_us(c.start),
                    end_us: self.fps.frames_to_us(c.end()),
                    text: text.clone(),
                }),
                _ => None,
            })
            .collect()
    }

    pub fn caption(text: impl Into<String>, start: i64, duration: i64) -> Clip {
        let text = text.into();
        let name = text.lines().next().unwrap_or("").to_string();
        Clip::new(ClipKind::Caption(text), name, start, duration.max(1))
    }

    /// Puts captions on a new subtitle track; ones that overlap go to a second one.
    pub fn add_captions(&mut self, cues: &[Cue], at: i64) -> EditResult<Vec<Id>> {
        let base = self.subtitle.len();
        let mut ends: Vec<i64> = Vec::new();
        let mut clips = Vec::new();
        for c in cues {
            let start = at + self.fps.us_to_frames_round(c.start_us);
            let end = (at + self.fps.us_to_frames_round(c.end_us)).max(start + 1);
            let lane = ends.iter().position(|e| *e <= start).unwrap_or_else(|| {
                ends.push(0);
                ends.len() - 1
            });
            ends[lane] = end;
            clips.push((TrackRef::subtitle(base + lane), Self::caption(c.text.clone(), start, end - start)));
        }
        for _ in &ends {
            self.add_track(TrackKind::Subtitle, None);
        }
        self.overwrite(clips)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::Rational;

    #[test]
    fn reads_srt_and_vtt() {
        let srt = "\u{feff}1\r\n00:00:01,000 --> 00:00:02,500\r\n<i>नमस्ते</i>\r\nसाथी\r\n\r\n2\r\n00:00:03,000 --> 00:00:04,000 X1:10\r\na < b & {\\an8}c\r\n";
        let c = parse(srt);
        assert_eq!(c.len(), 2);
        assert_eq!((c[0].start_us, c[0].end_us, c[0].text.as_str()), (1_000_000, 2_500_000, "नमस्ते\nसाथी"));
        assert_eq!(c[1].text, "a < b & c");
        assert_eq!(parse(&to_srt(&c)), c);
        assert_eq!(parse(&to_vtt(&c)), c);
        let vtt = "WEBVTT\n\nNOTE hi\n\nid\n01:02.5 --> 01:04.250 align:start\nHello";
        assert_eq!(parse(vtt), [Cue { start_us: 62_500_000, end_us: 64_250_000, text: "Hello".into() }]);
        assert!(parse("nonsense").is_empty());
    }

    #[test]
    fn overlapping_captions_get_a_second_track() {
        let mut t = Timeline::new(1, "T", Rational::new(25, 1), 1920, 1080);
        let cue = |a: i64, b: i64| Cue { start_us: a * 1_000_000, end_us: b * 1_000_000, text: "x".into() };
        t.add_captions(&[cue(0, 2), cue(1, 3), cue(2, 4)], 10).unwrap();
        t.check().unwrap();
        assert_eq!((t.subtitle[0].clips.len(), t.subtitle[1].clips.len()), (2, 1));
        assert_eq!(t.subtitle[1].clips[0].start, 35);
        assert_eq!(t.cues(1)[0].start_us, 1_400_000);
    }
}
