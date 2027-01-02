// SPDX-License-Identifier: GPL-3.0-or-later
//! Commands that need no window: file information and export.

use crate::app::{App, Page};
use crate::prefs::{Language, Look};
use eframe::egui;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::AtomicBool;
use yc_core::{Document, PROJECT_EXT};
use yc_render::{ExportSettings, Format, Quality};

const HELP: &str = "\
YamAarCut, a video editor

  yamaarcut [PROJECT.yacut] [MEDIA…]     open the window
  yamaarcut info FILE…                   what is in a media file or project
  yamaarcut export PROJECT OUT [options] render a timeline without a window
      --format h264|h265|av1|prores|dnxhr|wav   (default: from the file name)
      --quality high|medium|small               (default: high)
      --timeline NAME                           (default: the active one)
      --height N                                (default: the timeline's own)
      --range                                   only from the in to the out mark
";

#[derive(Default)]
pub struct Start {
    pub project: Option<PathBuf>,
    pub media: Vec<PathBuf>,
    pub shot: Option<Shot>,
}

pub enum Outcome {
    Done(ExitCode),
    Window(Start),
}

pub fn run(args: &[String]) -> Outcome {
    let done = |r: Result<(), String>| {
        Outcome::Done(match r {
            Ok(()) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("{e}");
                ExitCode::FAILURE
            }
        })
    };
    match args.first().map(String::as_str) {
        Some("--help" | "-h" | "help") => {
            print!("{HELP}");
            done(Ok(()))
        }
        Some("--version" | "-V") => {
            println!("{} {}", yc_core::APP_NAME, env!("CARGO_PKG_VERSION"));
            done(Ok(()))
        }
        Some("info") => done(info(&args[1..])),
        Some("export") => done(export(&args[1..])),
        Some("screenshot") => match Shot::parse(&args[1..]) {
            Ok(s) => Outcome::Window(s),
            Err(e) => done(Err(e)),
        },
        _ => {
            let mut s = Start::default();
            for a in args.iter().filter(|a| !a.starts_with("-psn")) {
                let p = PathBuf::from(a);
                if p.extension().is_some_and(|e| e == PROJECT_EXT) { s.project = Some(p) } else { s.media.push(p) }
            }
            Outcome::Window(s)
        }
    }
}

fn info(files: &[String]) -> Result<(), String> {
    if files.is_empty() {
        return Err("info: name a file".into());
    }
    for f in files {
        let p = PathBuf::from(f);
        if p.extension().is_some_and(|e| e == PROJECT_EXT) {
            let d = Document::load(&p)?;
            println!("{f}: {} media files", d.project().media.len());
            for t in &d.project().timelines {
                let clips = t.clips().count();
                let len = yc_core::time::timecode(t.duration(), t.fps);
                println!("  {}: {}x{}, {} fps, {len}, {clips} clips", t.name, t.width, t.height, t.fps.label());
            }
        } else {
            let m = yc_media::probe(&p)?;
            let s = m.duration_us as f64 / 1e6;
            let picture = if m.has_video() { format!("{}x{}, {} fps, ", m.width, m.height, m.fps.label()) } else { String::new() };
            println!("{f}: {:?}, {picture}{}, {s:.3} s, sound: {}", m.kind, m.codec, m.channels);
        }
    }
    Ok(())
}

