// SPDX-License-Identifier: GPL-3.0-or-later
//! The state of the open window and every command that acts on it. The panels in `ui/` draw
//! this state and call these commands; menus, buttons and keys all end up here.

use crate::audio_out::AudioOut;
pub use crate::jobs::{Job, Lane};
use crate::player::{EngineCell, Player};
use crate::prefs::Prefs;
use crate::recovery::{Left, Recovery};
use crate::theme;
use eframe::egui;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use yc_core::edit::{Clipboard, SourceEdit};
use yc_core::*;
use yc_media::{PcmStore, Thumbs};
use yc_render::{ExportError, ExportSettings, Format, Mixer, Progress, Quality, ScopeKind, Subtitles};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    Media,
    Cut,
    Edit,
    Composite,
    Color,
    Audio,
    Deliver,
}

impl Page {
    pub const ALL: [(Page, &'static str); 7] = [
        (Page::Media, "Media"),
        (Page::Cut, "Cut"),
        (Page::Edit, "Edit"),
        (Page::Composite, "Composite"),
        (Page::Color, "Color"),
        (Page::Audio, "Audio"),
        (Page::Deliver, "Deliver"),
    ];
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Select,
    Trim,
    Blade,
}

/// What the edit commands act on. The kinds exclude each other.
#[derive(Clone, Debug, Default, PartialEq)]
pub enum Pick {
    #[default]
    None,
    Clips(Vec<Id>),
    /// One side of a cut, or both for a roll.
    Edit { clip: Id, edge: Edge, roll: bool },
    Gap(TrackRef, i64),
    Transition { clip: Id, edge: Edge },
}

pub struct View {
    /// First visible frame and pixels per frame.
    pub scroll: f64,
    pub zoom: f64,
    /// Pixels the tracks are moved up.
    pub up: f32,
    pub before_fit: Option<(f64, f64)>,
    pub fit_next: bool,
    pub width: f32,
}

pub struct Source {
    pub media: Id,
    pub player: Player,
    pub fps: Rational,
    pub frames: i64,
    pub mark_in: Option<i64>,
    /// First frame after the range.
    pub mark_out: Option<i64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Viewer {
    Source,
    Timeline,
}

pub struct Deliver {
    pub name: String,
    pub folder: PathBuf,
    pub format: Format,
    pub quality: Quality,
    /// Height, or 0 for the timeline's own size.
    pub height: u32,
    pub range_only: bool,
    /// Kilobits per second, 0 = by quality.
    pub bitrate: u32,
    pub hardware: bool,
    pub subtitles: Subtitles,
    /// LUFS, 0 = leave the sound as it is.
    pub loudness: f64,
    /// A file for every clip of the first picture track.
    pub each_clip: bool,
}

/// A question that waits for an answer; what follows a yes.
#[derive(Clone, Debug, PartialEq)]
pub enum After {
    New,
    Open(PathBuf),
    OpenDialog,
    Quit,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Dialog {
    Unsaved(After),
    Message(String, String),
    Speed { ids: Vec<Id>, percent: f64, reverse: bool, ripple: bool },
    Settings { fps: Rational, width: u32, height: u32, name: String },
    Marker { index: usize, name: String, note: String, color: [u8; 3] },
    Recover(PathBuf),
    Shortcuts,
    Preferences(usize),
    /// The list of all commands: what was typed, and the chosen line.
    Palette(String, usize),
    Rename(Renaming, String),
    Multicam { media: Vec<Id>, by: crate::nested::SyncBy },
    /// A folder of the media pool gets another name.
    Folder { old: String, new: String },
    /// Another shape for the film.
    Reframe { width: u32, height: u32, fill: bool, copy: bool },
    Loudness(f64),
    Speech { track: Option<usize>, translate: bool, letters: u32 },
    Versions(Vec<(u64, PathBuf)>),
}

/// What the rename dialog gives a name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Renaming {
    Still(Id),
    Clip(Id),
    Media(Id),
    Bus(Id),
}

enum Incoming {
    Probed(Result<MediaItem, String>, String),
    Relinked(Id, Result<MediaItem, String>),
}

/// Media dragged out of the pool, a marked part of the source, or something from the library.
#[derive(Clone, Debug, PartialEq)]
pub enum Payload {
    Media(Id),
    SourceRange(Id, i64, i64),
    Library(LibraryItem),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LibraryItem {
    /// Index into `Title::presets`.
    Title(usize),
    Solid,
    Generator(GeneratorKind),
    Adjustment,
    Composition,
    Effect(EffectKind),
    Transition(TransitionKind),
    AudioEffect(AudioFxKind),
    /// Index into `grade::looks`.
    Look(usize),
}

impl LibraryItem {
    /// How it is named in the settings; stays the same when the list grows.
    pub fn key(self) -> String {
        let group = match self {
            LibraryItem::Title(_) => "title",
            LibraryItem::Solid | LibraryItem::Generator(_) | LibraryItem::Adjustment | LibraryItem::Composition => "graphic",
            LibraryItem::Effect(_) => "effect",
            LibraryItem::Transition(_) => "transition",
            LibraryItem::AudioEffect(_) => "sound",
            LibraryItem::Look(_) => "look",
        };
        format!("{group}/{}", self.label())
    }

    pub fn label(self) -> &'static str {
        match self {
            LibraryItem::Title(i) => Title::presets().get(i).map_or("Text", |p| p.0),
            LibraryItem::Solid => "Solid Color",
            LibraryItem::Generator(g) => g.label(),
            LibraryItem::Adjustment => "Adjustment Clip",
            LibraryItem::Composition => "Composition",
            LibraryItem::AudioEffect(e) => e.label(),
            LibraryItem::Effect(e) => e.label(),
            LibraryItem::Transition(t) => t.label(),
            LibraryItem::Look(i) => yc_core::grade::looks().get(i).map_or("Look", |l| l.0),
        }
    }
}

pub struct App {
    pub ctx: egui::Context,
    pub doc: Document,
    pub prefs: Prefs,
    saved_prefs: Prefs,
    pub engines: Arc<EngineCell>,
    pub page: Page,
    pub tool: Tool,
    pub pick: Pick,
    pub snapping: bool,
    pub linked: bool,
    pub looping: bool,
    pub video_target: Option<usize>,
    pub audio_target: Option<usize>,
    pub view: View,
    pub player: Player,
    pub source: Option<Source>,
    pub viewer: Viewer,
    pub store: PcmStore,
    pub thumbs: Thumbs,
    pub textures: HashMap<String, (u64, egui::TextureHandle)>,
    pub audio: AudioOut,
    pub clipboard: Clipboard,
    pub status: Option<(String, bool, Instant)>,
    pub dialog: Option<Dialog>,
    pub jobs: Vec<Job>,
    pub deliver: Deliver,
    /// Kinds of export that are made together, by name.
    pub ticked: Vec<String>,
    pub scopes: ScopeKind,
    pub proxy: usize,
    pub search: String,
    pub pool: crate::ui::pool::PoolState,
    pub previews: crate::previews::Previews,
    /// Changes when the panels go back to their first sizes.
    pub layout_turn: u32,
    /// Scale X and Y go together in the inspector.
    pub scale_linked: bool,
    pub pauses: Option<crate::tools::PauseTool>,
    backed_up: Instant,
    pub inspector_tab: usize,
    pub color: crate::ui::color::ColorState,
    pub comp: crate::ui::composite::CompState,
    pub keyframes: crate::ui::keyframes::KeyState,
    pub vim: crate::vim::Vim,
    /// Only the picture, over the whole screen.
    pub cinema: bool,
    pub index_open: bool,
    plugins: Option<Vec<yc_render::clap::Found>>,
    /// Knobs of plug-ins, asked for once.
    pub plugin_params: HashMap<(PathBuf, String), Option<Vec<yc_render::clap::Param>>>,
    pub sound: crate::sound::SoundState,
    pub keymap: crate::commands::Keymap,
    /// The text field of the inspector gets the keyboard with the next picture.
    pub focus_text: bool,
    /// Timelines that were left to go inside a compound clip, and where the playhead was.
    pub trail: Vec<(Id, i64)>,
    /// The viewer shows all cameras of the multicam clip under the playhead.
    pub multicam_view: bool,
    pub cameras: Option<crate::ui::multicam::Cameras>,
    /// Switching the camera takes its sound along.
    pub multicam_sound: bool,
    /// Which frames are ready, and when that was looked up.
    ready: (Instant, Vec<(i64, i64)>),
    /// Full pictures of the stills grabbed in this session.
    pub references: HashMap<Id, Arc<yc_render::Picture>>,
    lut_lists: HashMap<PathBuf, (Instant, Vec<PathBuf>)>,
    pub renaming: Option<(TrackRef, String)>,
    pub drag: Option<crate::ui::timeline::Drag>,
    /// Where the playhead was when the drag began. Trims show their edge in the viewer by
    /// moving it, and put it back at the end.
    pub home: Option<i64>,
    pub fonts: Arc<Vec<String>>,
    pub pool_pick: Vec<Id>,
    pub importing: usize,
    incoming: (Sender<Incoming>, Receiver<Incoming>),
    dialogs: (Sender<FileAnswer>, Receiver<FileAnswer>),
    /// A system file dialog is open.
    pub choosing: bool,
    synced: u64,
    /// What the viewer shows apart from the project: grades off, a node's selection.
    synced_view: (bool, Option<Show>, usize, Id),
    autosaved: (u64, Instant),
    pub quit_now: bool,
    offline: HashMap<PathBuf, (bool, Instant)>,
    /// Folder for the program's own files; `None` in tests.
    pub data_dir: Option<PathBuf>,
    recovery: Option<Recovery>,
    /// Work that other sessions left behind and that was not asked about yet.
    left: Vec<Left>,
}

enum FileAnswer {
    Import(Vec<PathBuf>),
    Open(PathBuf),
    Save(PathBuf, Option<After>),
    Folder(PathBuf),
    Relink(Id, PathBuf),
    Still(PathBuf),
    Lut(PathBuf),
    LutFolder(PathBuf),
    SaveLut(PathBuf, Box<Grade>, i64),
    Then(Box<dyn FnOnce(&mut App) + Send>),
    None,
}

fn data_dir() -> Option<PathBuf> {
    let home = || std::env::var_os("HOME").map(PathBuf::from);
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        home().map(|h| h.join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).or_else(|| home().map(|h| h.join(".local/share")))
    };
    base.map(|b| b.join("yamaarcut"))
}

fn home_videos() -> PathBuf {
    let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from);
    let home = home.unwrap_or_default();
    ["Videos", "Movies"].iter().map(|d| home.join(d)).find(|p| p.is_dir()).unwrap_or(home)
}

