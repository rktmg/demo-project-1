// SPDX-License-Identifier: GPL-3.0-or-later
use super::widgets::*;
use crate::app::*;
use crate::commands::find;
use crate::lang::tr;
use crate::theme::*;
use eframe::egui::{self, vec2, Button, RichText, Sense, Ui};
use yc_core::*;

/// The entry of a command in a menu.
pub fn entry(app: &mut App, ui: &mut Ui, id: &str) {
    let Some(c) = find(id) else { return };
    let label = match id {
        "undo" => app.doc.undo_name().map_or(tr("Undo").to_string(), |n| format!("{} {}", tr("Undo"), tr(n))),
        "redo" => app.doc.redo_name().map_or(tr("Redo").to_string(), |n| format!("{} {}", tr("Redo"), tr(n))),
        _ => tr(c.label).to_string(),
    };
    let label = match switched(app, id) {
        Some(on) => format!("{}  {label}", if on { "✔" } else { "    " }),
        None => label,
    };
    let on = match id {
        "undo" => app.doc.undo_name().is_some(),
        "redo" => app.doc.redo_name().is_some(),
        _ => (c.on)(app),
    };
    if ui.add_enabled(on, Button::new(label).shortcut_text(app.keymap.shown(id))).clicked() {
        ui.close();
        (c.run)(app);
    }
}

/// Whether a command is a switch, and how it stands.
fn switched(app: &App, id: &str) -> Option<bool> {
    Some(match id {
        "snapping" => app.snapping,
        "linked" => app.linked,
        "loop" => app.looping,
        "safe-areas" => app.prefs.safe_areas,
        "edit-index" => app.index_open,
        "keyframes" => app.keyframes.open,
        "multicam-view" => app.multicam_view,
        "browser" => app.prefs.layout.browser,
        "inspector-panel" => app.prefs.layout.inspector,
        "overview" => app.prefs.layout.overview,
        "page-media" => app.page == Page::Media,
        "page-cut" => app.page == Page::Cut,
        _ => return None,
    })
}

pub fn entries(app: &mut App, ui: &mut Ui, ids: &[&str]) {
    for id in ids {
        if *id == "-" { drop(ui.separator()) } else { entry(app, ui, id) }
    }
}

const FILE: &[&str] = &[
    "new", "open", "save", "save-as", "versions", "-", "import", "import-timeline", "import-subtitles", "find-missing", "-", "page-deliver", "export-timeline",
    "export-subtitles", "save-frame", "-", "project-settings",
];
const EDIT: &[&str] = &[
    "undo", "redo", "-", "cut", "copy", "paste", "paste-insert", "paste-attributes", "-", "delete", "ripple-delete", "delete-gaps",
    "-", "select-all", "select-none", "select-forward", "select-backward",
];
const TIMELINE: &[&str] = &[
    "insert", "overwrite", "replace", "place-on-top", "append", "fit-to-fill", "ripple-overwrite", "-", "add-video-track", "add-audio-track",
    "add-subtitle-track", "delete-empty-tracks", "-", "auto-captions", "caption", "split-caption", "record", "-", "leave-nested", "multicam", "multicam-view",
    "-", "reframe", "new-timeline", "duplicate-timeline", "delete-timeline",
];
const MARK: &[&str] = &["mark-in", "mark-out", "mark-clip", "clear-marks", "-", "marker", "edit-marker", "next-marker", "previous-marker", "-", "find-beats", "forget-beats"];
const VIEW: &[&str] = &[
    "page-edit", "page-composite", "page-color", "page-audio", "page-media", "page-cut", "-", "browser", "inspector-panel", "overview", "keyframes", "edit-index", "reset-layout", "-",
    "cinema", "safe-areas", "-", "snapping", "linked", "loop", "-", "zoom-in", "zoom-out", "zoom-fit",
];
const CLIP: &[&str] = &[
    "split", "join", "-", "trim-start", "trim-end", "ripple-start", "ripple-end", "-", "speed", "freeze", "transition", "enable", "link", "swap-left", "swap-right", "-",
    "compound", "decompose", "open-nested", "-", "remove-pauses", "even-loudness", "sync-sound", "find-cuts", "stabilize",
];

