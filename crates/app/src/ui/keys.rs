// SPDX-License-Identifier: GPL-3.0-or-later
//! Keyboard shortcuts. They follow the original program's defaults.

use crate::app::*;
use eframe::egui::{Context, Event, Key};
use yc_core::edit::SourceEdit;
use yc_core::{Edge, TransitionKind};

pub fn handle(app: &mut App, ctx: &Context) {
    // Typing belongs to the text field, and an open question comes first.
    if ctx.text_edit_focused() || app.dialog.is_some() {
        return;
    }
    let events = ctx.input(|i| i.events.clone());
    for e in events {
        match e {
            Event::Copy | Event::Cut => {
                app.copy(e == Event::Cut);
                // The system clipboard must hold something, or Paste would never arrive.
                if !app.clipboard.clips.is_empty() {
                    ctx.copy_text(format!("{} clips", yc_core::APP_NAME));
                }
            }
            Event::Paste(_) => app.paste(ctx.input(|i| i.modifiers.shift)),
            Event::Key { key, pressed: true, repeat, modifiers: m, .. } => {
                let key = match key {
                    Key::OpenCurlyBracket => Key::OpenBracket,
                    Key::CloseCurlyBracket => Key::CloseBracket,
                    Key::Pipe => Key::Backslash,
                    Key::Questionmark => Key::Slash,
                    Key::Plus => Key::Equals,
                    k => k,
                };
                press(app, ctx, key, (m.command, m.shift, m.alt), repeat);
            }
            _ => {}
        }
    }
}

