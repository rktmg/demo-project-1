// SPDX-License-Identifier: GPL-3.0-or-later
//! Timelines and subtitles from and for other programs.

use crate::app::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use yc_core::exchange::{self, Format};
use yc_core::*;

pub fn is_timeline(p: &Path) -> bool {
    Format::of(p).is_some()
}

pub fn is_subtitles(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "srt" | "vtt"))
}

/// Text of a file that may be in an old Windows encoding.
fn read_text(p: &Path) -> Result<String, String> {
    let b = std::fs::read(p).map_err(|e| format!("{}: {e}", p.display()))?;
    Ok(match b.as_slice() {
        [0xff, 0xfe, r @ ..] => String::from_utf16_lossy(&r.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()),
        [0xfe, 0xff, r @ ..] => String::from_utf16_lossy(&r.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<_>>()),
        _ => String::from_utf8(b).unwrap_or_else(|e| e.into_bytes().iter().map(|c| *c as char).collect()),
    })
}

/// Finds and reads the media a text names. Looks where it says, then beside the file.
fn look(items: Vec<MediaItem>, base: &Path, c: &crate::jobs::Control) -> HashMap<PathBuf, MediaItem> {
    let mut known = HashMap::new();
    let n = items.len() as i64;
    for (i, m) in items.into_iter().enumerate() {
        if c.stopped() {
            break;
        }
        let near = |p: &Path| if p.is_absolute() { p.to_path_buf() } else { base.join(p) };
        let mut places = vec![near(&m.path)];
        places.extend(m.relative.as_deref().map(near));
        if let Some(name) = m.path.file_name() {
            places.push(base.join(name));
        }
        let found = places.iter().find(|p| p.is_file()).cloned();
        let mut item = found.as_ref().and_then(|f| yc_media::probe(f).ok()).unwrap_or_else(|| m.clone());
        if found.is_none() {
            item.path = places[0].clone();
        }
        (item.name, item.bin) = (if m.name.is_empty() { item.name } else { m.name.clone() }, m.bin.clone());
        known.insert(m.path, item);
        c.progress(i as i64 + 1, n);
    }
    known
}

impl App {
    pub fn import_timeline_dialog(&mut self) {
        self.ask_path(
            |d| {
                let all = ["otio", "fcpxml", "edl"];
                d.set_title("Import Timeline").add_filter("Timelines", &all).pick_file()
            },
            |a, p| a.import_timeline(p),
        );
    }

    /// Reads a timeline beside the window. Its timelines are added to the project.
    pub fn import_timeline(&mut self, path: PathBuf) {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        self.say(format!("Reading {name}…"));
        self.run_job(format!("Import {name}"), path.clone(), Lane::Analysis, move |c| {
            let base = path.parent().unwrap_or(Path::new(".")).to_path_buf();
            let format = Format::of(&path).ok_or("This kind of file is not known")?;
            let text = read_text(&path)?;
            let known = look(exchange::media(format, &text)?, &base, c);
            Ok(Box::new(move |a: &mut App| a.take_timeline(format, &text, &known)))
        });
    }

    fn take_timeline(&mut self, format: Format, text: &str, known: &HashMap<PathBuf, MediaItem>) {
        let mut p = (**self.doc.project()).clone();
        let r = match exchange::read(format, text, &mut p, known) {
            Ok(r) => r,
            Err(e) => return self.complain(e),
        };
        let first = p.timelines.iter().position(|t| t.id == r.timelines[0]).unwrap();
        p.active = first;
        self.doc.commit();
        self.edit_project("Import Timeline", |q| {
            *q = p;
            Ok(())
        });
        self.after_switch();
        let gone = known.values().filter(|m| !m.path.exists()).count();
        let mut notes = r.notes;
        if gone > 0 {
            notes.insert(0, format!("{gone} media files were not found. Right-click one in the Media Pool to relink it."));
        }
        if notes.is_empty() {
            self.say(format!("Imported from {}", format.label()));
        } else {
            let more = notes.len().saturating_sub(12);
            notes.truncate(12);
            if more > 0 {
                notes.push(format!("… and {more} more"));
            }
            if self.dialog.is_none() {
                self.dialog = Some(Dialog::Message("Imported, with some differences".into(), notes.join("\n\n")));
            }
        }
    }

    pub fn export_timeline_dialog(&mut self) {
        let name = self.t().name.clone();
        self.ask_path(
            move |mut d| {
                d = d.set_title("Export Timeline").set_file_name(format!("{name}.otio"));
                for f in Format::WRITTEN {
                    d = d.add_filter(f.label(), &[f.extension()]);
                }
                d.save_file()
            },
            |a, p| a.export_timeline(&p),
        );
    }