/// The mark of the program: mountains and the playhead.
pub fn mark(p: &egui::Painter, r: egui::Rect) {
    let at = |x: f32, y: f32| r.min + vec2(x * r.width(), y * r.height());
    p.rect_filled(r, r.width() * 0.22, egui::Color32::from_rgb(0x24, 0x33, 0x66));
    let tri = |a, b, c, color| p.add(egui::Shape::convex_polygon(vec![a, b, c], color, egui::Stroke::NONE));
    tri(at(0.10, 0.80), at(0.36, 0.38), at(0.62, 0.80), egui::Color32::from_rgb(0xc4, 0xd2, 0xec));
    tri(at(0.32, 0.80), at(0.62, 0.28), at(0.92, 0.80), egui::Color32::from_rgb(0xea, 0xf0, 0xfb));
    p.vline(at(0.62, 0.0).x, at(0.0, 0.10).y..=at(0.0, 0.92).y, egui::Stroke::new(r.width() * 0.07, th().playhead));
    p.rect_filled(egui::Rect::from_center_size(at(0.62, 0.13), r.size() * vec2(0.24, 0.13)), 1.0, th().playhead);
}

/// The bar at the top: menus, the project, the workspaces, and the way out.
pub fn bar(app: &mut App, ui: &mut Ui) {
    let full = ui.max_rect();
    let wide = full.width() > 1180.0;
    let logo = egui::Rect::from_center_size(egui::pos2(full.left() + 13.0, full.center().y), vec2(24.0, 24.0));
    mark(ui.painter(), logo);
    let left = egui::Rect::from_min_max(egui::pos2(full.left() + 32.0, full.top() + 11.0), egui::pos2(full.right(), full.bottom() - 11.0));
    let used = ui.scope_builder(egui::UiBuilder::new().max_rect(left), |ui| {
        ui.spacing_mut().button_padding.x = 7.0;
        egui::MenuBar::new().ui(ui, |ui| {
            ui.menu_button(RichText::new(APP_NAME).font(heavy(13.0)).color(th().bright), |ui| entries(app, ui, &["preferences", "palette", "shortcuts", "about", "-", "quit"]));
            ui.menu_button(tr("File"), |ui| {
                entries(app, ui, FILE);
                let recent = app.prefs.recent.clone();
                ui.add_enabled_ui(!recent.is_empty(), |ui| {
                    ui.menu_button(tr("Open Recent"), |ui| {
                        for p in recent {
                            let name = p.file_name().unwrap_or_default().to_string_lossy().into_owned();
                            if ui.button(name).on_hover_text(p.display().to_string()).clicked() {
                                app.guarded(After::Open(p));
                                ui.close();
                            }
                        }
                    });
                });
            });
            ui.menu_button(tr("Edit"), |ui| entries(app, ui, EDIT));
            ui.menu_button(tr("Clip"), |ui| clip_menu(app, ui));
            ui.menu_button(tr("Timeline"), |ui| entries(app, ui, TIMELINE));
            ui.menu_button(tr("Mark"), |ui| entries(app, ui, MARK));
            ui.menu_button(tr("View"), |ui| entries(app, ui, VIEW));
            ui.cursor().left()
        })
        .inner
    });
    let right = egui::Rect::from_min_max(egui::pos2(used.inner + 8.0, full.top()), full.max);
    let start = ui
        .scope_builder(egui::UiBuilder::new().max_rect(right).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            export_button(app, ui);
            ui.add_space(6.0);
            if icon_button(ui, Icon::Gear, false, "Preferences").clicked() {
                app.run("preferences");
            }
            layout_menu(app, ui);
            if icon_button(ui, Icon::Search, false, "Find a command, effect or title").on_hover_text(app.keymap.shown("palette")).clicked() {
                app.run("palette");
            }
            ui.add_space(8.0);
            workspaces(app, ui);
            if wide {
                ui.add_space(8.0);
                for (id, icon) in [("redo", Icon::Redo), ("undo", Icon::Undo)] {
                    step_button(app, ui, id, icon);
                }
            }
            ui.cursor().right()
        })
        .inner;
    project_name(app, ui, egui::Rect::from_min_max(egui::pos2(used.inner + 14.0, full.top()), egui::pos2(start - 14.0, full.bottom())), full.center().x);
}