fn press(app: &mut App, ctx: &Context, key: Key, mods: (bool, bool, bool), repeat: bool) {
    const NO: (bool, bool, bool) = (false, false, false);
    const CMD: (bool, bool, bool) = (true, false, false);
    const SHIFT: (bool, bool, bool) = (false, true, false);
    const ALT: (bool, bool, bool) = (false, false, true);
    const CMD_SHIFT: (bool, bool, bool) = (true, true, false);
    const CMD_ALT: (bool, bool, bool) = (true, false, true);
    // These repeat while the key is held.
    match (mods, key) {
        (NO, Key::ArrowLeft) => return app.step(-1),
        (NO, Key::ArrowRight) => return app.step(1),
        (SHIFT, Key::ArrowLeft) => return app.step(-app.second()),
        (SHIFT, Key::ArrowRight) => return app.step(app.second()),
        (NO, Key::ArrowUp) => return app.go_edit(false),
        (NO, Key::ArrowDown) => return app.go_edit(true),
        (NO, Key::Comma) => return app.nudge(-1),
        (NO, Key::Period) => return app.nudge(1),
        (SHIFT, Key::Comma) => return app.nudge(-5),
        (SHIFT, Key::Period) => return app.nudge(5),
        (CMD, Key::Equals) => return app.zoom_by(1.5, None),
        (CMD, Key::Minus) => return app.zoom_by(1.0 / 1.5, None),
        (CMD, Key::Z) => {
            app.drag = None;
            app.doc.undo();
            return;
        }
        (CMD_SHIFT, Key::Z) => {
            app.doc.redo();
            return;
        }
        _ => {}
    }
    if repeat {
        return;
    }
    if app.page == Page::Color {
        use yc_core::{Join, Show};
        match (mods, key) {
            (ALT, Key::S) => return super::nodes::add_node(app, Join::Serial),
            (ALT, Key::P) => return super::nodes::add_node(app, Join::Parallel),
            (ALT, Key::L) => return super::nodes::add_node(app, Join::Layer),
            (CMD, Key::D) => return super::nodes::toggle_node(app),
            (SHIFT, Key::D) => {
                app.color.bypass = !app.color.bypass;
                return;
            }
            (SHIFT, Key::H) => {
                app.color.show = if app.color.show.is_some() { None } else { Some(Show::Selection) };
                return;
            }
            (CMD_ALT, Key::G) => return app.grab_still(),
            (NO, Key::Delete | Key::Backspace) => {
                let i = app.color.node;
                return super::nodes::remove_node(app, i);
            }
            (NO, Key::Escape) if app.color.picking || app.color.wipe.is_some() => {
                app.color.picking = false;
                app.color.wipe = None;
                return;
            }
            _ => {}
        }
    }
    match (mods, key) {
        (NO, Key::Space) => app.toggle_play(1.0),
        (SHIFT, Key::Space) => app.toggle_play(-1.0),
        (NO, Key::K) => app.pause_all(),
        (NO, Key::L) => {
            if ctx.input(|i| i.key_down(Key::K)) { app.step(1) } else { app.shuttle(1.0) }
        }
        (NO, Key::J) => {
            if ctx.input(|i| i.key_down(Key::K)) { app.step(-1) } else { app.shuttle(-1.0) }
        }
        (CMD, Key::Slash) => app.looping = !app.looping,
        (ALT, Key::Slash) => {
            if let Some(r) = app.t().marked_range() {
                app.pause_all();
                app.player.seek(r.0);
                app.player.play(1.0, Some(r));
            }
        }
        (NO, Key::Home) => app.go(0),
        (NO, Key::End) => {
            let end = match (&app.source, app.viewer) {
                (Some(s), Viewer::Source) => s.frames - 1,
                _ => app.t().duration(),
            };
            app.go(end);
        }
        (SHIFT, Key::ArrowUp) => app.go_marker(false),
        (SHIFT, Key::ArrowDown) => app.go_marker(true),
        (NO, Key::I) => app.mark(Edge::Start),
        (NO, Key::O) => app.mark(Edge::End),
        (NO, Key::X) => app.mark_clip(),
        (ALT, Key::I) => app.clear_marks(true, false),
        (ALT, Key::O) => app.clear_marks(false, true),
        (ALT, Key::X) => app.clear_marks(true, true),
        (SHIFT, Key::I) => {
            if let Some(f) = app.t().mark_in {
                app.go(f);
            }
        }
        (SHIFT, Key::O) => {
            if let Some(f) = app.t().mark_out {
                app.go(f - 1);
            }
        }
        (NO, Key::M) => app.toggle_marker(),
        (CMD, Key::M) => {
            let f = app.playhead();
            if !app.t().markers.iter().any(|m| m.frame == f) {
                app.toggle_marker();
            }
            super::dialogs::edit_marker(app, f);
        }
        (NO, Key::A) => app.tool = Tool::Select,
        (NO, Key::T) => app.tool = Tool::Trim,
        (NO, Key::B) => app.tool = Tool::Blade,
        (NO, Key::N) => app.snapping = !app.snapping,
        (CMD_SHIFT, Key::L) => app.linked = !app.linked,
        (CMD_ALT, Key::L) => app.toggle_link(),
        (CMD, Key::Backslash) => app.blade(),
        (ALT, Key::Backslash) => app.join(),
        (SHIFT, Key::OpenBracket) => app.trim_to_playhead(Edge::Start, false),
        (SHIFT, Key::CloseBracket) => app.trim_to_playhead(Edge::End, false),
        (CMD_SHIFT, Key::OpenBracket) => app.trim_to_playhead(Edge::Start, true),
        (CMD_SHIFT, Key::CloseBracket) => app.trim_to_playhead(Edge::End, true),
        (NO, Key::E) => app.extend_edit(),
        (NO, Key::V) => app.select_edit(),
        (NO, Key::U) => app.cycle_edit(),
        (NO, Key::Backspace) => app.delete(false),
        (NO, Key::Delete) | (SHIFT, Key::Backspace) => app.delete(true),
        (CMD, Key::A) => app.select_all(),
        (CMD_SHIFT, Key::A) => app.pick = Pick::None,
        (NO, Key::Y) => app.select_from_playhead(true),
        (CMD, Key::Y) => app.select_from_playhead(false),
        (NO, Key::D) => app.toggle_enabled(),
        (NO, Key::R) if !app.selected().is_empty() => super::top::open_speed(app),
        (ALT, Key::V) => app.paste_attributes(),
        (ALT, Key::ArrowUp) => app.move_tracks(true),
        (ALT, Key::ArrowDown) => app.move_tracks(false),
        (CMD, Key::T) => app.add_transition(TransitionKind::CrossDissolve),
        (NO, Key::F9) => app.source_edit(SourceEdit::Insert),
        (NO, Key::F10) => app.source_edit(SourceEdit::Overwrite),
        (NO, Key::F11) => app.source_edit(SourceEdit::Replace),
        (NO, Key::F12) => app.source_edit(SourceEdit::PlaceOnTop),
        (SHIFT, Key::F12) => app.source_edit(SourceEdit::Append),
        (SHIFT, Key::Z) => app.zoom_fit(),
        (CMD, Key::N) => app.guarded(After::New),
        (CMD, Key::O) => app.guarded(After::OpenDialog),
        (CMD, Key::S) => app.save(None),
        (CMD_SHIFT, Key::S) => app.save_as(None),
        (CMD, Key::I) => app.import_dialog(),
        (CMD_SHIFT, Key::N) => app.new_timeline(),
        (CMD, Key::Q) => app.guarded(After::Quit),
        (NO, Key::F1) => app.dialog = Some(Dialog::Shortcuts),
        (NO, Key::Escape) => {
            if app.drag.take().is_some() || app.doc.in_gesture() {
                app.doc.cancel();
                if let Some(h) = app.home.take() {
                    app.player.seek(h);
                }
            } else {
                app.pick = Pick::None;
            }
        }
        _ => {}
    }
}

