// SPDX-License-Identifier: GPL-3.0-or-later
use super::widgets::*;
use crate::app::*;
use crate::theme::*;
use eframe::egui::{self, vec2, Align2, Button, RichText, Sense, Ui};
use yc_core::edit::SourceEdit;
use yc_core::*;

fn item(ui: &mut Ui, text: &str, key: &str, on: bool) -> bool {
    let b = Button::new(text).shortcut_text(key);
    let r = ui.add_enabled(on, b);
    if r.clicked() {
        ui.close();
    }
    r.clicked()
}

fn check(ui: &mut Ui, text: &str, key: &str, on: bool) -> bool {
    item(ui, &format!("{} {text}", if on { "✔" } else { "    " }), key, true)
}

pub fn menu_bar(app: &mut App, ui: &mut Ui) {
    let full = ui.max_rect();
    let cmd = if cfg!(target_os = "macos") { "⌘" } else { "Ctrl+" };
    let k = |s: &str| format!("{cmd}{s}");
    egui::MenuBar::new().ui(ui, |ui| {
        ui.menu_button(RichText::new(APP_NAME).strong().color(BRIGHT), |ui| {
            if item(ui, "Keyboard Shortcuts", "F1", true) {
                app.dialog = Some(Dialog::Shortcuts);
            }
            if item(ui, "About", "", true) {
                app.dialog = Some(Dialog::Message(format!("{APP_NAME} {}", env!("CARGO_PKG_VERSION")), ABOUT.into()));
            }
            ui.separator();
            if item(ui, "Quit", &k("Q"), true) {
                app.guarded(After::Quit);
            }
        });
        ui.menu_button("File", |ui| {
            if item(ui, "New Project", &k("N"), true) {
                app.guarded(After::New);
            }
            if item(ui, "Open Project…", &k("O"), true) {
                app.guarded(After::OpenDialog);
            }
            if item(ui, "Save", &k("S"), true) {
                app.save(None);
            }
            if item(ui, "Save As…", &k("Shift+S"), true) {
                app.save_as(None);
            }
            ui.separator();
            if item(ui, "Import Media…", &k("I"), true) {
                app.import_dialog();
            }
            if item(ui, "Save Frame as PNG…", "", true) {
                app.still_dialog();
            }
            ui.separator();
            if item(ui, "Project Settings…", "Shift+9", true) {
                let t = app.t();
                app.dialog = Some(Dialog::Settings {
                    fps: t.fps,
                    width: t.width,
                    height: t.height,
                    name: t.name.clone(),
                });
            }
        });
        ui.menu_button("Edit", |ui| {
            let undo = app.doc.undo_name().map(|n| format!("Undo {n}"));
            let redo = app.doc.redo_name().map(|n| format!("Redo {n}"));
            if item(ui, undo.as_deref().unwrap_or("Undo"), &k("Z"), undo.is_some()) {
                app.doc.undo();
            }
            if item(ui, redo.as_deref().unwrap_or("Redo"), &k("Shift+Z"), redo.is_some()) {
                app.doc.redo();
            }
            ui.separator();
            let sel = !app.selected().is_empty();
            let board = !app.clipboard.clips.is_empty();
            if item(ui, "Cut", &k("X"), sel) {
                app.copy(true);
            }
            if item(ui, "Copy", &k("C"), sel) {
                app.copy(false);
            }
            if item(ui, "Paste", &k("V"), board) {
                app.paste(false);
            }
            if item(ui, "Paste Insert", &k("Shift+V"), board) {
                app.paste(true);
            }
            if item(ui, "Paste Attributes", "Alt+V", board && sel) {
                app.paste_attributes();
            }
            ui.separator();
            if item(ui, "Delete (leave gap)", "Backspace", true) {
                app.delete(false);
            }
            if item(ui, "Ripple Delete", "Delete", true) {
                app.delete(true);
            }
            if item(ui, "Delete Gaps", "", true) {
                app.edit("Delete Gaps", |t| t.delete_gaps());
            }
            ui.separator();
            if item(ui, "Select All", &k("A"), true) {
                app.select_all();
            }
            if item(ui, "Select Clips Forward", "Y", true) {
                app.select_from_playhead(true);
            }
            if item(ui, "Select Clips Backward", &k("Y"), true) {
                app.select_from_playhead(false);
            }
        });
        ui.menu_button("Clip", |ui| clip_menu(app, ui));
        ui.menu_button("Timeline", |ui| {
            if item(ui, "Insert", "F9", true) {
                app.source_edit(SourceEdit::Insert);
            }
            if item(ui, "Overwrite", "F10", true) {
                app.source_edit(SourceEdit::Overwrite);
            }
            if item(ui, "Replace", "F11", true) {
                app.source_edit(SourceEdit::Replace);
            }
            if item(ui, "Place on Top", "F12", true) {
                app.source_edit(SourceEdit::PlaceOnTop);
            }
            if item(ui, "Append at End", "Shift+F12", true) {
                app.source_edit(SourceEdit::Append);
            }
            ui.separator();
            if item(ui, "Add Video Track", "", true) {
                app.edit("Add Track", |t| Ok(t.add_track(TrackKind::Video, None)));
            }
            if item(ui, "Add Audio Track", "", true) {
                app.edit("Add Track", |t| Ok(t.add_track(TrackKind::Audio, None)));
            }
            if item(ui, "Delete Empty Tracks", "", true) {
                app.edit("Delete Empty Tracks", |t| {
                    t.delete_empty_tracks();
                    Ok(())
                });
            }
            ui.separator();
            if item(ui, "New Timeline", &k("Shift+N"), true) {
                app.new_timeline();
            }
            if item(ui, "Duplicate Timeline", "", true) {
                app.duplicate_timeline();
            }
            if item(ui, "Delete Timeline", "", app.doc.project().timelines.len() > 1) {
                app.delete_timeline();
            }
        });
        ui.menu_button("Mark", |ui| {
            if item(ui, "Mark In", "I", true) {
                app.mark(Edge::Start);
            }
            if item(ui, "Mark Out", "O", true) {
                app.mark(Edge::End);
            }
            if item(ui, "Mark Clip", "X", true) {
                app.mark_clip();
            }
            if item(ui, "Clear In and Out", "Alt+X", true) {
                app.clear_marks(true, true);
            }
            ui.separator();
            if item(ui, "Add / Remove Marker", "M", true) {
                app.toggle_marker();
            }
            if item(ui, "Next Marker", "Shift+Down", true) {
                app.go_marker(true);
            }
            if item(ui, "Previous Marker", "Shift+Up", true) {
                app.go_marker(false);
            }
        });
        ui.menu_button("View", |ui| {
            if check(ui, "Snapping", "N", app.snapping) {
                app.snapping = !app.snapping;
            }
            if check(ui, "Linked Selection", &k("Shift+L"), app.linked) {
                app.linked = !app.linked;
            }
            if check(ui, "Loop", &k("/"), app.looping) {
                app.looping = !app.looping;
            }
            ui.separator();
            if item(ui, "Zoom In", &k("="), true) {
                app.zoom_by(1.5, None);
            }
            if item(ui, "Zoom Out", &k("-"), true) {
                app.zoom_by(1.0 / 1.5, None);
            }
            if item(ui, "Zoom to Fit", "Shift+Z", true) {
                app.zoom_fit();
            }
        });
    });
    // The project's name, in the middle.
    let t = app.t();
    let name = format!("{}{}", app.doc.project().name, if app.doc.is_modified() { " •" } else { "" });
    let info = format!("{}×{}  {} fps", t.width, t.height, t.fps.label());
    let p = ui.painter();
    let r = label_at(p, full.center(), Align2::CENTER_CENTER, &name, 14.0, BRIGHT);
    label_at(p, r.right_center() + vec2(10.0, 0.5), Align2::LEFT_CENTER, &info, 11.0, DIM);
}