/// Undo or redo, with what it would change as the hint.
pub fn step_button(app: &mut App, ui: &mut Ui, id: &str, icon: Icon) {
    let name = if id == "undo" { app.doc.undo_name() } else { app.doc.redo_name() }.map(String::from);
    let word = if id == "undo" { "Undo" } else { "Redo" };
    let tip = name.as_ref().map_or(tr(word).to_string(), |n| format!("{} {} ({})", tr(word), tr(n), app.keymap.shown(id)));
    if ui.add_enabled_ui(name.is_some(), |ui| icon_button(ui, icon, false, &tip)).inner.clicked() {
        app.run(id);
    }
}

fn export_button(app: &mut App, ui: &mut Ui) {
    let on = app.page == Page::Deliver;
    let g = ui.painter().layout_no_wrap(tr("Export").into(), heavy(12.5), egui::Color32::WHITE);
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 40.0, 28.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, "Export page"));
    let c = th().accent.lerp_to_gamma(egui::Color32::BLACK, if resp.hovered() { 0.08 } else { 0.2 });
    ui.painter().rect_filled(r, size::ROUND_CARD, c);
    draw_icon(ui.painter(), egui::Rect::from_center_size(egui::pos2(r.left() + 17.0, r.center().y), vec2(14.0, 14.0)), Icon::Share, egui::Color32::WHITE);
    ui.painter().galley(egui::pos2(r.left() + 29.0, r.center().y - g.size().y / 2.0), g, egui::Color32::WHITE);
    if resp.on_hover_text(tr("Make a film file")).clicked() {
        app.go_page(if on { Page::Edit } else { Page::Deliver });
    }
}

/// Which panels there are.
fn layout_menu(app: &mut App, ui: &mut Ui) {
    let b = icon_button(ui, Icon::Layout, false, "Panels and layout");
    egui::Popup::menu(&b).show(|ui| {
        ui.set_min_width(230.0);
        entries(app, ui, &["browser", "inspector-panel", "overview", "keyframes", "-", "page-media", "page-cut", "-", "reset-layout"]);
    });
}

/// The workspaces, from cutting to sound. Export has its own button.
fn workspaces(app: &mut App, ui: &mut Ui) {
    let pages = [(Page::Edit, "Edit", "Edit page"), (Page::Composite, "Compositing", "Composite page"), (Page::Color, "Color", "Color page"), (Page::Audio, "Audio", "Audio page")];
    let font = |on: bool| if on { heavy(12.5) } else { egui::FontId::proportional(12.5) };
    let now = if matches!(app.page, Page::Media | Page::Cut) { Page::Edit } else { app.page };
    let galleys: Vec<_> = pages.iter().map(|p| ui.painter().layout_no_wrap(tr(p.1).into(), font(p.0 == now), if p.0 == now { th().bright } else { th().dim })).collect();
    let width: f32 = galleys.iter().map(|g| g.size().x + 24.0).sum();
    let (r, _) = ui.allocate_exact_size(vec2(width + 4.0, 30.0), Sense::hover());
    ui.painter().rect_filled(r, size::ROUND_CARD + 1.0, th().field);
    let mut x = r.left() + 2.0;
    for ((page, _, name), g) in pages.into_iter().zip(galleys) {
        let b = egui::Rect::from_min_size(egui::pos2(x, r.top() + 2.0), vec2(g.size().x + 24.0, 26.0));
        x = b.right();
        let resp = ui.interact(b, ui.scope_id().with(name), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, page == now, name));
        if page == now || resp.hovered() {
            ui.painter().rect_filled(b, size::ROUND, if page == now { th().hover } else { th().button });
        }
        ui.painter().galley(b.center() - g.size() / 2.0, g, th().text);
        if resp.clicked() {
            app.go_page(page);
        }
    }
}