fn export(args: &[String]) -> Result<(), String> {
    let (mut files, mut opt) = (Vec::new(), std::collections::HashMap::new());
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.strip_prefix("--") {
            Some("range") => drop(opt.insert("range", String::new())),
            Some(k) => drop(opt.insert(k, it.next().ok_or(format!("--{k} needs a value"))?.clone())),
            None => files.push(PathBuf::from(a)),
        }
    }
    let [project, out] = &files[..] else { return Err("export: name a project and an output file".into()) };
    if let Some(k) = opt.keys().find(|k| !["range", "format", "quality", "timeline", "height"].contains(k)) {
        return Err(format!("export: unknown option --{k}"));
    }
    let d = Document::load(project)?;
    let p = d.project();
    let index = match opt.get("timeline") {
        Some(n) => p.timelines.iter().position(|t| t.name == *n).ok_or(format!("There is no timeline “{n}”"))?,
        None => p.active,
    };
    let t = &p.timelines[index];
    let format = match opt.get("format") {
        Some(f) => Format::from_name(f).ok_or(format!("Unknown format {f}"))?,
        None => match out.extension().and_then(|e| e.to_str()) {
            Some("mov") => Format::ProResHq,
            Some("wav") => Format::Wav,
            _ => Format::H264,
        },
    };
    let quality = match opt.get("quality").map(String::as_str) {
        None | Some("high") => Quality::High,
        Some("medium") => Quality::Medium,
        Some("small") => Quality::Small,
        Some(q) => return Err(format!("Unknown quality {q}")),
    };
    let height: u32 = match opt.get("height") {
        Some(h) => h.parse().map_err(|_| "--height needs a number")?,
        None => t.height,
    };
    let range = if opt.contains_key("range") { t.marked_range().ok_or("The timeline has no in and out marks")? } else { (0, t.duration()) };
    let width = (t.width as f64 * height as f64 / t.height as f64).round() as u32;
    let mut s = ExportSettings::new(out.clone(), format, (width, height), range);
    s.quality = quality;
    let engine = std::sync::Arc::new(yc_render::Engine::best(true));
    eprintln!("Pictures made by: {}", engine.name());
    let start = std::time::Instant::now();
    let mut last = -1;
    yc_render::export(p, index, &s, &yc_media::PcmStore::new(), &engine, &AtomicBool::new(false), |x| {
        let k = x.done * 100 / x.total;
        if k != last {
            last = k;
            eprint!("\r{k:3} %");
            let _ = std::io::stderr().flush();
        }
    })
    .map_err(|e| e.to_string())?;
    let time = start.elapsed().as_secs_f64();
    eprintln!("\r{}: {} frames in {time:.1} s ({:.1} fps)", out.display(), range.1 - range.0, (range.1 - range.0) as f64 / time);
    Ok(())
}

/// `screenshot PROJECT OUT.png [--page edit] [--at FRAME] [--size WxH] [--select CLIP]
/// [--node NODE] [--show NODE] [--run COMMAND] [--look LOOK] [--language en] [--shelf titles]
/// [--tab N]`: opens the real window, waits for it
/// to settle and saves a picture of it. For documentation and checks.
pub struct Shot {
    out: PathBuf,
    page: Page,
    at: i64,
    select: Option<String>,
    source: Option<usize>,
    /// The chosen node on the Compositing page, and the one in its viewer.
    node: Option<String>,
    show: Option<String>,
    /// Commands to run first, such as `preferences`.
    commands: Vec<String>,
    look: Option<String>,
    language: Option<String>,
    /// What the browser shows, and the tab of the inspector.
    shelf: Option<String>,
    tab: Option<usize>,
    pub size: [f32; 2],
    frames: u32,
}

