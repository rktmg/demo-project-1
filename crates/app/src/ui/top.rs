// SPDX-License-Identifier: GPL-3.0-or-later
use super::widgets::*;
use crate::app::*;
use crate::commands::find;
use crate::lang::tr;
use crate::theme::*;
use eframe::egui::{self, vec2, Align2, Button, RichText, Sense, Ui};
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
        Some(on) => format!("{} {label}", if on { "✔" } else { "    " }),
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
        _ => return None,
    })
}

pub fn entries(app: &mut App, ui: &mut Ui, ids: &[&str]) {
    for id in ids {
        if *id == "-" { drop(ui.separator()) } else { entry(app, ui, id) }
    }
}

const FILE: &[&str] = &[
    "new", "open", "save", "save-as", "-", "import", "import-timeline", "import-subtitles", "-", "export-timeline", "export-subtitles",
    "save-frame", "-", "project-settings",
];
const EDIT: &[&str] = &[
    "undo", "redo", "-", "cut", "copy", "paste", "paste-insert", "paste-attributes", "-", "delete", "ripple-delete", "delete-gaps",
    "-", "select-all", "select-none", "select-forward", "select-backward",
];
const TIMELINE: &[&str] = &[
    "insert", "overwrite", "replace", "place-on-top", "append", "-", "add-video-track", "add-audio-track", "add-subtitle-track",
    "delete-empty-tracks", "-", "caption", "split-caption", "record", "-", "leave-nested", "multicam", "multicam-view", "-", "new-timeline", "duplicate-timeline", "delete-timeline",
];
const MARK: &[&str] = &["mark-in", "mark-out", "mark-clip", "clear-marks", "-", "marker", "edit-marker", "next-marker", "previous-marker"];
const VIEW: &[&str] = &["cinema", "safe-areas", "edit-index", "keyframes", "-", "snapping", "linked", "loop", "-", "zoom-in", "zoom-out", "zoom-fit"];
const CLIP: &[&str] = &[
    "split", "join", "-", "trim-start", "trim-end", "ripple-start", "ripple-end", "-", "speed", "freeze", "transition", "enable", "link", "-",
    "compound", "decompose", "open-nested", "-", "sync-sound", "find-cuts", "stabilize",
];

pub fn menu_bar(app: &mut App, ui: &mut Ui) {
    let full = ui.max_rect();
    egui::MenuBar::new().ui(ui, |ui| {
        ui.menu_button(RichText::new(APP_NAME).strong().color(th().bright), |ui| entries(app, ui, &["preferences", "palette", "shortcuts", "about", "-", "quit"]));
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
    });
    // The project's name, in the middle.
    let t = app.t();
    let name = format!("{}{}", app.doc.project().name, if app.doc.is_modified() { " •" } else { "" });
    let info = format!("{}×{}  {} fps", t.width, t.height, t.fps.label());
    let p = ui.painter();
    let r = label_at(p, full.center(), Align2::CENTER_CENTER, &name, 14.0, th().bright);
    label_at(p, r.right_center() + vec2(10.0, 0.5), Align2::LEFT_CENTER, &info, 11.0, th().dim);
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

pub fn page_bar(app: &mut App, ui: &mut Ui) {
    let full = ui.max_rect();
    let pages = Page::ALL;
    let w = 96.0;
    let left = full.center().x - w * pages.len() as f32 / 2.0;
    for (i, (page, name)) in pages.into_iter().enumerate() {
        let r = egui::Rect::from_min_size(egui::pos2(left + i as f32 * w, full.top() - 3.0), vec2(w, full.height() + 6.0));
        let resp = ui.interact(r, ui.scope_id().with(name), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, app.page == page, format!("{name} page")));
        let on = app.page == page;
        if on || resp.hovered() {
            ui.painter().rect_filled(r, 0.0, if on { th().back } else { th().hover });
        }
        if on {
            ui.painter().hline(r.x_range(), r.top() + 1.0, egui::Stroke::new(2.0, th().accent));
        }
        label_at(ui.painter(), r.center(), Align2::CENTER_CENTER, tr(name), 13.0, if on { th().bright } else { th().dim });
        if resp.clicked() {
            app.page = page;
            app.viewer = Viewer::Timeline;
        }
    }
    let p = ui.painter();
    let side = left - full.left() - 16.0;
    let at = |g: &std::sync::Arc<egui::Galley>| egui::pos2(full.left() + 4.0, full.center().y - g.size().y / 2.0);
    let vim = app.prefs.keys == crate::prefs::KeySet::Vim && matches!(app.page, Page::Edit | Page::Cut);
    if let (true, None) = (vim, &app.status) {
        let g = fit_text(p, &crate::vim::status(app), egui::FontId::monospace(12.0), th().text, side);
        p.galley(at(&g), g, th().text);
    } else if let Some((text, bad, _)) = &app.status {
        let c = if *bad { th().danger.lerp_to_gamma(th().bright, 0.35) } else { th().text };
        let g = fit_text(p, text, egui::FontId::proportional(12.0), c, side);
        p.galley(at(&g), g, th().text);
    } else if app.importing > 0 {
        let g = fit_text(p, &format!("Reading {} files…", app.importing), egui::FontId::proportional(12.0), th().text, side);
        p.galley(at(&g), g, th().text);
    }
    let right = full.right_center() - vec2(4.0, 0.0);
    let busy = app.busy_jobs();
    let (drawn, skipped) = app.player.stats();
    let text = if busy > 0 {
        let last = app.jobs.iter().find(|j| j.lane == Lane::Export && j.is_running()).unwrap();
        let s = last.state.lock();
        format!("Exporting {} %", s.done * 100 / s.total.max(1))
    } else if app.player.is_playing() && drawn > 0 {
        let sound = if app.audio.is_working() { "" } else { "  ·  no sound device" };
        format!("{skipped} of {} frames skipped{sound}", drawn + skipped)
    } else {
        String::new()
    };
    label_at(p, right, Align2::RIGHT_CENTER, &text, 11.5, th().dim);
}

pub const ABOUT: &str = "A video editor written in Rust.\n\n\
Its behaviour follows Kinoklip (github.com/SeniorMatt/kinoklip), a free editor in C++ and Qt; this is an \
independent rewrite and not affiliated with that project. Licence: GPL-3.0-or-later.\n\n\
Media is read and written by FFmpeg, which runs as a separate program.";