pub const LIST: &[(&str, &[(&str, &str)])] = &[
    (
        "Playback",
        &[
            ("Space", "Play / pause"),
            ("J  K  L", "Back, pause, forward; again for 2x, 4x, 8x"),
            ("← →", "One frame"),
            ("Shift+← →", "One second"),
            ("↑ ↓", "Previous / next cut"),
            ("Home  End", "Start / end"),
            ("Ctrl+/", "Loop"),
        ],
    ),
    (
        "Marks",
        &[
            ("I  O", "Mark in / out"),
            ("X", "Mark clip"),
            ("Alt+X", "Clear in and out"),
            ("M", "Marker"),
            ("Ctrl+M", "Edit marker"),
            ("Shift+↑ ↓", "Previous / next marker"),
        ],
    ),
    (
        "Editing",
        &[
            ("F9  F10  F11  F12", "Insert, overwrite, replace, place on top"),
            ("Shift+F12", "Append at end"),
            ("Ctrl+\\", "Split at playhead"),
            ("Alt+\\", "Join clips"),
            ("Backspace", "Delete, leave a gap"),
            ("Delete", "Ripple delete"),
            ("Shift+[ ]", "Trim start / end to playhead"),
            ("Ctrl+Shift+[ ]", "Ripple trim to playhead"),
            ("V  U  E", "Select, cycle, extend edit point"),
            (",  .", "Nudge or trim one frame (Shift: five)"),
            ("Alt+↑ ↓", "Move clip one track"),
            ("Ctrl+T", "Cross dissolve"),
            ("R", "Change speed"),
            ("D", "Enable / disable clip"),
            ("Alt+V", "Paste attributes"),
        ],
    ),
    (
        "Tools and view",
        &[
            ("A  T  B", "Select, trim, blade"),
            ("N", "Snapping"),
            ("Ctrl+Shift+L", "Linked selection"),
            ("Ctrl+= −", "Zoom"),
            ("Shift+Z", "Zoom to fit, and back"),
            ("Alt+wheel", "Zoom at the pointer"),
            ("Ctrl+wheel", "Scroll in time"),
        ],
    ),
];
