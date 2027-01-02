// SPDX-License-Identifier: GPL-3.0-or-later
//! What the user set up once for every project. Kept as a small file; unknown or damaged
//! entries fall back to their defaults.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Language {
    #[default]
    English,
    Nepali,
}

impl Language {
    pub const ALL: [Language; 2] = [Language::English, Language::Nepali];
    pub fn label(self) -> &'static str {
        match self {
            Language::English => "English",
            Language::Nepali => "नेपाली",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Look {
    Slate,
    #[default]
    Graphite,
    Midnight,
    Light,
}

impl Look {
    pub const ALL: [Look; 4] = [Look::Graphite, Look::Slate, Look::Midnight, Look::Light];
    pub fn label(self) -> &'static str {
        match self {
            Look::Slate => "Slate",
            Look::Graphite => "Graphite",
            Look::Midnight => "Midnight",
            Look::Light => "Light",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum KeySet {
    /// Close to DaVinci Resolve.
    #[default]
    Standard,
    Premiere,
    FinalCut,
    /// Modes and movements as in Vim.
    Vim,
}

impl KeySet {
    pub const ALL: [KeySet; 4] = [KeySet::Standard, KeySet::Premiere, KeySet::FinalCut, KeySet::Vim];
    pub fn label(self) -> &'static str {
        match self {
            KeySet::Standard => "Standard",
            KeySet::Premiere => "Like Premiere Pro",
            KeySet::FinalCut => "Like Final Cut Pro",
            KeySet::Vim => "Vim",
        }
    }
}

/// What the browser on the left shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Shelf {
    #[default]
    Media,
    Audio,
    Titles,
    Transitions,
    Effects,
    Filters,
    Graphics,
    Captions,
}

impl Shelf {
    pub const ALL: [Shelf; 8] =
        [Shelf::Media, Shelf::Audio, Shelf::Titles, Shelf::Transitions, Shelf::Effects, Shelf::Filters, Shelf::Graphics, Shelf::Captions];
    pub fn label(self) -> &'static str {
        match self {
            Shelf::Media => "Media",
            Shelf::Audio => "Audio",
            Shelf::Titles => "Titles",
            Shelf::Transitions => "Transitions",
            Shelf::Effects => "Effects",
            Shelf::Filters => "Filters",
            Shelf::Graphics => "Graphics",
            Shelf::Captions => "Captions",
        }
    }
}

/// How the window is divided. Sizes that were never changed are not in the list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    pub shelf: Shelf,
    pub browser: bool,
    pub inspector: bool,
    /// The narrow strip with the whole timeline.
    pub overview: bool,
    /// Width or height of panels in points, by name.
    pub sizes: std::collections::BTreeMap<String, f32>,
}

