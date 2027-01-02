// SPDX-License-Identifier: GPL-3.0-or-later
//! From key presses to commands.

use crate::app::*;
use crate::commands::Chord;
use eframe::egui::{Context, Event, Key};

pub fn handle(app: &mut App, ctx: &Context) {
    // Typing belongs to the text field, and an open question comes first.
    if ctx.text_edit_focused() || app.dialog.is_some() || app.comp.finder.is_some() {
        return;
    }
    if app.prefs.keys == crate::prefs::KeySet::Vim && matches!(app.page, Page::Edit | Page::Cut) && crate::vim::handle(app, ctx) {
        return;
    }
    let events = ctx.input(|i| i.events.clone());
    for e in events {
        match e {
            // Keyframes that are chosen come before the clips they belong to.
            Event::Copy | Event::Cut if app.keyframes.open && !app.keyframes.picked.is_empty() => {
                super::keyframes::copy(app, e == Event::Cut);
                ctx.copy_text(format!("{} keyframes", yc_core::APP_NAME));
            }
            Event::Paste(t) if app.keyframes.open && t.ends_with("keyframes") => super::keyframes::paste(app),
            Event::Copy | Event::Cut if app.page == Page::Composite => {
                super::composite::copy(app, e == Event::Cut);
                if !app.comp.copied.is_empty() {
                    ctx.copy_text(format!("{} nodes", yc_core::APP_NAME));
                }
            }
            Event::Paste(_) if app.page == Page::Composite => super::composite::paste(app),
            Event::Copy | Event::Cut => {
                app.copy(e == Event::Cut);
                // The system clipboard must hold something, or Paste would never arrive.
                if !app.clipboard.clips.is_empty() {
                    ctx.copy_text(format!("{} clips", yc_core::APP_NAME));
                }
            }
            Event::Paste(_) => {
                let insert = ctx.input(|i| i.modifiers.shift);
                app.run(if insert { "paste-insert" } else { "paste" });
            }
            Event::Key { key, pressed: true, repeat, modifiers, .. } => press(app, Chord::new(key, modifiers), repeat),
            _ => {}
        }
    }
}

pub fn press(app: &mut App, k: Chord, repeat: bool) {
    if k.key == Key::Escape {
        return escape(app);
    }
    let Some(c) = app.keymap.command(app.page, k) else { return };
    // Cut, copy and paste arrive as events of their own.
    if repeat && !c.repeats || matches!(c.id, "cut" | "copy" | "paste") && k.command {
        return;
    }
    if app.keyframes.open && !app.keyframes.picked.is_empty() && matches!(c.id, "delete" | "ripple-delete" | "comp-delete" | "node-delete") {
        return super::keyframes::delete(app);
    }
    if (c.on)(app) {
        (c.run)(app);
    }
}

/// Ends what is going on, the innermost first.
fn escape(app: &mut App) {
    if app.cinema {
        app.run("cinema");
    } else if app.page == Page::Color && (app.color.picking || app.color.wipe.is_some()) {
        app.color.picking = false;
        app.color.wipe = None;
    } else if app.drag.take().is_some() || app.doc.in_gesture() {
        app.doc.cancel();
        if let Some(h) = app.home.take() {
            app.player.seek(h);
        }
    } else {
        app.pick = Pick::None;
    }
}

/// Commands by subject, for the list of shortcuts and the menus.
pub const SUBJECTS: &[(&str, &[&str])] = &[
    (
        "Playback",
        &[
            "play", "play-back", "slower", "stop", "faster", "play-range", "loop", "frame-back", "frame-forward", "second-back",
            "second-forward", "previous-cut", "next-cut", "start", "end",
        ],
    ),
    (
        "Marks",
        &["mark-in", "mark-out", "mark-clip", "clear-in", "clear-out", "clear-marks", "go-in", "go-out", "marker", "edit-marker", "previous-marker", "next-marker"],
    ),
    (
        "Editing",
        &[
            "insert", "overwrite", "replace", "place-on-top", "append", "fit-to-fill", "ripple-overwrite", "swap-left", "swap-right", "split", "join", "delete", "ripple-delete", "trim-start",
            "trim-end", "ripple-start", "ripple-end", "select-edit", "cycle-edit", "extend-edit", "nudge-left", "nudge-right",
            "nudge-left-more", "nudge-right-more", "clip-up", "clip-down", "transition", "speed", "enable", "link", "undo", "redo",
            "cut", "copy", "paste", "paste-insert", "paste-attributes", "select-all", "select-none", "select-forward", "select-backward",
        ],
    ),
    (
        "Compound, Multicam and Subtitles",
        &[
            "compound", "decompose", "open-nested", "leave-nested", "multicam", "multicam-view", "angle-1", "angle-2", "angle-3", "angle-4",
            "angle-5", "angle-6", "angle-7", "angle-8", "angle-9", "sync-sound", "find-cuts", "stabilize", "freeze", "caption",
            "split-caption", "auto-captions", "record", "remove-pauses", "find-beats", "forget-beats", "even-loudness", "reframe",
        ],
    ),
    ("Tools and View", &["tool-select", "tool-trim", "tool-blade", "snapping", "linked", "keyframes", "zoom-in", "zoom-out", "zoom-fit", "cinema", "edit-index", "overview", "browser", "inspector-panel", "reset-layout", "page-media", "page-cut", "page-edit", "page-composite", "page-color", "page-audio", "page-deliver", "palette", "preferences"]),
    ("Color Page", &["node-serial", "node-parallel", "node-layer", "node-toggle", "node-delete", "bypass", "highlight", "grab-still"]),
    ("Compositing Page", &["comp-find", "comp-view", "comp-toggle", "comp-rename", "comp-duplicate", "comp-delete", "comp-fit"]),
    ("Files", &["new", "open", "save", "save-as", "import", "import-timeline", "export-timeline", "import-subtitles", "export-subtitles", "proxies", "find-missing", "versions", "project-settings", "new-timeline", "shortcuts", "quit"]),
];
