// SPDX-License-Identifier: GPL-3.0-or-later
//! Timelines and subtitles from and for other programs.

use crate::app::*;
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use yc_core::exchange::{self, Format};
use yc_core::*;

/// Endings of project files of Kinoklip: a document, or a container with its media.
pub fn is_foreign_project(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| matches!(e.to_ascii_lowercase().as_str(), "kkproj" | "kinoklip"))
}

pub fn is_timeline(p: &Path) -> bool {
    Format::of(p).is_some_and(|f| f != Format::Kinoklip)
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

/// Takes the project and its media out of a container: a ZIP file whose entries are not
/// compressed. Returns the document's text.
fn unpack(file: &Path, to: &Path, c: &crate::jobs::Control) -> Result<String, String> {
    let bad = |_| "The container is damaged".to_string();
    let io = |e: std::io::Error| e.to_string();
    let mut f = std::fs::File::open(file).map_err(io)?;
    let len = f.seek(SeekFrom::End(0)).map_err(io)?;
    // The end record, within the longest comment there can be.
    let back = len.min(66_000);
    f.seek(SeekFrom::Start(len - back)).map_err(io)?;
    let mut tail = vec![0; back as usize];
    f.read_exact(&mut tail).map_err(io)?;
    let u16_at = |b: &[u8], i: usize| b.get(i..i + 2).map_or(0, |x| u16::from_le_bytes([x[0], x[1]]) as u64);
    let u32_at = |b: &[u8], i: usize| b.get(i..i + 4).map_or(0, |x| u32::from_le_bytes(x.try_into().unwrap()) as u64);
    let u64_at = |b: &[u8], i: usize| b.get(i..i + 8).map_or(0, |x| u64::from_le_bytes(x.try_into().unwrap()));
    let end = (0..tail.len().saturating_sub(21)).rev().find(|i| tail[*i..].starts_with(b"PK\x05\x06")).ok_or("This is not a container")?;
    let (mut size, mut at) = (u32_at(&tail, end + 12), u32_at(&tail, end + 16));
    // Large files keep the numbers in a second record.
    if let Some(l) = end.checked_sub(20).filter(|l| tail[*l..].starts_with(b"PK\x06\x07")) {
        let place = u64_at(&tail, l + 8);
        let mut r = [0u8; 56];
        f.seek(SeekFrom::Start(place)).map_err(io)?;
        f.read_exact(&mut r).map_err(io)?;
        (size, at) = (u64_at(&r, 40), u64_at(&r, 48));
    }
    if at.checked_add(size).is_none_or(|e| e > len) {
        return Err(bad(()));
    }
    f.seek(SeekFrom::Start(at)).map_err(io)?;
    let mut dir = vec![0; size as usize];
    f.read_exact(&mut dir).map_err(io)?;
    let mut i = 0;
    let mut document = None;
    while dir.get(i..).is_some_and(|d| d.starts_with(b"PK\x01\x02")) {
        let (method, names, extras, notes) = (u16_at(&dir, i + 10), u16_at(&dir, i + 28) as usize, u16_at(&dir, i + 30) as usize, u16_at(&dir, i + 32) as usize);
        let (mut bytes, mut place) = (u32_at(&dir, i + 24), u32_at(&dir, i + 42));
        let name = String::from_utf8_lossy(dir.get(i + 46..i + 46 + names).ok_or_else(|| bad(()))?).into_owned();
        let extra = dir.get(i + 46 + names..i + 46 + names + extras).ok_or_else(|| bad(()))?;
        let mut k = 0;
        while k + 4 <= extra.len() {
            let n = u16_at(extra, k + 2) as usize;
            if u16_at(extra, k) == 1 {
                let mut q = k + 4;
                for v in [&mut bytes, &mut place] {
                    if *v == u32::MAX as u64 {
                        *v = u64_at(extra, q);
                        q += 8;
                    }
                }
            }
            k += 4 + n;
        }
        i += 46 + names + extras + notes;
        let safe = Path::new(&name).components().all(|c| matches!(c, std::path::Component::Normal(_)));
        let wanted = name == "project.kkproj" || name.starts_with("media/");
        if method != 0 || !safe || !wanted {
            continue;
        }
        let mut head = [0u8; 30];
        f.seek(SeekFrom::Start(place)).map_err(io)?;
        f.read_exact(&mut head).map_err(io)?;
        f.seek(SeekFrom::Current((u16_at(&head, 26) + u16_at(&head, 28)) as i64)).map_err(io)?;
        if name == "project.kkproj" {
            let mut text = vec![0; bytes as usize];
            f.read_exact(&mut text).map_err(io)?;
            document = Some(String::from_utf8_lossy(&text).into_owned());
            continue;
        }
        let target = to.join(&name);
        std::fs::create_dir_all(target.parent().unwrap()).map_err(io)?;
        if target.metadata().is_ok_and(|m| m.len() == bytes) {
            continue;
        }
        let mut out = std::fs::File::create(&target).map_err(io)?;
        let mut left = bytes;
        let mut buf = vec![0u8; 1 << 20];
        while left > 0 {
            if c.stopped() {
                return Err("Cancelled".into());
            }
            let n = f.read(&mut buf[..left.min(1 << 20) as usize]).map_err(io)?;
            if n == 0 {
                return Err(bad(()));
            }
            out.write_all(&buf[..n]).map_err(io)?;
            left -= n as u64;
        }
    }
    document.ok_or_else(|| "There is no project in this container".into())
}

impl App {
    pub fn import_timeline_dialog(&mut self) {
        self.ask_path(
            |d| {
                let all = ["otio", "fcpxml", "edl", "kkproj", "kinoklip"];
                d.set_title("Import Timeline").add_filter("Timelines", &all).pick_file()
            },
            |a, p| a.import_timeline(p),
        );
    }

    /// Reads a timeline beside the window. Files of another editor's projects replace the
    /// project, others are added to it.
    pub fn import_timeline(&mut self, path: PathBuf) {
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        self.say(format!("Reading {name}…"));
        self.run_job(format!("Import {name}"), path.clone(), Lane::Analysis, move |c| {
            let whole = is_foreign_project(&path);
            let packed = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("kinoklip"));
            let mut base = path.parent().unwrap_or(Path::new(".")).to_path_buf();
            let stem = path.file_stem().unwrap_or_default().to_string_lossy().into_owned();
            let (format, text) = if packed {
                base = base.join(format!("{stem} Media"));
                (Format::Kinoklip, unpack(&path, &base, c)?)
            } else {
                (Format::of(&path).ok_or("This kind of file is not known")?, read_text(&path)?)
            };
            let known = look(exchange::media(format, &text)?, &base, c);
            Ok(Box::new(move |a: &mut App| a.take_timeline(format, &text, &known, whole.then_some(stem))))
        });
    }

    fn take_timeline(&mut self, format: Format, text: &str, known: &HashMap<PathBuf, MediaItem>, new: Option<String>) {
        let mut p = match &new {
            Some(name) => Project::new(name.clone()),
            None => (**self.doc.project()).clone(),
        };
        let r = match exchange::read(format, text, &mut p, known) {
            Ok(r) => r,
            Err(e) => return self.complain(e),
        };
        let first = p.timelines.iter().position(|t| t.id == r.timelines[0]).unwrap();
        if new.is_some() {
            p.timelines.remove(0);
            p.active = first - 1;
            self.guarded(After::Take(std::sync::Arc::new(p)));
        } else {
            p.active = first;
            self.doc.commit();
            self.edit_project("Import Timeline", |q| {
                *q = p;
                Ok(())
            });
            self.after_switch();
        }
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
        let Some(f) = Format::of(path).filter(|f| *f != Format::Kinoklip) else {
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

    /// Writes a container as the documentation describes it, without its extra safety.
    fn container(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let (mut out, mut dir) = (Vec::new(), Vec::new());
        for (name, data) in entries {
            let at = out.len() as u32;
            let numbers = |b: &mut Vec<u8>| {
                b.extend([0u8; 4]);
                b.extend([0u8; 4]);
                b.extend((data.len() as u32).to_le_bytes());
                b.extend((data.len() as u32).to_le_bytes());
                b.extend((name.len() as u16).to_le_bytes());
                b.extend(0u16.to_le_bytes());
            };
            out.extend(b"PK\x03\x04\x2d\x00\x00\x08\x00\x00");
            numbers(&mut out);
            out.extend(name.as_bytes());
            out.extend(*data);
            dir.extend(b"PK\x01\x02\x2d\x00\x2d\x00\x00\x08\x00\x00");
            numbers(&mut dir);
            dir.extend([0u8; 10]);
            dir.extend(at.to_le_bytes());
            dir.extend(name.as_bytes());
        }
        let at = out.len() as u32;
        out.extend(&dir);
        out.extend(b"PK\x05\x06\x00\x00\x00\x00");
        out.extend((entries.len() as u16).to_le_bytes());
        out.extend((entries.len() as u16).to_le_bytes());
        out.extend((dir.len() as u32).to_le_bytes());
        out.extend(at.to_le_bytes());
        out.extend(4u16.to_le_bytes());
        out.extend(b"note");
        out
    }

    #[test]
    fn a_container_is_unpacked_and_nothing_leaves_its_folder() {
        let dir = std::env::temp_dir().join(format!("yc-pack-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("film.kinoklip");
        let data = container(&[
            ("mimetype", b"application/x-kinoklip"),
            ("media/1/a.wav", b"sound"),
            ("media/../../evil", b"x"),
            ("project.kkproj", b"{\"formatVersion\":1}"),
        ]);
        std::fs::write(&file, &data).unwrap();
        let c = crate::jobs::Control::test();
        let to = dir.join("out");
        assert_eq!(unpack(&file, &to, &c).unwrap(), "{\"formatVersion\":1}");
        assert_eq!(std::fs::read(to.join("media/1/a.wav")).unwrap(), b"sound");
        assert!(!dir.join("evil").exists());
        std::fs::write(&file, &data[..data.len() / 2]).unwrap();
        assert!(unpack(&file, &to, &c).is_err());
        std::fs::remove_dir_all(dir).unwrap();
    }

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