impl App {
    pub fn new(ctx: &egui::Context, audio: AudioOut, keep_data: bool) -> Self {
        Self::with_data(ctx, audio, keep_data.then(data_dir).flatten())
    }

    /// With its own files in that folder, or without any.
    pub fn with_data(ctx: &egui::Context, audio: AudioOut, data_dir: Option<PathBuf>) -> Self {
        let prefs = match &data_dir {
            Some(d) => Prefs::load(&d.join("settings.json")),
            // Tests work the same way on every machine.
            None => Prefs { gpu: false, cache_idle: false, cache: 128, ..Prefs::default() },
        };
        theme::choose(prefs.look, prefs.accent);
        theme::apply(ctx);
        let engines = EngineCell::new(prefs.gpu, prefs.precise);
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        theme::load_fonts(ctx, &db);
        let mut fonts: Vec<String> =
            db.faces().filter_map(|f| f.families.first().map(|n| n.0.clone())).filter(|n| !n.starts_with('.')).collect();
        fonts.sort_unstable_by_key(|f| f.to_lowercase());
        fonts.dedup();
        let store = PcmStore::new();
        let doc = Document::new(Project::new("Untitled"));
        let repaint = ctx.clone();
        let notify: Arc<dyn Fn() + Send + Sync> = Arc::new(move || repaint.request_repaint());
        let player =
            Player::new(doc.project().clone(), audio.clone(), Mixer::new(store.clone()), engines.clone(), notify);
        let repaint = ctx.clone();
        let mut app = Self {
            ctx: ctx.clone(),
            saved_prefs: prefs.clone(),
            prefs,
            engines,
            page: Page::Edit,
            tool: Tool::Select,
            pick: Pick::None,
            snapping: true,
            linked: true,
            looping: false,
            video_target: Some(0),
            audio_target: Some(0),
            view: View { scroll: 0.0, zoom: 4.0, up: 0.0, before_fit: None, fit_next: false, width: 800.0 },
            player,
            source: None,
            viewer: Viewer::Timeline,
            store,
            thumbs: Thumbs::new(Box::new(move || repaint.request_repaint())),
            textures: HashMap::new(),
            audio,
            clipboard: Clipboard::default(),
            status: None,
            dialog: None,
            jobs: Vec::new(),
            deliver: Deliver {
                name: "Timeline 1".into(),
                folder: home_videos(),
                format: Format::H264,
                quality: Quality::High,
                height: 0,
                range_only: false,
                bitrate: 0,
                hardware: false,
                subtitles: Subtitles::Burn,
                loudness: 0.0,
                each_clip: false,
            },
            ticked: Vec::new(),
            scopes: ScopeKind::Parade,
            proxy: 1,
            search: String::new(),
            pool: Default::default(),
            previews: crate::previews::Previews::new(Arc::new({
                let c = ctx.clone();
                move || c.request_repaint()
            })),
            layout_turn: 0,
            scale_linked: true,
            pauses: None,
            backed_up: Instant::now(),
            inspector_tab: 0,
            color: Default::default(),
            comp: Default::default(),
            keyframes: Default::default(),
            vim: Default::default(),
            cinema: false,
            index_open: false,
            plugins: None,
            plugin_params: HashMap::new(),
            sound: Default::default(),
            keymap: Default::default(),
            focus_text: false,
            trail: Vec::new(),
            multicam_view: false,
            multicam_sound: false,
            cameras: None,
            ready: (Instant::now(), Vec::new()),
            references: HashMap::new(),
            lut_lists: HashMap::new(),
            renaming: None,
            drag: None,
            home: None,
            fonts: Arc::new(fonts),
            pool_pick: Vec::new(),
            importing: 0,
            incoming: channel(),
            dialogs: channel(),
            choosing: false,
            synced: 0,
            synced_view: Default::default(),
            autosaved: (doc.revision(), Instant::now()),
            quit_now: false,
            offline: HashMap::new(),
            left: data_dir.as_deref().map(crate::recovery::left).unwrap_or_default(),
            recovery: data_dir.as_deref().map(Recovery::new),
            data_dir,
            doc,
        };
        app.apply_prefs();
        app.ask_about_left();
        if app.data_dir.is_some() && yc_media::ffmpeg_version().is_none() {
            app.dialog = Some(Dialog::Message(
                "FFmpeg is missing".into(),
                "YamAarCut reads and writes media with FFmpeg. Install the programs ffmpeg and ffprobe \
                 (macOS: brew install ffmpeg, Linux: your package manager, Windows: winget install ffmpeg), \
                 then start YamAarCut again."
                    .into(),
            ));
        }
        app
    }

    /// Puts the settings to work; called when they change.
    pub fn apply_prefs(&mut self) {
        let p = &self.prefs;
        crate::lang::choose(p.language);
        theme::choose(p.look, p.accent);
        theme::apply(&self.ctx);
        self.ctx.set_zoom_factor(p.scale);
        self.keymap = crate::commands::Keymap::new(p.keys, &p.own_keys);
        self.engines.choose(p.gpu, p.precise);
        yc_media::set_decoding(yc_media::Decoding { hardware: p.hardware_decoding, proxies: p.use_proxies });
        self.player.set_cache(p.cache << 20, p.cache_idle);
        if let Some(s) = &self.source {
            s.player.set_cache(64 << 20, false);
        }
        let old = &self.saved_prefs;
        if (old.hardware_decoding, old.use_proxies) != (p.hardware_decoding, p.use_proxies) {
            self.player.forget_media();
        }
        if *p != self.saved_prefs {
            if let Some(d) = &self.data_dir {
                p.save(&d.join("settings.json"));
            }
            self.saved_prefs = p.clone();
        }
    }

    /// The plug-ins of this computer, looked for when they are first asked for.
    pub fn plugins(&mut self) -> Vec<yc_render::clap::Found> {
        let own = self.prefs.plugin_folders.clone();
        let usual = self.data_dir.is_some();
        self.plugins.get_or_insert_with(|| {
            let mut all = if usual { yc_render::clap::folders() } else { Vec::new() };
            all.extend(own);
            yc_render::clap::scan(&all)
        }).clone()
    }

    pub fn forget_plugins(&mut self) {
        self.plugins = None;
    }

    pub fn plugin_folder_dialog(&mut self) {
        self.ask_path(|d| d.pick_folder(), |a, p| {
            a.prefs.plugin_folders.push(p);
            a.apply_prefs();
            a.forget_plugins();
        });
    }

    pub fn t(&self) -> &Timeline {
        self.doc.project().timeline()
    }

    pub fn playhead(&self) -> i64 {
        self.player.frame()
    }

    /// Frames whose picture is ready, for the line under the ruler.
    pub fn ready_ranges(&mut self, a: i64, b: i64) -> Vec<(i64, i64)> {
        // Looking through the cache takes a moment, so it is done a few times a second.
        if self.ready.0.elapsed() > Duration::from_millis(if self.player.is_playing() { 1500 } else { 300 }) {
            self.ready = (Instant::now(), self.player.ready(a, b));
        }
        self.ready.1.clone()
    }

    pub fn say(&mut self, text: impl Into<String>) {
        self.status = Some((text.into(), false, Instant::now()));
    }

    pub fn complain(&mut self, text: impl Into<String>) {
        self.status = Some((text.into(), true, Instant::now()));
    }

    /// Runs an edit as one undo step and shows why it failed.
    pub fn edit<R>(&mut self, name: &str, f: impl FnOnce(&mut Timeline) -> EditResult<R>) -> Option<R> {
        self.edit_project(name, |p| f(p.timeline_mut()))
    }