/// The project's name and whether it is saved, in the middle while there is room.
fn project_name(app: &mut App, ui: &mut Ui, room: egui::Rect, middle: f32) {
    if room.width() < 130.0 {
        return;
    }
    let (state, color) = match (app.doc.is_modified(), &app.doc.path) {
        (true, None) => (tr("Not saved"), th().selected),
        (true, _) => (tr("Edited"), th().selected),
        (false, None) => (tr("New"), th().dim),
        (false, _) => (tr("Saved"), th().good),
    };
    let p = ui.painter();
    let small = p.layout_no_wrap(state.into(), egui::FontId::proportional(11.0), th().dim);
    let name = fit_text(p, &app.doc.project().name, heavy(13.0), th().bright, room.width() - small.size().x - 30.0);
    let w = name.size().x + small.size().x + 22.0;
    let x = (middle - w / 2.0).clamp(room.left(), (room.right() - w).max(room.left()));
    let y = room.center().y;
    let r = egui::Rect::from_min_size(egui::pos2(x, y - 13.0), vec2(w, 26.0));
    let resp = ui.interact(r, ui.scope_id().with("project"), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Save the project"));
    if resp.hovered() {
        ui.painter().rect_filled(r.expand2(vec2(6.0, 0.0)), size::ROUND, th().hover);
    }
    let p = ui.painter();
    let after = x + name.size().x + 12.0;
    p.galley(egui::pos2(x, y - name.size().y / 2.0), name, th().bright);
    p.circle_filled(egui::pos2(after, y), 3.0, color);
    p.galley(egui::pos2(after + 7.0, y - small.size().y / 2.0), small, th().dim);
    let t = app.t();
    let hint = format!("{}×{}, {} fps\n{} ({})", t.width, t.height, t.fps.label(), tr("Click to save"), app.keymap.shown("save"));
    if resp.on_hover_text(hint).clicked() {
        app.run("save");
    }
}

/// The Clip menu, also shown by a right click on a clip.
pub fn clip_menu(app: &mut App, ui: &mut Ui) {
    entries(app, ui, CLIP);
    if let Some((_, c)) = app.primary() {
        if ui.button(tr("Rename…")).clicked() {
            app.dialog = Some(Dialog::Rename(Renaming::Clip(c.id), c.name.clone()));
            ui.close();
        }
    }
    let sel = !app.selected().is_empty();
    ui.add_enabled_ui(sel, |ui| {
        ui.menu_button(tr("Clip Color"), |ui| {
            let mut pick = None;
            if ui.button(tr("None")).clicked() {
                pick = Some(None);
            }
            ui.horizontal(|ui| {
                for c in MARKER_COLORS {
                    let (r, resp) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
                    ui.painter().rect_filled(r, 3.0, egui::Color32::from_rgb(c[0], c[1], c[2]));
                    if resp.clicked() {
                        pick = Some(Some(c));
                    }
                }
            });
            if let Some(c) = pick {
                let ids = app.selected();
                app.edit("Clip Color", |t| {
                    ids.iter().for_each(|i| t.clip_mut(*i).unwrap().color = c);
                    Ok(())
                });
                ui.close();
            }
        });
    });
}

pub fn open_speed(app: &mut App) {
    let ids = app.with_links(&app.selected());
    if let Some(c) = ids.first().and_then(|i| app.t().clip(*i)) {
        app.dialog = Some(Dialog::Speed { percent: c.speed * 100.0, reverse: c.reverse, ripple: true, ids });
    }
}

/// What the mouse would do now, for those who do not know the tools by heart.
fn hint(app: &App) -> &'static str {
    if app.importing > 0 || app.drag.is_some() {
        return "";
    }
    match app.page {
        Page::Edit | Page::Cut | Page::Audio => {}
        Page::Color => return "Every clip has its own nodes: the picture goes through them from left to right",
        Page::Composite => return "Drag from a dot to another to connect two nodes. Shift+Space finds a node by name",
        Page::Deliver => return "Choose a kind of export at the left, then press Export",
        Page::Media => return "Double-click a file to look at it, drag it to a folder to put it there",
    }
    match (app.tool, &app.pick) {
        _ if app.t().duration() == 0 => "Import media, then press the plus on a clip or drag it to the timeline",
        (Tool::Blade, _) => "Click a clip to cut it there. Press A to go back to the selection tool",
        (Tool::Trim, _) => "Drag an edge to trim and close the gap, the picture to slip it, the name to slide the clip",
        (_, Pick::Clips(_)) => "Drag to move, drag an edge to trim. Delete closes the gap, Backspace leaves it",
        (_, Pick::Transition { .. }) => "Drag an edge of the transition to change its length",
        (_, Pick::Gap(..)) => "Press Delete to close the gap",
        (_, Pick::Edit { .. }) => "Press , and . to move the cut by a frame",
        _ => "Click a clip to change it. Ctrl+B cuts at the playhead, Space plays",
    }
}