impl Shot {
    fn parse(args: &[String]) -> Result<Start, String> {
        let mut s = Shot { out: PathBuf::new(), page: Page::Edit, at: 0, select: None, source: None, node: None, show: None, commands: Vec::new(), look: None, language: None, shelf: None, tab: None, size: [1600.0, 900.0], frames: 0 };
        let (mut files, mut it) = (Vec::new(), args.iter());
        while let Some(a) = it.next() {
            let mut value = || it.next().ok_or(format!("{a} needs a value"));
            match a.as_str() {
                "--page" => {
                    let v = value()?.to_lowercase();
                    s.page = Page::ALL.iter().find(|p| p.1.to_lowercase() == v).ok_or(format!("there is no page “{v}”"))?.0;
                }
                "--at" => s.at = value()?.parse().map_err(|_| "--at needs a frame")?,
                "--select" => s.select = Some(value()?.clone()),
                "--node" => s.node = Some(value()?.clone()),
                "--show" => s.show = Some(value()?.clone()),
                "--run" => s.commands.push(value()?.clone()),
                "--look" => s.look = Some(value()?.to_lowercase()),
                "--language" => s.language = Some(value()?.to_lowercase()),
                "--shelf" => s.shelf = Some(value()?.to_lowercase()),
                "--tab" => s.tab = value()?.parse().ok(),
                "--source" => s.source = value()?.parse().ok(),
                "--size" => {
                    let v = value()?;
                    let (w, h) = v.split_once('x').ok_or("--size needs WxH")?;
                    s.size = [w.parse().map_err(|_| "bad size")?, h.parse().map_err(|_| "bad size")?];
                }
                _ => files.push(PathBuf::from(a)),
            }
        }
        let [project, out] = &files[..] else { return Err("screenshot: name a project and a picture".into()) };
        s.out = out.clone();
        Ok(Start { project: Some(project.clone()), media: Vec::new(), shot: Some(s) })
    }

    pub fn step(&mut self, app: &mut App, ctx: &egui::Context) {
        self.frames += 1;
        ctx.request_repaint_after(std::time::Duration::from_millis(50));
        match self.frames {
            2 => {
                if let Some(l) = &self.look {
                    if let Some(k) = Look::ALL.iter().find(|k| k.label().to_lowercase() == *l) {
                        app.prefs.look = *k;
                    }
                }
                if let Some(l) = &self.language {
                    app.prefs.language = match l.as_str() {
                        "ne" => Language::Nepali,
                        _ => Language::English,
                    };
                }
                app.apply_prefs();
            }
            3 => {
                app.page = self.page;
                if let Some(id) = self.source.and_then(|i| app.doc.project().media.get(i)).map(|m| m.id) {
                    app.load_source(id);
                    app.go(30);
                    app.viewer = crate::app::Viewer::Timeline;
                }
                app.go(self.at);
                if let Some(n) = &self.select {
                    let found = app.t().clips().find(|c| c.name.contains(n.as_str())).map(|c| c.id);
                    if let Some(id) = found {
                        app.pick = crate::app::Pick::Clips(app.with_links(&[id]));
                    }
                }
                app.status = None;
                if let Some(l) = &self.shelf {
                    if let Some(k) = crate::prefs::Shelf::ALL.iter().find(|k| k.label().to_lowercase() == *l) {
                        app.prefs.layout.shelf = *k;
                    }
                }
                app.inspector_tab = self.tab.unwrap_or(app.inspector_tab);
            }
            // The page has met its clip by now.
            8 => {
                let node = |app: &App, name: &Option<String>| {
                    let c = crate::ui::composite::comp_of(&*crate::ui::composite::subject(app)?);
                    let name = name.as_ref()?;
                    c.nodes.iter().find(|n| n.name.contains(name.as_str())).map(|n| n.id)
                };
                app.comp.picked.extend(node(app, &self.node));
                app.comp.shown = node(app, &self.show);
            }
            12 => self.commands.iter().for_each(|c| match c.as_str() {
                "curves" => app.keyframes.curves = true,
                c => app.run(c),
            }),
            // Pictures, waveforms and thumbnails are ready by then; analyses may take longer.
            140 if app.jobs.iter().any(|j| j.is_running()) => self.frames = 100,
            140 => {
                let out = self.out.clone();
                ctx.request_screenshot(move |img| {
                    let data = img.pixels().iter().flat_map(|p| p.to_array()).collect();
                    let img = yc_render::Picture { w: img.resolution()[0], h: img.resolution()[1], data };
                    let r = yc_render::save_png(&img, &out);
                    std::process::exit(if let Err(e) = r { eprintln!("{e}"); 1 } else { 0 });
                });
            }
            _ => {}
        }
    }
}