    pub fn edit_project<R>(&mut self, name: &str, f: impl FnOnce(&mut Project) -> EditResult<R>) -> Option<R> {
        match self.doc.edit(name, f) {
            Ok(r) => Some(r),
            Err(e) => {
                self.complain(e.to_string());
                None
            }
        }
    }

    pub fn selected(&self) -> Vec<Id> {
        match &self.pick {
            Pick::Clips(v) => v.clone(),
            _ => Vec::new(),
        }
    }

    /// The clip the inspector shows: the picture of a linked pair before its sound.
    pub fn primary(&self) -> Option<(TrackRef, Arc<Clip>)> {
        let ids = self.selected();
        let mut found: Vec<_> = ids
            .iter()
            .filter_map(|i| self.t().find(*i))
            .map(|(r, i)| (r, self.t().track(r).unwrap().clips[i].clone()))
            .collect();
        found.sort_by_key(|f| (f.0.kind == TrackKind::Audio, f.1.start));
        found.into_iter().next()
    }

    /// Brings everything outside the project in line with it, once per window frame.
    pub fn sync(&mut self) {
        self.receive();
        self.finish_jobs();
        if self.prefs != self.saved_prefs {
            self.apply_prefs();
        }
        let on = self.page == Page::Color;
        let graded = if on && !self.color.timeline { crate::ui::color::clip_of(self).map_or(0, |c| c.id) } else { 0 };
        let view = (on && self.color.bypass, self.color.show.filter(|_| on), self.color.node, graded);
        let relevant = |v: &(bool, Option<Show>, usize, Id)| v.0 || v.1.is_some();
        if view != self.synced_view && (relevant(&view) || relevant(&self.synced_view)) && self.doc.revision() == self.synced {
            self.player.set_project(self.seen_project(view));
        }
        if self.doc.revision() != self.synced {
            self.synced = self.doc.revision();
            self.player.set_project(self.seen_project(view));
            let t = self.doc.project().timeline();
            let alive = |id: &Id| t.clip(*id).is_some();
            match &mut self.pick {
                Pick::Clips(v) => {
                    v.retain(alive);
                    if v.is_empty() {
                        self.pick = Pick::None;
                    }
                }
                Pick::Edit { clip, .. } if !alive(clip) => self.pick = Pick::None,
                Pick::Transition { clip, edge } => {
                    let c = t.clip(*clip);
                    let there = c.is_some_and(|c| match edge {
                        Edge::Start => c.transition_in.is_some(),
                        Edge::End => c.transition_out.is_some(),
                    });
                    if !there {
                        self.pick = Pick::None;
                    }
                }
                Pick::Gap(r, f) if t.track(*r).and_then(|t| t.gap_at(*f)).is_none() => {
                    self.pick = Pick::None
                }
                _ => {}
            }
            let (v, a) = (t.video.len(), t.audio.len());
            self.video_target = self.video_target.map(|i| i.min(v - 1));
            self.audio_target = self.audio_target.map(|i| i.min(a - 1));
            Mixer::new(self.store.clone()).prepare(self.doc.project(), t);
        }
        self.synced_view = view;
        self.player.set_loop(self.looping);
        let busy = self.player.is_playing() || self.source.as_ref().is_some_and(|s| s.player.is_playing());
        self.thumbs.pause(busy);
        self.previews.pause(busy);
        self.ask_about_left();
        self.autosave();
        if self.status.as_ref().is_some_and(|s| s.2.elapsed() > Duration::from_secs(8)) {
            self.status = None;
        }
    }

    /// The project as the viewer should show it.
    fn seen_project(&self, (bypass, show, node, clip): (bool, Option<Show>, usize, Id)) -> Arc<Project> {
        let p = self.doc.project().clone();
        if !bypass && show.is_none() {
            return p;
        }
        let mut q = (*p).clone();
        let t = q.timeline_mut();
        if bypass {
            t.grade = Grade::default();
            for c in t.video.iter_mut().flat_map(|t| &mut t.clips).filter(|c| c.is_graded()) {
                Arc::make_mut(c).grade = Grade::default();
            }
        } else if clip != 0 {
            if let Some(c) = t.clip_mut(clip) {
                c.grade.node_mut(node).show = show;
            }
        } else {
            t.grade.node_mut(node).show = show;
        }
        Arc::new(q)
    }

    // ---- files ----

    /// Asks about work that was left behind, as long as nothing in this window could get lost.
    fn ask_about_left(&mut self) {
        if let (None, false, Some(l)) = (&self.dialog, self.doc.is_modified(), self.left.first()) {
            self.dialog = Some(Dialog::Recover(l.file.clone()));
        }
    }

    /// Takes over work that was left behind. Its file goes only when this window has its own.
    pub fn recover_left(&mut self, file: &Path) {
        if !self.recover(file) {
            // It stays on the disk; another start asks again.
            return self.left.retain(|l| l.file != file);
        }
        let safe = self.recovery.as_ref().is_some_and(|r| r.keep_now(self.doc.project()));
        for l in std::mem::take(&mut self.left) {
            if l.file == file && safe {
                l.done();
            } else if l.file != file {
                self.say("Recovered. There is more unsaved work; the next window asks about it.");
            }
        }
    }

    pub fn discard_left(&mut self, file: &Path) {
        if let Some(i) = self.left.iter().position(|l| l.file == file) {
            self.left.remove(i).done();
        }
    }

    /// Keeps a copy of unsaved work that a crash cannot take.
    fn autosave(&mut self) {
        let Some(recovery) = &self.recovery else { return };
        if self.dialog.as_ref().is_some_and(|d| matches!(d, Dialog::Recover(_))) {
            return;
        }
        let (revision, at) = self.autosaved;
        if revision == self.doc.revision() || at.elapsed() < Duration::from_secs(self.prefs.autosave_seconds.max(5)) || self.doc.in_gesture() {
            return;
        }
        self.autosaved = (self.doc.revision(), Instant::now());
        // Every ten minutes of work the state goes among the earlier versions as well.
        if self.doc.is_modified() && self.backed_up.elapsed() > Duration::from_secs(600) {
            self.backed_up = Instant::now();
            self.keep_version();
        }
        if self.doc.is_modified() {
            recovery.keep(self.doc.project().clone());
        }
    }

    pub fn drop_recovery(&self) {
        if let Some(r) = &self.recovery {
            r.forget();
        }
    }

    pub fn title(&self) -> String {
        let star = if self.doc.is_modified() { " •" } else { "" };
        format!("{}{star} — {}", self.doc.project().name, APP_NAME)
    }

    fn set_document(&mut self, doc: Document) {
        self.player.pause();
        self.source = None;
        self.doc = doc;
        self.pick = Pick::None;
        self.pool_pick.clear();
        self.synced = 0;
        self.autosaved = (self.doc.revision(), Instant::now());
        self.view.fit_next = true;
        self.viewer = Viewer::Timeline;
        self.deliver.name = self.doc.project().name.clone();
        self.player.seek(0);
        self.sync();
    }

    /// Asks about unsaved work first.
    pub fn guarded(&mut self, after: After) {
        if self.doc.is_modified() {
            self.dialog = Some(Dialog::Unsaved(after));
        } else {
            self.proceed(after);
        }
    }