/// The line at the bottom: messages and hints at the left, work in progress at the right.
pub fn status(app: &mut App, ui: &mut Ui) {
    let full = ui.max_rect();
    ui.painter().hline(full.expand2(vec2(12.0, 0.0)).x_range(), full.top() + 0.5, egui::Stroke::new(1.0, th().line));
    let small = egui::FontId::proportional(11.5);
    let right = ui
        .scope_builder(egui::UiBuilder::new().max_rect(full).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
            work(app, ui);
            ui.cursor().right()
        })
        .inner;
    let side = (right - full.left() - 24.0).max(0.0);
    let p = ui.painter();
    let at = |g: &std::sync::Arc<egui::Galley>, x: f32| egui::pos2(full.left() + x, full.center().y - g.size().y / 2.0);
    let vim = app.prefs.keys == crate::prefs::KeySet::Vim && matches!(app.page, Page::Edit | Page::Cut);
    if let (true, None) = (vim, &app.status) {
        let g = fit_text(p, &crate::vim::status(app), egui::FontId::monospace(12.0), th().text, side);
        p.galley(at(&g, 0.0), g, th().text);
    } else if let Some((text, bad, _)) = &app.status {
        let c = if *bad { th().danger.lerp_to_gamma(th().bright, 0.35) } else { th().text };
        p.circle_filled(egui::pos2(full.left() + 4.0, full.center().y), 3.0, if *bad { th().danger } else { th().good });
        let g = fit_text(p, tr(text), small, c, side - 14.0);
        p.galley(at(&g, 14.0), g, th().text);
    } else if app.importing > 0 {
        let g = fit_text(p, &format!("Reading {} files…", app.importing), small, th().text, side);
        p.galley(at(&g, 0.0), g, th().text);
    } else {
        let g = fit_text(p, tr(hint(app)), small, th().dim, side);
        p.galley(at(&g, 0.0), g, th().text);
    }
}

/// Running jobs with their progress; a click on the cross stops one.
fn work(app: &mut App, ui: &mut Ui) {
    let (drawn, skipped) = app.player.stats();
    if app.player.is_playing() && drawn > 0 {
        let sound = if app.audio.is_working() { "" } else { "  ·  no sound device" };
        let text = if skipped > 0 { format!("{skipped} of {} frames skipped{sound}", drawn + skipped) } else { sound.trim_start_matches("  ·  ").to_string() };
        ui.label(RichText::new(text).color(th().dim).size(11.0)).on_hover_text(tr("A lower preview quality or proxies make playback smoother"));
    } else if app.jobs.iter().all(|j| !j.is_running()) {
        let t = app.t();
        ui.label(RichText::new(format!("{}×{}   {} fps   {}", t.width, t.height, t.fps.label(), yc_core::time::timecode(t.duration(), t.fps))).color(th().dim).size(11.0));
    }
    let waiting = app.jobs.iter().filter(|j| j.is_running()).count();
    for j in app.jobs.iter().filter(|j| j.is_running()).take(1) {
        let (done, total) = {
            let s = j.state.lock();
            (s.done, s.total.max(1))
        };
        if sized_icon(ui, Icon::Close, false, "Stop it", 18.0).clicked() {
            j.cancel.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        ui.label(RichText::new(format!("{} %", done * 100 / total)).color(th().text).size(11.0));
        let (r, _) = ui.allocate_exact_size(vec2(90.0, 4.0), Sense::hover());
        ui.painter().rect_filled(r, 2.0, th().gray(56));
        ui.painter().rect_filled(egui::Rect::from_min_size(r.min, vec2(r.width() * (done as f32 / total as f32).clamp(0.0, 1.0), r.height())), 2.0, th().accent);
        let more = if waiting > 1 { format!("  +{}", waiting - 1) } else { String::new() };
        ui.add(egui::Label::new(RichText::new(format!("{}{more}", j.name)).color(th().text).size(11.0)).truncate());
    }
}

pub const ABOUT: &str = "A video editor written in Rust.\n\n\
Free software under GPL-3.0-or-later.\n\n\
Media is read and written by FFmpeg, which runs as a separate program.";