/// The Clip menu, also shown by a right click on a clip.
pub fn clip_menu(app: &mut App, ui: &mut Ui) {
    let sel = !app.selected().is_empty();
    let cmd = if cfg!(target_os = "macos") { "⌘" } else { "Ctrl+" };
    if item(ui, "Split at Playhead", &format!("{cmd}\\"), true) {
        app.blade();
    }
    if item(ui, "Join Clips", "Alt+\\", true) {
        app.join();
    }
    ui.separator();
    if item(ui, "Trim Start to Playhead", "Shift+[", true) {
        app.trim_to_playhead(Edge::Start, false);
    }
    if item(ui, "Trim End to Playhead", "Shift+]", true) {
        app.trim_to_playhead(Edge::End, false);
    }
    if item(ui, "Ripple Trim Start", &format!("{cmd}Shift+["), true) {
        app.trim_to_playhead(Edge::Start, true);
    }
    if item(ui, "Ripple Trim End", &format!("{cmd}Shift+]"), true) {
        app.trim_to_playhead(Edge::End, true);
    }
    ui.separator();
    if item(ui, "Change Speed…", "R", sel) {
        open_speed(app);
    }
    if item(ui, "Add Cross Dissolve", &format!("{cmd}T"), true) {
        app.add_transition(TransitionKind::CrossDissolve);
    }
    if item(ui, "Enable / Disable", "D", sel) {
        app.toggle_enabled();
    }
    if item(ui, "Link / Unlink", &format!("{cmd}Alt+L"), sel) {
        app.toggle_link();
    }
    ui.add_enabled_ui(sel, |ui| {
        ui.menu_button("Clip Color", |ui| {
            let mut pick = None;
            if ui.button("None").clicked() {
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
    let pages = [(Page::Edit, "Edit"), (Page::Color, "Color"), (Page::Audio, "Audio"), (Page::Deliver, "Deliver")];
    let w = 96.0;
    let left = full.center().x - w * pages.len() as f32 / 2.0;
    for (i, (page, name)) in pages.into_iter().enumerate() {
        let r = egui::Rect::from_min_size(egui::pos2(left + i as f32 * w, full.top() - 3.0), vec2(w, full.height() + 6.0));
        let resp = ui.interact(r, ui.scope_id().with(name), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, app.page == page, format!("{name} page")));
        let on = app.page == page;
        if on || resp.hovered() {
            ui.painter().rect_filled(r, 0.0, if on { BACK } else { HOVER });
        }
        if on {
            ui.painter().hline(r.x_range(), r.top() + 1.0, egui::Stroke::new(2.0, ACCENT));
        }
        label_at(ui.painter(), r.center(), Align2::CENTER_CENTER, name, 13.0, if on { BRIGHT } else { DIM });
        if resp.clicked() {
            app.page = page;
            app.viewer = Viewer::Timeline;
        }
    }
    let p = ui.painter();
    let side = left - full.left() - 16.0;
    let at = |g: &std::sync::Arc<egui::Galley>| egui::pos2(full.left() + 4.0, full.center().y - g.size().y / 2.0);
    if let Some((text, bad, _)) = &app.status {
        let c = if *bad { egui::Color32::from_rgb(255, 150, 130) } else { TEXT };
        let g = fit_text(p, text, egui::FontId::proportional(12.0), c, side);
        p.galley(at(&g), g, TEXT);
    } else if app.importing > 0 {
        let g = fit_text(p, &format!("Reading {} files…", app.importing), egui::FontId::proportional(12.0), TEXT, side);
        p.galley(at(&g), g, TEXT);
    }
    let right = full.right_center() - vec2(4.0, 0.0);
    let busy = app.busy_jobs();
    let (drawn, skipped) = app.player.stats();
    let text = if busy > 0 {
        let last = app.jobs.iter().find(|j| j.state.lock().result.is_none()).unwrap();
        let s = last.state.lock();
        format!("Exporting {} %", s.done * 100 / s.total.max(1))
    } else if app.player.is_playing() && drawn > 0 {
        let sound = if app.audio.is_working() { "" } else { "  ·  no sound device" };
        format!("{skipped} of {} frames skipped{sound}", drawn + skipped)
    } else {
        String::new()
    };
    label_at(p, right, Align2::RIGHT_CENTER, &text, 11.5, DIM);
}

const ABOUT: &str = "A video editor written in Rust.\n\n\
Its behaviour follows Kinoklip (github.com/SeniorMatt/kinoklip), a free editor in C++ and Qt; this is an \
independent rewrite and not affiliated with that project. Licence: GPL-3.0-or-later.\n\n\
Media is read and written by FFmpeg, which runs as a separate program.";