    pub fn proceed(&mut self, after: After) {
        match after {
            After::New => self.set_document(Document::new(Project::new("Untitled"))),
            After::Open(p) => self.open(&p),
            After::OpenDialog => {
                self.ask(|d| {
                    d.add_filter("Projects", &[PROJECT_EXT]).pick_file().map(FileAnswer::Open)
                })
            }
            After::Quit => {
                self.drop_recovery();
                self.quit_now = true;
                self.ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        }
    }

    pub fn open(&mut self, path: &Path) {
        match Document::load(path) {
            Ok(d) => {
                self.set_document(d);
                self.drop_recovery();
                self.prefs.opened(path);
                let gone = self.doc.project().media.iter().filter(|m| !m.path.exists()).count();
                if gone > 0 {
                    self.complain(format!("{gone} media files are missing. Right-click one in the Media Pool to relink it."));
                } else {
                    self.say(format!("Opened {}", path.display()));
                }
            }
            Err(e) => self.dialog = Some(Dialog::Message("The project could not be opened".into(), e)),
        }
    }

    pub fn recover(&mut self, file: &Path) -> bool {
        match Document::load(file) {
            Ok(mut d) => {
                d.path = None;
                d.mark_unsaved();
                self.set_document(d);
                self.say("Recovered the unsaved project. Save it to keep it.");
                true
            }
            Err(e) => {
                self.dialog = Some(Dialog::Message("The unsaved project is damaged".into(), e));
                false
            }
        }
    }

    pub fn save(&mut self, after: Option<After>) {
        match self.doc.path.clone() {
            Some(p) => self.save_to(&p, after),
            None => self.save_as(after),
        }
    }

    pub fn save_as(&mut self, after: Option<After>) {
        let name = format!("{}.{PROJECT_EXT}", self.doc.project().name);
        self.ask(move |d| {
            let p = d.add_filter("Project", &[PROJECT_EXT]).set_file_name(name).save_file()?;
            let p = if p.extension().is_none() { p.with_extension(PROJECT_EXT) } else { p };
            Some(FileAnswer::Save(p, after))
        });
    }

    pub fn save_to(&mut self, path: &Path, after: Option<After>) {
        match self.doc.save(path) {
            Ok(()) => {
                self.drop_recovery();
                self.keep_version();
                self.backed_up = Instant::now();
                self.prefs.opened(path);
                self.say(format!("Saved {}", path.display()));
                if let Some(a) = after {
                    self.proceed(a);
                }
            }
            Err(e) => self.dialog = Some(Dialog::Message("The project was not saved".into(), e)),
        }
    }

    /// Opens a system dialog. macOS wants it on the main thread; elsewhere the window goes on
    /// living beside it.
    /// Asks for a file beside the window, then goes on with it.
    pub fn ask_path(
        &mut self,
        f: impl FnOnce(rfd::FileDialog) -> Option<PathBuf> + Send + 'static,
        then: impl FnOnce(&mut App, PathBuf) + Send + 'static,
    ) {
        self.ask(move |d| f(d).map(|p| FileAnswer::Then(Box::new(move |a: &mut App| then(a, p)))));
    }

    fn ask(&mut self, f: impl FnOnce(rfd::FileDialog) -> Option<FileAnswer> + Send + 'static) {
        if self.choosing {
            return;
        }
        self.choosing = true;
        let (tx, ctx) = (self.dialogs.0.clone(), self.ctx.clone());
        let run = move || {
            let _ = tx.send(f(rfd::FileDialog::new()).unwrap_or(FileAnswer::None));
            ctx.request_repaint();
        };
        if cfg!(target_os = "macos") {
            run();
        } else {
            std::thread::spawn(run);
        }
    }

    pub fn import_dialog(&mut self) {
        self.ask(|d| d.set_title("Import Media").pick_files().map(FileAnswer::Import));
    }

    pub fn relink_dialog(&mut self, id: Id) {
        self.ask(move |d| d.set_title("Relink Media").pick_file().map(|p| FileAnswer::Relink(id, p)));
    }

    pub fn folder_dialog(&mut self) {
        let from = self.deliver.folder.clone();
        self.ask(move |d| d.set_directory(from).pick_folder().map(FileAnswer::Folder));
    }

    pub fn lut_dialog(&mut self) {
        self.ask(|d| d.add_filter("LUT", &["cube", "CUBE"]).pick_file().map(FileAnswer::Lut));
    }

    pub fn lut_folder_dialog(&mut self) {
        self.ask(|d| d.pick_folder().map(FileAnswer::LutFolder));
    }

    pub fn save_lut_dialog(&mut self, g: Grade, frame: i64) {
        let name = format!("{}.cube", self.t().name);
        self.ask(move |d| {
            let p = d.add_filter("LUT", &["cube"]).set_file_name(name).save_file()?;
            Some(FileAnswer::SaveLut(p, Box::new(g), frame))
        });
    }

    /// The .cube files of a folder, read again every few seconds.
    pub fn lut_files(&mut self, folder: &Path) -> Vec<PathBuf> {
        match self.lut_lists.get(folder) {
            Some((at, v)) if at.elapsed() < Duration::from_secs(4) => v.clone(),
            _ => {
                let inside = std::fs::read_dir(folder).into_iter().flatten().flatten().map(|e| e.path());
                let mut v: Vec<_> = inside.filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("cube"))).collect();
                v.sort();
                self.lut_lists.insert(folder.to_path_buf(), (Instant::now(), v.clone()));
                v
            }
        }
    }

    pub fn still_dialog(&mut self) {
        let name = format!("{} {}.png", self.t().name, self.playhead());
        self.ask(move |d| d.add_filter("PNG", &["png"]).set_file_name(name).save_file().map(FileAnswer::Still));
    }

    pub fn import(&mut self, paths: Vec<PathBuf>) {
        let mut files = Vec::new();
        for p in paths {
            if p.extension().is_some_and(|e| e == PROJECT_EXT) {
                self.guarded(After::Open(p));
                return;
            }
            if crate::exchange::is_timeline(&p) {
                self.import_timeline(p);
                continue;
            }
            if crate::exchange::is_subtitles(&p) {
                self.import_subtitles(&p);
                continue;
            }
            if p.is_dir() {
                let mut inside: Vec<_> =
                    std::fs::read_dir(&p).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.is_file()).collect();
                inside.sort();
                files.extend(inside);
            } else {
                files.push(p);
            }
        }
        self.importing += files.len();
        let (tx, ctx) = (self.incoming.0.clone(), self.ctx.clone());
        std::thread::spawn(move || {
            for f in files {
                let f = f.canonicalize().unwrap_or(f);
                let _ = tx.send(Incoming::Probed(yc_media::probe(&f), f.display().to_string()));
                ctx.request_repaint();
            }
        });
    }

    fn receive(&mut self) {
        while let Ok(a) = self.dialogs.1.try_recv() {
            self.choosing = false;
            match a {
                FileAnswer::Import(v) => self.import(v),
                FileAnswer::Open(p) => self.open(&p),
                FileAnswer::Save(p, after) => self.save_to(&p, after),
                FileAnswer::Folder(p) => self.deliver.folder = p,
                FileAnswer::Still(p) => self.save_still(&p),
                FileAnswer::Lut(p) => self.apply_lut(p),
                FileAnswer::LutFolder(p) => {
                    self.prefs.lut_folders.retain(|x| *x != p);
                    self.prefs.lut_folders.push(p);
                }
                FileAnswer::SaveLut(p, g, frame) => {
                    let Some(program) = yc_render::Program::of(&g, frame, 1920, 1080) else {
                        self.complain("This grade changes nothing");
                        continue;
                    };
                    let title = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                    let text = yc_render::Cube::bake(&title, 33, |c| program.colour(c));
                    match std::fs::write(&p, text) {
                        Ok(()) => self.say(format!("Saved {}", p.display())),
                        Err(e) => self.complain(format!("{}: {e}", p.display())),
                    }
                }
                FileAnswer::Relink(id, p) => {
                    let (tx, ctx) = (self.incoming.0.clone(), self.ctx.clone());
                    std::thread::spawn(move || {
                        let _ = tx.send(Incoming::Relinked(id, yc_media::probe(&p)));
                        ctx.request_repaint();
                    });
                }
                FileAnswer::Then(f) => f(self),
                FileAnswer::None => {}
            }
        }
        let mut new = Vec::new();
        while let Ok(i) = self.incoming.1.try_recv() {
            match i {
                Incoming::Probed(r, _name) => {
                    self.importing -= 1;
                    match r {
                        Ok(item) => new.push(item),
                        Err(e) => self.complain(e),
                    }
                }
                Incoming::Relinked(id, Ok(new)) => self.relink(id, new),
                Incoming::Relinked(_, Err(e)) => self.complain(e),
            }
        }
        if !new.is_empty() {
            let n = new.len();
            self.edit_project("Import Media", |p| {
                for m in new {
                    p.add_media(m);
                }
                Ok(())
            });
            self.say(format!("Imported {n} file{}", if n == 1 { "" } else { "s" }));
        }
    }

    fn relink(&mut self, id: Id, new: MediaItem) {
        self.relink_all(vec![(id, new)]);
    }

    /// Gives media new files. What the user noted about them stays.
    pub fn relink_all(&mut self, list: Vec<(Id, MediaItem)>) {
        self.edit_project("Relink Media", |p| {
            for (id, new) in list {
                let i = p.media.iter().position(|m| m.id == id).ok_or(EditError::NoSuchClip)?;
                let old = &p.media[i];
                if old.kind != new.kind || (old.has_audio && !new.has_audio) {
                    return Err(EditError::NotContinuous);
                }
                p.media[i] = Arc::new(MediaItem {
                    id,
                    bin: old.bin.clone(),
                    notes: old.notes.clone(),
                    rating: old.rating,
                    color: old.color,
                    markers: old.markers.clone(),
                    ..new
                });
            }
            Ok(())
        });
        self.offline.clear();
        self.player.forget_media();
    }

    /// Whether a file is gone; asks the disk at most every few seconds.
    pub fn is_offline(&mut self, path: &Path) -> bool {
        match self.offline.get(path) {
            Some((gone, at)) if at.elapsed() < Duration::from_secs(3) => *gone,
            _ => {
                let gone = !path.exists();
                self.offline.insert(path.to_path_buf(), (gone, Instant::now()));
                gone
            }
        }
    }

    fn save_still(&mut self, path: &Path) {
        let (p, frame, engine, path) = (self.doc.project().clone(), self.playhead(), self.engines.clone(), path.to_path_buf());
        self.run_job("Save Frame", path.clone(), Lane::Analysis, move |_| {
            let t = p.timeline();
            let mut r = yc_render::Renderer::new(1 << 28, engine.get()).originals_only();
            yc_render::save_png(&r.render(&p, t, frame, t.width as usize, t.height as usize), &path)?;
            Ok(Box::new(move |app| app.say(format!("Saved {}", path.display()))))
        });
    }

    // ---- transport ----

    pub fn active_player(&self) -> &Player {
        match (&self.source, self.viewer) {
            (Some(s), Viewer::Source) => &s.player,
            _ => &self.player,
        }
    }

    pub fn pause_all(&self) {
        self.player.pause();
        if let Some(s) = &self.source {
            s.player.pause();
        }
    }

    pub fn toggle_play(&mut self, rate: f64) {
        let was = self.active_player().is_playing();
        self.pause_all();
        if !was {
            let range = match self.viewer {
                Viewer::Timeline if self.looping => self.t().marked_range(),
                _ => None,
            };
            self.active_player().play(rate, range);
        }
    }

    /// J and L: each press doubles the speed, the other direction starts over at normal speed.
    pub fn shuttle(&mut self, direction: f64) {
        let now = self.active_player().rate();
        let rate = if now * direction > 0.0 { (now * 2.0).clamp(-8.0, 8.0) } else { direction };
        self.pause_all();
        self.active_player().play(rate, None);
    }

    pub fn go(&mut self, frame: i64) {
        self.pause_all();
        match (&self.source, self.viewer) {
            (Some(s), Viewer::Source) => s.player.seek(frame.clamp(0, s.frames - 1)),
            _ => {
                self.player.seek(frame);
                self.reveal(frame);
            }
        }
    }

    pub fn step(&mut self, by: i64) {
        let f = self.active_player().frame();
        self.go(f + by);
    }

    pub fn second(&self) -> i64 {
        match (&self.source, self.viewer) {
            (Some(s), Viewer::Source) => s.fps.timecode_base(),
            _ => self.t().fps.timecode_base(),
        }
    }

    pub fn go_edit(&mut self, forward: bool) {
        let f = self.playhead();
        let v = self.t().edit_points();
        let to = if forward { v.into_iter().find(|p| *p > f) } else { v.into_iter().rev().find(|p| *p < f) };
        if let Some(to) = to {
            self.viewer = Viewer::Timeline;
            self.go(to);
        }
    }

    pub fn go_marker(&mut self, forward: bool) {
        let f = self.playhead();
        let mut v = self.t().markers.iter().map(|m| m.frame);
        let to = if forward { v.find(|p| *p > f) } else { v.rfind(|p| *p < f) };
        if let Some(to) = to {
            self.go(to);
        }
    }

    /// Scrolls the timeline so that a frame is visible.
    pub fn reveal(&mut self, frame: i64) {
        let span = self.view.width as f64 / self.view.zoom;
        let x = frame as f64 - self.view.scroll;
        if x < 0.0 || x > span * 0.98 {
            self.view.scroll = (frame as f64 - span * 0.1).max(0.0);
        }
    }

    // ---- source viewer ----

    pub fn load_source(&mut self, media: Id) {
        let Some(item) = self.doc.project().media_item(media).cloned() else { return };
        self.pause_all();
        if self.source.as_ref().is_some_and(|s| s.media == media) {
            self.viewer = Viewer::Source;
            return;
        }
        // The source plays as a small timeline of its own.
        let fps = if item.kind == MediaKind::Video { item.fps } else { self.t().fps };
        let mut p = Project::new("source");
        let (w, h) = if item.has_video() { (item.width, item.height) } else { (1920, 1080) };
        p.timelines[0] = Timeline::new(1, item.name.clone(), fps, w.max(16), h.max(16));
        let id = p.add_media((*item).clone());
        let still = (self.prefs.still_seconds * fps.as_f64()) as i64;
        let clips = p.make_clips(id, None, still);
        let t = p.timeline_mut();
        let placed = t.source_edit(clips, SourceEdit::Overwrite, Some(0), Some(0), 0);
        let frames = placed.map(|r| r.1).unwrap_or(1).max(1);
        Mixer::new(self.store.clone()).prepare(&p, p.timeline());
        let repaint = self.ctx.clone();
        let player = Player::new(
            Arc::new(p),
            self.audio.clone(),
            Mixer::new(self.store.clone()),
            self.engines.clone(),
            Arc::new(move || repaint.request_repaint()),
        );
        player.set_cache(64 << 20, false);
        self.textures.remove("source");
        self.source = Some(Source { media, player, fps, frames, mark_in: None, mark_out: None });
        self.viewer = Viewer::Source;
    }

    fn source_range(&self) -> Option<(i64, i64)> {
        let s = self.source.as_ref()?;
        let (a, b) = (s.mark_in.unwrap_or(0), s.mark_out.unwrap_or(s.frames));
        (a < b).then(|| (s.fps.frames_to_us(a), s.fps.frames_to_us(b)))
    }

    pub fn source_payload(&self) -> Option<Payload> {
        let (a, b) = self.source_range()?;
        Some(Payload::SourceRange(self.source.as_ref()?.media, a, b))
    }

    /// The first clip decides the size and rate of an empty timeline.
    fn adopt_format(p: &mut Project, media: Id) {
        let Some(m) = p.media_item(media).cloned() else { return };
        let t = p.timeline_mut();
        if t.duration() == 0 && m.kind == MediaKind::Video {
            t.fps = m.fps;
            // A shape that was chosen for the empty film stays.
            if ![(1080, 1920), (1080, 1080), (1080, 1350)].contains(&(t.width, t.height)) {
                (t.width, t.height) = ((m.width.max(16) + 1) & !1, (m.height.max(16) + 1) & !1);
            }
            t.start_timecode = 3600 * t.fps.timecode_base();
        }
    }

    /// Exchanges the chosen clip, and what is linked to it, with its neighbour.
    pub fn swap(&mut self, next: bool) {
        let (t, linked) = (self.t(), self.linked);
        let mut ids = self.selected();
        // Of clips that belong together the picture leads; of several the one in front goes first.
        ids.sort_by_key(|i| t.find(*i).map(|(r, k)| (r.kind != TrackKind::Video, t.track(r).unwrap().clips[k].start * if next { -1 } else { 1 })));
        let mut seen = std::collections::HashSet::new();
        ids.retain(|i| {
            let new = !seen.contains(i);
            seen.extend(self.with_links(&[*i]));
            new
        });
        let name = if next { "Swap with Next" } else { "Swap with Previous" };
        self.edit(name, |t| {
            if ids.is_empty() {
                return Err(EditError::NothingSelected);
            }
            ids.iter().try_for_each(|i| t.swap_with(*i, next, linked))
        });
    }

    pub fn go_page(&mut self, page: Page) {
        self.page = page;
        self.viewer = Viewer::Timeline;
    }

    pub fn reset_layout(&mut self) {
        let shelf = self.prefs.layout.shelf;
        self.prefs.layout = crate::prefs::Layout { shelf, ..Default::default() };
        self.layout_turn += 1;
        self.keyframes.open = false;
    }

    pub fn still_frames(&self, p: &Project) -> i64 {
        (self.prefs.still_seconds * p.timeline().fps.as_f64()).round().max(1.0) as i64
    }

    pub fn source_edit(&mut self, mode: SourceEdit) {
        let from_pool = self.pool_pick.first().copied();
        let (media, range) = match (&self.source, from_pool) {
            (Some(s), _) => (s.media, self.source_range()),
            (None, Some(m)) => (m, None),
            _ => return self.complain("Double-click a clip in the Media Pool first"),
        };
        self.place(vec![(media, range)], mode, None);
    }

    /// Puts media on the target tracks, one after the other, as one undo step.
    pub fn place(&mut self, media: Vec<(Id, Option<(i64, i64)>)>, mode: SourceEdit, at: Option<i64>) {
        let (v, a) = (self.video_target, self.audio_target);
        // A place chosen with the mouse counts more than the marks.
        let chosen = at.is_some();
        let at = at.unwrap_or_else(|| self.playhead());
        let name = match mode {
            SourceEdit::Insert => "Insert",
            SourceEdit::Overwrite => "Overwrite",
            SourceEdit::Replace => "Replace",
            SourceEdit::PlaceOnTop => "Place on Top",
            SourceEdit::Append => "Append at End",
            SourceEdit::FitToFill => "Fit to Fill",
            SourceEdit::RippleOverwrite => "Ripple Overwrite",
        };
        let seconds = self.prefs.still_seconds;
        let empty = self.t().duration() == 0;
        let done = self.edit_project(name, |p| {
            let (mut ids, mut at) = (Vec::new(), at);
            let marks = (p.timeline().mark_in, p.timeline().mark_out);
            if chosen {
                (p.timeline_mut().mark_in, p.timeline_mut().mark_out) = (None, None);
            }
            for (m, range) in media {
                Self::adopt_format(p, m);
                let still = (seconds * p.timeline().fps.as_f64()).round().max(1.0) as i64;
                let clips = p.make_clips(m, range, still);
                let (new, end) = p.timeline_mut().source_edit(clips, mode, v, a, at)?;
                ids.extend(new);
                at = end;
            }
            if chosen {
                (p.timeline_mut().mark_in, p.timeline_mut().mark_out) = marks;
            }
            Ok((ids, at))
        });
        if let Some((ids, end)) = done {
            self.pick = Pick::Clips(ids);
            self.sync();
            self.viewer = Viewer::Timeline;
            self.go(end);
            if empty {
                self.view.fit_next = true;
                let t = self.t();
                let text = format!("Timeline set to {}x{}, {} fps", t.width, t.height, t.fps.label());
                self.say(text);
            }
        }
    }

    pub fn add_library(&mut self, item: LibraryItem) {
        match item {
            LibraryItem::Effect(kind) => {
                let ids = self.selected();
                if ids.is_empty() {
                    return self.complain("Select a clip first");
                }
                self.add_effect(&ids, kind);
            }
            LibraryItem::Transition(kind) => self.add_transition(kind),
            LibraryItem::AudioEffect(kind) => {
                let ids = self.selected();
                self.add_audio_effect(&ids, kind);
            }
            LibraryItem::Look(i) => match crate::ui::color::clip_of(self) {
                Some(c) => self.add_look(&[c.id], i),
                None => self.complain("Select a clip first"),
            },
            _ => {
                let at = self.playhead();
                self.place_generator(item, None, at);
            }
        }
    }

    pub fn add_effect(&mut self, ids: &[Id], kind: EffectKind) {
        let ids: Vec<Id> = ids
            .iter()
            .copied()
            .filter(|i| self.t().find(*i).is_some_and(|f| f.0.kind == TrackKind::Video))
            .collect();
        if ids.is_empty() {
            return self.complain("This effect needs a video clip");
        }
        self.edit(&format!("Add {}", kind.label()), |t| {
            for id in &ids {
                t.clip_mut(*id).ok_or(EditError::NoSuchClip)?.effects.push(Effect::new(kind));
            }
            Ok(())
        });
        self.pick = Pick::Clips(ids);
        self.inspector_tab = 2;
    }

    /// Puts a finished look on clips, as a node of its own after what is there.
    pub fn add_look(&mut self, ids: &[Id], look: usize) {
        let Some((name, g)) = yc_core::grade::looks().into_iter().nth(look) else { return };
        crate::ui::inspector::change(self, &format!("Look {name}"), ids, false, |c| {
            let x = &mut c.grade;
            let id = x.nodes.iter().map(|n| n.id).max().unwrap_or(0) + 1;
            x.nodes.push(GradeNode { id, label: name.into(), ..g.nodes[0].clone() });
        });
    }

    pub fn add_audio_effect(&mut self, ids: &[Id], kind: AudioFxKind) {
        let ids = self.with_links(ids);
        let ids: Vec<Id> =
            ids.into_iter().filter(|i| self.t().find(*i).is_some_and(|f| f.0.kind == TrackKind::Audio)).collect();
        if ids.is_empty() {
            return self.complain("This effect needs a clip with sound");
        }
        self.edit(&format!("Add {}", kind.label()), |t| {
            for id in &ids {
                t.clip_mut(*id).ok_or(EditError::NoSuchClip)?.audio_fx.push(AudioFx::new(kind));
            }
            Ok(())
        });
        self.pick = Pick::Clips(ids);
        self.inspector_tab = 1;
    }

    pub fn place_generator(&mut self, item: LibraryItem, track: Option<TrackRef>, at: i64) {
        let len = self.still_frames(self.doc.project());
        let scale = self.t().height as f32 / 1080.0;
        let title = |mut t: Title| {
            t.size *= scale;
            ClipKind::Title(t)
        };
        let kind = match item {
            LibraryItem::Title(i) => title(Title::presets().into_iter().nth(i).map(|p| p.1).unwrap_or_default()),
            LibraryItem::Solid => ClipKind::Solid([40, 60, 110]),
            LibraryItem::Generator(g) => ClipKind::Generator(Generator::new(g)),
            LibraryItem::Composition => ClipKind::Composition,
            _ => ClipKind::Adjustment,
        };
        let mut clip = Clip::new(kind, item.label(), at, len);
        if item == LibraryItem::Composition {
            clip.comp = Some(Arc::new(Comp::for_clip(false)));
        }
        let v = self.video_target;
        let ids = self.edit(&format!("Add {}", item.label()), |t| match track {
            Some(r) => {
                while t.track(r).is_none() {
                    t.add_track(r.kind, None);
                }
                t.overwrite(vec![(r, clip)])
            }
            None => {
                let c = vec![(TrackKind::Video, clip)];
                Ok(t.source_edit(c, SourceEdit::PlaceOnTop, v.or(Some(0)), None, at)?.0)
            }
        });
        if let Some(ids) = ids {
            self.pick = Pick::Clips(ids);
            self.inspector_tab = 0;
        }
    }

    // ---- editing commands ----

    pub fn with_links(&self, ids: &[Id]) -> Vec<Id> {
        if self.linked { self.t().with_linked(ids) } else { ids.to_vec() }
    }

    pub fn blade(&mut self) {
        let at = self.playhead();
        let sel = self.selected();
        let ids = if sel.is_empty() { self.t().clips_at(at) } else { sel };
        if self.edit("Split", |t| t.split(&ids, at)).is_some_and(|v| v.is_empty()) {
            self.say("There is no clip to split under the playhead");
        }
    }

    /// Backspace: leaves a gap. Delete: closes it.
    pub fn delete(&mut self, ripple: bool) {
        match self.pick.clone() {
            Pick::Clips(ids) => {
                self.edit(if ripple { "Ripple Delete" } else { "Delete" }, |t| {
                    if ripple { t.ripple_delete(&ids) } else { t.delete(&ids) }
                });
            }
            Pick::Gap(r, f) => {
                self.edit("Close Gap", |t| t.close_gap(r, f));
            }
            Pick::Transition { clip, edge } => {
                self.edit("Remove Transition", |t| t.remove_transition(clip, edge));
            }
            _ => match self.t().marked_range() {
                Some((a, b)) if ripple => {
                    let p = self.playhead();
                    if self.edit("Extract", |t| t.extract_range(a, b)).is_some() {
                        self.player.seek(if p >= b { p - (b - a) } else { p.min(a) });
                    }
                }
                Some((a, b)) => drop(self.edit("Lift", |t| t.lift_range(a, b))),
                None => self.say("Nothing is selected"),
            },
        }
    }

    pub fn copy(&mut self, cut: bool) {
        let ids = self.selected();
        if ids.is_empty() {
            return;
        }
        self.clipboard = self.t().copy(&ids);
        if cut {
            self.edit("Cut", |t| t.delete(&ids));
        }
    }

    pub fn paste(&mut self, insert: bool) {
        if self.clipboard.clips.is_empty() {
            return;
        }
        let (at, board) = (self.playhead(), self.clipboard.clone());
        if let Some((ids, end)) = self.edit("Paste", |t| t.paste(&board, at, insert)) {
            self.pick = Pick::Clips(ids);
            self.sync();
            self.go(end);
        }
    }

    /// Gives the selected clips the look (and sound settings) of the copied one.
    pub fn paste_attributes(&mut self) {
        let ids = self.selected();
        let from = |k: TrackKind| self.clipboard.clips.iter().find(|c| c.0 == k).map(|c| c.2.clone());
        let (v, a) = (from(TrackKind::Video), from(TrackKind::Audio));
        if ids.is_empty() || (v.is_none() && a.is_none()) {
            return self.complain("Copy a clip, then select the clips that should look like it");
        }
        self.edit("Paste Attributes", |t| {
            for id in &ids {
                let kind = t.find(*id).ok_or(EditError::NoSuchClip)?.0.kind;
                let Some(src) = (if kind == TrackKind::Video { &v } else { &a }) else { continue };
                let c = t.clip_mut(*id).unwrap();
                // The speed belongs to the clip's length, not to its look.
                c.params.copy_from(&src.params, |p| p.info().group != ParamGroup::Time);
                if kind == TrackKind::Video {
                    c.grade = src.grade.clone();
                    c.effects = src.effects.clone();
                    c.blend = src.blend;
                    (c.flip_h, c.flip_v) = (src.flip_h, src.flip_v);
                    c.zoom_move = src.zoom_move;
                } else {
                    c.audio_fx = src.audio_fx.clone();
                }
            }
            Ok(())
        });
    }

    /// The edit point commands act on: the selected one, else the cut nearest the playhead.
    fn target_edits(&self) -> Vec<(Id, Edge)> {
        match &self.pick {
            Pick::Edit { clip, edge, .. } => return vec![(*clip, *edge)],
            Pick::Clips(v) => {
                return v
                    .iter()
                    .filter(|i| self.t().find(**i).is_some_and(|f| f.0.kind == TrackKind::Video) || v.len() == 1)
                    .flat_map(|i| [(*i, Edge::Start), (*i, Edge::End)])
                    .collect()
            }
            _ => {}
        }
        let at = self.playhead();
        let tracks = self.t().video.iter().filter(|t| t.auto_select && !t.locked);
        tracks
            .flat_map(|t| t.clips.iter().flat_map(|c| [(c.id, Edge::Start, c.start), (c.id, Edge::End, c.end())]))
            .min_by_key(|e| (e.2 - at).abs())
            .map(|e| vec![(e.0, e.1)])
            .unwrap_or_default()
    }

    pub fn add_transition(&mut self, kind: TransitionKind) {
        let edits = self.target_edits();
        self.add_transitions_at(edits, kind);
    }

    pub fn add_transitions_at(&mut self, edits: Vec<(Id, Edge)>, kind: TransitionKind) {
        if edits.is_empty() {
            return self.complain("There is no cut to put a transition on");
        }
        let (linked, frames) = (self.linked, self.prefs.transition_frames);
        let done = self.edit(&format!("Add {}", kind.label()), |t| {
            let len = if frames > 0 { frames } else { t.fps.timecode_base() };
            let (mut made, mut last) = (None, Err(EditError::NoHandles));
            for (id, edge) in &edits {
                // The sound of a pair fades along with its picture.
                for i in t.trim_group(*id, *edge, linked) {
                    let r = t.set_transition(i, *edge, kind, len);
                    if i == *id {
                        if let Ok(owner) = r {
                            let edge = if owner == i { *edge } else { Edge::Start };
                            made = made.or(Some((owner, edge)));
                        }
                        last = r.map(|_| ());
                    }
                }
            }
            made.ok_or(last.err().unwrap_or(EditError::NoHandles))
        });
        if let Some((clip, edge)) = done {
            self.pick = Pick::Transition { clip, edge };
        }
    }

    /// Trims the clips under the playhead (or the selected ones) to it.
    pub fn trim_to_playhead(&mut self, edge: Edge, ripple: bool) {
        let at = self.playhead();
        let sel = self.selected();
        let under = |ids: Vec<Id>| -> Vec<Id> {
            ids.into_iter().filter(|i| self.t().clip(*i).is_some_and(|c| c.start < at && at < c.end())).collect()
        };
        let mut ids = under(sel);
        if ids.is_empty() {
            ids = self.t().clips_at(at).into_iter().filter(|i| self.t().clip(*i).is_some_and(|c| c.start < at)).collect();
        }
        ids = under(self.with_links(&ids));
        if ids.is_empty() {
            return self.say("There is no clip to trim under the playhead");
        }
        let start = ids.iter().filter_map(|i| self.t().clip(*i)).map(|c| c.start).min().unwrap();
        let ok = self.edit(if ripple { "Ripple Trim" } else { "Trim" }, |t| {
            // Clips whose edges lie together are trimmed together.
            let place = |t: &Timeline, i: Id| t.clip(i).map(|c| if edge == Edge::Start { c.start } else { c.end() });
            while let Some(first) = ids.first().copied() {
                let at_edge = place(t, first);
                let (group, rest): (Vec<Id>, Vec<Id>) = ids.iter().partition(|i| place(t, **i) == at_edge);
                t.trim(&group, edge, at - at_edge.unwrap_or(at), ripple)?;
                ids = rest;
            }
            Ok(())
        });
        if ok.is_some() && ripple && edge == Edge::Start {
            self.sync();
            self.go(start);
        }
    }

    /// , and . : moves clips, or trims the selected edit point.
    pub fn nudge(&mut self, by: i64) {
        let ripple = self.tool == Tool::Trim;
        match self.pick.clone() {
            Pick::Edit { clip, edge, roll } => {
                let group = self.t().trim_group(clip, edge, self.linked);
                self.edit("Trim", |t| if roll { t.roll(&group, by) } else { t.trim(&group, edge, by, ripple) });
            }
            Pick::Clips(ids) if self.tool == Tool::Trim => {
                self.edit("Slip", |t| t.slip(&ids, -by));
            }
            Pick::Clips(ids) => {
                self.edit("Nudge", |t| t.move_clips(&ids, by, 0, TrackKind::Video, false));
            }
            _ => {}
        }
    }

    pub fn extend_edit(&mut self) {
        let at = self.playhead();
        let Pick::Edit { clip, edge, roll } = self.pick.clone() else {
            return self.complain("Select an edit point first");
        };
        let Some(c) = self.t().clip(clip) else { return };
        let by = at - if edge == Edge::Start { c.start } else { c.end() };
        let group = self.t().trim_group(clip, edge, self.linked);
        let ripple = self.tool == Tool::Trim;
        self.edit("Extend Edit", |t| if roll { t.roll(&group, by) } else { t.trim(&group, edge, by, ripple) });
    }

    pub fn join(&mut self) {
        let ids = self.selected();
        let pairs: Vec<(Id, Id)> = match self.pick.clone() {
            Pick::Edit { clip, edge, .. } => self
                .t()
                .trim_group(clip, edge, self.linked)
                .into_iter()
                .filter_map(|i| {
                    let (r, n) = self.t().find(i)?;
                    let c = &self.t().track(r)?.clips;
                    if edge == Edge::End { Some((i, c.get(n + 1)?.id)) } else { Some((c.get(n.checked_sub(1)?)?.id, i)) }
                })
                .collect(),
            _ => self
                .t()
                .all_tracks()
                .flat_map(|t| t.clips.windows(2))
                .filter(|w| ids.contains(&w[0].id) && ids.contains(&w[1].id))
                .map(|w| (w[0].id, w[1].id))
                .collect(),
        };
        if pairs.is_empty() {
            return self.complain("Select two clips that touch, or the cut between them");
        }
        self.edit("Join Clips", |t| {
            // From the right, so the left clip of the next pair still has its id.
            pairs.iter().rev().try_for_each(|(a, b)| t.join(*a, *b))
        });
    }

    pub fn toggle_enabled(&mut self) {
        let ids = self.selected();
        self.edit("Enable / Disable Clip", |t| {
            let on = ids.iter().filter_map(|i| t.clip(*i)).any(|c| !c.enabled);
            for i in &ids {
                if let Some(c) = t.clip_mut(*i) {
                    c.enabled = on;
                }
            }
            Ok(())
        });
    }

    pub fn toggle_link(&mut self) {
        let ids = self.selected();
        let linked = ids.iter().filter_map(|i| self.t().clip(*i)).any(|c| c.link != 0);
        self.edit(if linked { "Unlink Clips" } else { "Link Clips" }, |t| {
            if linked { t.unlink(&ids) } else { t.link(&ids) }
        });
    }

    pub fn move_tracks(&mut self, up: bool) {
        let ids = self.selected();
        let Some((r, _)) = self.primary() else { return };
        // V2 is above V1, A2 is below A1.
        let by = if (r.kind == TrackKind::Video) == up { 1 } else { -1 };
        let last = self.t().tracks(r.kind).len() as i64;
        let fits = ids.iter().filter_map(|i| self.t().find(*i)).filter(|f| f.0.kind == r.kind).all(|f| {
            (0..last).contains(&(f.0.index as i64 + by))
        });
        if fits {
            self.edit("Move to Track", |t| t.move_clips(&ids, 0, by, r.kind, false));
        }
    }

    pub fn select_all(&mut self) {
        let ids: Vec<Id> =
            self.t().all_tracks().filter(|t| !t.locked).flat_map(|t| t.clips.iter().map(|c| c.id)).collect();
        self.pick = if ids.is_empty() { Pick::None } else { Pick::Clips(ids) };
    }

    pub fn select_from_playhead(&mut self, forward: bool) {
        let at = self.playhead();
        let tracks = self.t().all_tracks().filter(|t| t.auto_select && !t.locked);
        let ids: Vec<Id> = tracks
            .flat_map(|t| t.clips.iter())
            .filter(|c| if forward { c.end() > at } else { c.start < at })
            .map(|c| c.id)
            .collect();
        self.pick = if ids.is_empty() { Pick::None } else { Pick::Clips(ids) };
    }

    /// V: the edit point nearest to the playhead, both sides at a cut.
    pub fn select_edit(&mut self) {
        let old = std::mem::take(&mut self.pick);
        let Some((id, edge)) = self.target_edits().into_iter().next() else {
            self.pick = old;
            return;
        };
        let (r, i) = self.t().find(id).unwrap();
        let clips = &self.t().track(r).unwrap().clips;
        self.pick = match edge {
            Edge::End => {
                let cut = clips.get(i + 1).is_some_and(|n| n.start == clips[i].end());
                Pick::Edit { clip: id, edge, roll: cut }
            }
            Edge::Start if i > 0 && clips[i - 1].end() == clips[i].start => {
                Pick::Edit { clip: clips[i - 1].id, edge: Edge::End, roll: true }
            }
            Edge::Start => Pick::Edit { clip: id, edge, roll: false },
        };
    }

    /// U: outgoing side, both, incoming side.
    pub fn cycle_edit(&mut self) {
        let Pick::Edit { clip, edge, roll } = self.pick.clone() else { return };
        let Some((r, i)) = self.t().find(clip) else { return };
        let clips = &self.t().track(r).unwrap().clips;
        self.pick = match (edge, roll) {
            (Edge::End, true) => match clips.get(i + 1) {
                Some(n) => Pick::Edit { clip: n.id, edge: Edge::Start, roll: false },
                None => return,
            },
            (Edge::Start, _) if i > 0 && clips[i - 1].end() == clips[i].start => {
                Pick::Edit { clip: clips[i - 1].id, edge: Edge::End, roll: false }
            }
            (Edge::End, false) if clips.get(i + 1).is_some_and(|n| n.start == clips[i].end()) => {
                Pick::Edit { clip, edge, roll: true }
            }
            _ => return,
        };
    }

    // ---- marks ----

    /// I and O. The out mark includes the frame under the playhead; a mark on the wrong side
    /// of the other one clears that one.
    pub fn mark(&mut self, edge: Edge) {
        let f = self.active_player().frame();
        let set = |a: &mut Option<i64>, b: &mut Option<i64>| match edge {
            Edge::Start => {
                *a = Some(f);
                *b = b.filter(|b| *b > f);
            }
            Edge::End => {
                *b = Some(f + 1);
                *a = a.filter(|a| *a <= f);
            }
        };
        if let (Some(s), Viewer::Source) = (&mut self.source, self.viewer) {
            set(&mut s.mark_in, &mut s.mark_out);
        } else {
            self.edit(if edge == Edge::Start { "Mark In" } else { "Mark Out" }, |t| {
                set(&mut t.mark_in, &mut t.mark_out);
                Ok(())
            });
        }
    }

    pub fn clear_marks(&mut self, a: bool, b: bool) {
        let clear = |x: &mut Option<i64>, y: &mut Option<i64>| {
            *x = x.filter(|_| !a);
            *y = y.filter(|_| !b);
        };
        if let (Some(s), Viewer::Source) = (&mut self.source, self.viewer) {
            clear(&mut s.mark_in, &mut s.mark_out);
        } else {
            self.edit("Clear Marks", |t| {
                clear(&mut t.mark_in, &mut t.mark_out);
                Ok(())
            });
        }
    }

    /// X marks the clip under the playhead, or the selected clips.
    pub fn mark_clip(&mut self) {
        let at = self.playhead();
        let mut ids = self.selected();
        if ids.is_empty() {
            ids = self.t().clips_at(at).into_iter().take(1).collect();
        }
        let spans: Vec<_> = ids.iter().filter_map(|i| self.t().clip(*i)).map(|c| (c.start, c.end())).collect();
        let (Some(a), Some(b)) = (spans.iter().map(|s| s.0).min(), spans.iter().map(|s| s.1).max()) else { return };
        self.edit("Mark Clip", |t| {
            (t.mark_in, t.mark_out) = (Some(a), Some(b));
            Ok(())
        });
    }

    pub fn toggle_marker(&mut self) {
        let f = self.playhead();
        self.edit("Marker", |t| {
            t.toggle_marker(f, theme::MARKER_COLORS[0]);
            Ok(())
        });
    }

    // ---- zoom ----

    pub fn zoom_by(&mut self, k: f64, anchor: Option<f64>) {
        let v = &mut self.view;
        let span = v.width as f64 / v.zoom;
        let play = self.player.frame() as f64;
        let anchor = anchor.unwrap_or(if (v.scroll..v.scroll + span).contains(&play) { play } else { v.scroll + span / 2.0 });
        let new = (v.zoom * k).clamp(0.0005, 48.0);
        v.scroll = (anchor - (anchor - v.scroll) * v.zoom / new).max(0.0);
        v.zoom = new;
        v.before_fit = None;
    }

    /// Shift+Z: the whole timeline, and back.
    pub fn zoom_fit(&mut self) {
        if let Some((s, z)) = self.view.before_fit.take() {
            (self.view.scroll, self.view.zoom) = (s, z);
        } else {
            let old = (self.view.scroll, self.view.zoom);
            self.fit();
            self.view.before_fit = Some(old);
        }
    }

    pub fn fit(&mut self) {
        let len = self.t().duration().max(self.t().fps.timecode_base() * 10) as f64;
        self.view.zoom = (self.view.width as f64 * 0.95 / len).clamp(0.0005, 48.0);
        self.view.scroll = 0.0;
        self.view.before_fit = None;
    }

    // ---- timelines ----

    pub fn open_settings(&mut self) {
        let t = self.t();
        self.dialog = Some(Dialog::Settings { fps: t.fps, width: t.width, height: t.height, name: t.name.clone() });
    }

    pub fn new_timeline(&mut self) {
        let old = self.t().clone();
        self.edit_project("New Timeline", |p| {
            let id = p.new_id();
            let name = (1..).map(|n| format!("Timeline {n}")).find(|n| p.timelines.iter().all(|t| t.name != *n)).unwrap();
            p.timelines.push(Timeline::new(id, name, old.fps, old.width, old.height));
            p.active = p.timelines.len() - 1;
            Ok(())
        });
        self.after_switch();
    }

    pub fn duplicate_timeline(&mut self) {
        self.edit_project("Duplicate Timeline", |p| {
            let mut t = p.timeline().clone();
            t.id = p.new_id();
            t.name += " copy";
            p.timelines.push(t);
            p.active = p.timelines.len() - 1;
            Ok(())
        });
        self.after_switch();
    }

    pub fn delete_timeline(&mut self) {
        self.edit_project("Delete Timeline", |p| {
            if p.timelines.len() < 2 {
                return Err(EditError::LastTrack);
            }
            p.timelines.remove(p.active);
            p.active = p.active.min(p.timelines.len() - 1);
            Ok(())
        });
        self.after_switch();
    }

    pub fn switch_timeline(&mut self, i: usize) {
        self.doc.set_active(i);
        self.after_switch();
    }

    pub fn after_switch(&mut self) {
        self.trail.clear();
        self.pause_all();
        self.pick = Pick::None;
        self.sync();
        self.player.seek(0);
        self.view.fit_next = true;
    }

    // ---- export ----

    pub fn export_size(&self) -> (u32, u32) {
        let t = self.t();
        match self.deliver.height {
            0 => (t.width & !1, t.height & !1),
            h => (((t.width as f64 * h as f64 / t.height as f64) / 2.0).round() as u32 * 2, h & !1),
        }
    }

    pub fn start_export(&mut self) {
        let p = self.doc.project().clone();
        let t = p.timeline();
        let whole = match t.marked_range() {
            Some(r) if self.deliver.range_only => r,
            _ => (0, t.duration()),
        };
        if whole.0 >= whole.1 {
            return self.complain("The timeline is empty");
        }
        let clean = |s: &str| -> String {
            s.trim().chars().map(|c| if "/\\:*?\"<>|".contains(c) { '-' } else { c }).collect()
        };
        let name = clean(&self.deliver.name);
        if name.is_empty() {
            return self.complain("Give the file a name first");
        }
        let mut parts = vec![(name.clone(), whole)];
        if self.deliver.each_clip {
            let clips = t.video.first().into_iter().flat_map(|t| &t.clips).filter(|c| c.end() > whole.0 && c.start < whole.1);
            parts = clips
                .enumerate()
                .map(|(i, c)| (format!("{name} {:03} {}", i + 1, clean(&c.name)), (c.start.max(whole.0), c.end().min(whole.1))))
                .collect();
        }
        self.pause_all();
        for (name, range) in parts {
            self.export_one(&p, &name, range);
        }
    }

    /// Exports the same film as several kinds, one after the other. The settings at the right
    /// stay as they are.
    pub fn export_kinds(&mut self, kinds: &[crate::ui::deliver::Kept]) {
        let d = &self.deliver;
        let old = (d.name.clone(), d.format, d.quality, d.height, d.bitrate, d.loudness);
        for k in kinds {
            k.put(self);
            self.deliver.name = format!("{} - {}", old.0, k.name);
            self.start_export();
        }
        let d = &mut self.deliver;
        (d.name, d.format, d.quality, d.height, d.bitrate, d.loudness) = old;
    }

    fn export_one(&mut self, p: &Arc<Project>, name: &str, range: (i64, i64)) {
        let d = &self.deliver;
        let running = |p: &Path| self.jobs.iter().any(|j| j.path == p && j.is_running());
        // A file that is there already is never replaced silently.
        let end = if d.format.is_sequence() { String::new() } else { format!(".{}", d.format.extension()) };
        let path = (1..)
            .map(|n| if n == 1 { name.to_string() } else { format!("{name} {n}") })
            .map(|n| d.folder.join(format!("{n}{end}")))
            .find(|p| !p.exists() && !running(p))
            .unwrap();
        let mut s = ExportSettings::new(path.clone(), d.format, self.export_size(), range);
        s.quality = d.quality;
        s.bitrate = Some(d.bitrate).filter(|b| *b > 0);
        s.hardware = d.hardware;
        s.subtitles = d.subtitles;
        s.loudness = Some(d.loudness).filter(|l| *l < 0.0);
        let shown = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let (store, engines, p, active) = (self.store.clone(), self.engines.clone(), p.clone(), p.active);
        self.run_job(shown, path, Lane::Export, move |c| {
            let r = yc_render::export(&p, active, &s, &store, &engines.get(), &c.cancel, |Progress { done, total }| c.progress(done, total))
                .map_err(|e: ExportError| e.to_string())?;
            if r.loudness > -70.0 {
                c.note(format!("{:.1} LUFS, peak {:.1} dBTP", r.loudness, r.peak));
            }
            Ok(Box::new(|_| ()))
        });
    }
}

impl Pick {
    pub fn has(&self, id: Id) -> bool {
        matches!(self, Pick::Clips(v) if v.contains(&id))
    }
}