    pub fn export_timeline(&mut self, path: &Path) {
        let Some(f) = Format::of(path) else {
            return self.complain("Choose a name that ends in .otio, .fcpxml or .edl");
        };
        let text = exchange::write(f, self.doc.project(), self.t());
        match std::fs::write(path, text) {
            Ok(()) => self.say(format!("Saved {}", path.display())),
            Err(e) => self.complain(format!("{}: {e}", path.display())),
        }
    }

    // ---- subtitles ----

    pub fn import_subtitles_dialog(&mut self) {
        self.ask_path(
            |d| d.set_title("Import Subtitles").add_filter("Subtitles", &["srt", "vtt"]).pick_file(),
            |a, p| a.import_subtitles(&p),
        );
    }

    pub fn import_subtitles(&mut self, path: &Path) {
        let cues = match read_text(path) {
            Ok(t) => subtitles::parse(&t),
            Err(e) => return self.complain(e),
        };
        if cues.is_empty() {
            return self.complain("There are no subtitles in this file");
        }
        let name = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        let n = cues.len();
        let ids = self.edit("Import Subtitles", |t| {
            let first = t.subtitle.len();
            let ids = t.add_captions(&cues, 0)?;
            t.subtitle.iter_mut().skip(first).for_each(|x| x.name = name.clone());
            Ok(ids)
        });
        if ids.is_some() {
            self.say(format!("Imported {n} subtitles"));
        }
    }

    pub fn save_subtitles_dialog(&mut self, track: usize) {
        let name = self.t().name.clone();
        self.ask_path(
            move |d| d.set_title("Export Subtitles").set_file_name(format!("{name}.srt")).add_filter("SubRip", &["srt"]).add_filter("WebVTT", &["vtt"]).save_file(),
            move |a, p| a.save_subtitles(track, &p),
        );
    }

    pub fn save_subtitles(&mut self, track: usize, path: &Path) {
        let cues = self.t().cues(track);
        if cues.is_empty() {
            return self.complain("There are no subtitles on this track");
        }
        let vtt = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("vtt"));
        match std::fs::write(path, if vtt { subtitles::to_vtt(&cues) } else { subtitles::to_srt(&cues) }) {
            Ok(()) => self.say(format!("Saved {}", path.display())),
            Err(e) => self.complain(format!("{}: {e}", path.display())),
        }
    }

    /// A new caption at the playhead, as long as there is room.
    pub fn add_caption(&mut self) {
        let at = self.playhead();
        let long = self.second() * 3;
        let id = self.edit("Add Caption", |t| {
            let track = t.subtitle.iter().position(|x| x.enabled && !x.locked && x.is_empty_in(at, at + 1)).unwrap_or_else(|| t.add_track(TrackKind::Subtitle, None).index);
            let next = t.subtitle[track].clips.iter().map(|c| c.start).find(|s| *s > at).unwrap_or(i64::MAX);
            let clip = Timeline::caption("", at, long.min(next - at));
            Ok(t.overwrite(vec![(TrackRef::subtitle(track), clip)])?[0])
        });
        if let Some(id) = id {
            self.pick = Pick::Clips(vec![id]);
            self.focus_text = true;
        }
    }

    /// Cuts the caption under the playhead in two, its words shared by time.
    pub fn split_caption(&mut self) {
        let at = self.playhead();
        let found = self.t().subtitle.iter().flat_map(|t| &t.clips).find(|c| c.start < at && at < c.end()).cloned();
        let Some(c) = found else { return self.complain("There is no caption under the playhead") };
        let ClipKind::Caption(text) = &c.kind else { return };
        let words: Vec<&str> = text.split_whitespace().collect();
        let k = ((at - c.start) as f64 / c.duration as f64 * words.len() as f64).round() as usize;
        let k = k.clamp(1.min(words.len()), words.len());
        let (a, b) = (words[..k].join(" "), words[k..].join(" "));
        self.edit("Split Caption", |t| {
            let right = t.split(&[c.id], at)?;
            for (id, text) in [(c.id, a.clone())].into_iter().chain(right.first().map(|r| (*r, b.clone()))) {
                t.clip_mut(id).ok_or(EditError::NoSuchClip)?.kind = ClipKind::Caption(text);
            }
            Ok(())
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_encodings_are_read() {
        let f = std::env::temp_dir().join(format!("yc-enc-{}.srt", std::process::id()));
        std::fs::write(&f, b"\xff\xfeh\0i\0").unwrap();
        assert_eq!(read_text(&f).unwrap(), "hi");
        std::fs::write(&f, b"caf\xe9").unwrap();
        assert_eq!(read_text(&f).unwrap(), "café");
        std::fs::remove_file(f).unwrap();
    }
}