impl Default for Layout {
    fn default() -> Self {
        Self { shelf: Shelf::Media, browser: true, inspector: true, overview: false, sizes: Default::default() }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Prefs {
    pub language: Language,
    pub look: Look,
    pub accent: [u8; 3],
    pub scale: f32,
    pub keys: KeySet,
    /// Own shortcuts: command name and keys, over the chosen set.
    pub own_keys: std::collections::BTreeMap<String, String>,
    /// Make pictures on the graphics card.
    pub gpu: bool,
    /// 32 bits per channel there instead of 16.
    pub precise: bool,
    pub hardware_decoding: bool,
    pub use_proxies: bool,
    pub proxy_height: u32,
    /// Megabytes for finished pictures.
    pub cache: usize,
    /// Fill the cache while nothing else happens.
    pub cache_idle: bool,
    pub autosave_seconds: u64,
    pub still_seconds: f64,
    pub transition_frames: i64,
    pub recent: Vec<PathBuf>,
    pub lut_folders: Vec<PathBuf>,
    /// The input for voice-over; empty = the system's.
    pub microphone: String,
    pub safe_areas: bool,
    pub timeline_thumbnails: bool,
    pub waveforms: bool,
    /// Dragging the playhead is heard.
    pub scrub_sound: bool,
    /// Where plug-ins are looked for besides the usual folders.
    pub plugin_folders: Vec<PathBuf>,
    pub layout: Layout,
    /// Things of the library marked with a star, by their keys.
    pub favorites: Vec<String>,
    /// Kinds of export the user keeps.
    pub export_presets: Vec<crate::ui::deliver::Kept>,
    /// whisper.cpp for captions; empty = look for it.
    pub speech_program: PathBuf,
    pub speech_model: PathBuf,
    pub speech_language: String,
    /// Earlier versions of saved projects that are kept.
    pub backups: usize,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            language: Language::English,
            look: Look::default(),
            accent: crate::theme::ACCENT,
            scale: 1.0,
            keys: KeySet::Standard,
            own_keys: Default::default(),
            gpu: true,
            precise: false,
            hardware_decoding: false,
            use_proxies: true,
            proxy_height: 540,
            cache: 1024,
            cache_idle: true,
            autosave_seconds: 20,
            still_seconds: 5.0,
            transition_frames: 0,
            recent: Vec::new(),
            lut_folders: Vec::new(),
            microphone: String::new(),
            safe_areas: false,
            timeline_thumbnails: true,
            waveforms: true,
            scrub_sound: true,
            plugin_folders: Vec::new(),
            layout: Layout::default(),
            favorites: Vec::new(),
            export_presets: Vec::new(),
            speech_program: PathBuf::new(),
            speech_model: PathBuf::new(),
            speech_language: "auto".into(),
            backups: 20,
        }
    }
}

impl Prefs {
    pub fn load(file: &Path) -> Self {
        // Entry by entry, so one that no longer fits does not take the others along.
        let text = std::fs::read_to_string(file).unwrap_or_default();
        let Ok(serde_json::Value::Object(read)) = serde_json::from_str(&text) else { return Self::default() };
        let Ok(serde_json::Value::Object(mut all)) = serde_json::to_value(Self::default()) else { return Self::default() };
        for (k, v) in read {
            let mut with = all.clone();
            with.insert(k.clone(), v.clone());
            if serde_json::from_value::<Self>(serde_json::Value::Object(with)).is_ok() {
                all.insert(k, v);
            }
        }
        let mut p: Self = serde_json::from_value(serde_json::Value::Object(all)).unwrap_or_default();
        p.scale = p.scale.clamp(0.5, 3.0);
        p.cache = p.cache.clamp(64, 65536);
        p
    }

    pub fn save(&self, file: &Path) {
        let _ = std::fs::create_dir_all(file.parent().unwrap_or(Path::new(".")));
        let part = file.with_extension("part");
        if serde_json::to_string_pretty(self).is_ok_and(|t| std::fs::write(&part, t).is_ok()) {
            let _ = std::fs::rename(part, file);
        }
    }

    pub fn opened(&mut self, file: &Path) {
        self.recent.retain(|p| p != file);
        self.recent.insert(0, file.to_path_buf());
        self.recent.truncate(12);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_bad_entry_leaves_the_others_alone() {
        let f = std::env::temp_dir().join(format!("yc-prefs-{}.json", std::process::id()));
        std::fs::write(&f, r#"{"language":"Klingon","gpu":false,"cache":2048,"unknown":1,"recent":["/a.yacut"]}"#).unwrap();
        let mut p = Prefs::load(&f);
        assert_eq!((p.language, p.gpu, p.cache, p.recent.len()), (Language::English, false, 2048, 1));
        p.opened(Path::new("/b.yacut"));
        p.opened(Path::new("/a.yacut"));
        p.save(&f);
        assert_eq!(Prefs::load(&f), p);
        assert_eq!(p.recent, [PathBuf::from("/a.yacut"), PathBuf::from("/b.yacut")]);
        std::fs::remove_file(f).unwrap();
    }
}
