// SPDX-License-Identifier: GPL-3.0-or-later
//! Everything the menus, the keys and the command palette can do, in one table. A command is
//! named by its id; the names never change, because own shortcuts are saved under them.

use crate::app::*;
use crate::prefs::KeySet;
use crate::ui::composite;
use eframe::egui::Key;
use std::collections::{BTreeMap, HashMap};
use yc_core::edit::SourceEdit;
use yc_core::*;

pub struct Command {
    pub id: &'static str,
    pub label: &'static str,
    pub on: fn(&App) -> bool,
    pub run: fn(&mut App),
    /// Goes on while its key is held.
    pub repeats: bool,
    /// Only on this page; there it comes before a command of all pages.
    pub page: Option<Page>,
}

macro_rules! commands {
    ($($id:literal $label:literal $([$($opt:tt)*])? => $run:expr;)*) => {
        &[$(commands!(@one $id $label [$($($opt)*)?] $run)),*]
    };
    (@one $id:literal $label:literal [] $run:expr) => {
        Command { id: $id, label: $label, on: |_| true, run: $run, repeats: false, page: None }
    };
    (@one $id:literal $label:literal [repeats] $run:expr) => {
        Command { id: $id, label: $label, on: |_| true, run: $run, repeats: true, page: None }
    };
    (@one $id:literal $label:literal [color] $run:expr) => {
        Command { id: $id, label: $label, on: |_| true, run: $run, repeats: false, page: Some(Page::Color) }
    };
    (@one $id:literal $label:literal [comp] $run:expr) => {
        Command { id: $id, label: $label, on: |_| true, run: $run, repeats: false, page: Some(Page::Composite) }
    };
    (@one $id:literal $label:literal [if $on:expr] $run:expr) => {
        Command { id: $id, label: $label, on: $on, run: $run, repeats: false, page: None }
    };
}

fn sel(a: &App) -> bool {
    !a.selected().is_empty()
}

fn nested(a: &App) -> bool {
    a.selected().iter().any(|i| a.t().clip(*i).is_some_and(|c| c.nested_id().is_some()))
}

fn board(a: &App) -> bool {
    !a.clipboard.clips.is_empty()
}

pub static ALL: &[Command] = commands! {
    // File
    "new" "New Project" => |a| a.guarded(After::New);
    "open" "Open Project…" => |a| a.guarded(After::OpenDialog);
    "save" "Save" => |a| a.save(None);
    "save-as" "Save As…" => |a| a.save_as(None);
    "import" "Import Media…" => |a| a.import_dialog();
    "save-frame" "Save Frame as PNG…" => |a| a.still_dialog();
    "project-settings" "Project Settings…" => |a| a.open_settings();
    "shortcuts" "Keyboard Shortcuts" => |a| a.dialog = Some(Dialog::Shortcuts);
    "about" "About" => |a| a.dialog = Some(Dialog::Message(format!("{APP_NAME} {}", env!("CARGO_PKG_VERSION")), crate::ui::top::ABOUT.into()));
    "versions" "Earlier Versions…" [if |a| a.doc.path.is_some()] => |a| a.dialog = Some(Dialog::Versions(a.versions()));
    "find-missing" "Find Missing Media…" => |a| a.ask_path(|d| d.set_title("Look for missing media in").pick_folder(), |a, p| a.find_missing(p));
    "quit" "Quit" => |a| a.guarded(After::Quit);
    // Edit
    "undo" "Undo" [repeats] => |a| {
        a.drag = None;
        a.doc.undo();
    };
    "redo" "Redo" [repeats] => |a| _ = a.doc.redo();
    "cut" "Cut" [if sel] => |a| a.copy(true);
    "copy" "Copy" [if sel] => |a| a.copy(false);
    "paste" "Paste" [if board] => |a| a.paste(false);
    "paste-insert" "Paste Insert" [if board] => |a| a.paste(true);
    "paste-attributes" "Paste Attributes" [if |a| board(a) && sel(a)] => |a| a.paste_attributes();
    "delete" "Delete (leave gap)" => |a| a.delete(false);
    "ripple-delete" "Ripple Delete" => |a| a.delete(true);
    "delete-gaps" "Delete Gaps" => |a| _ = a.edit("Delete Gaps", |t| t.delete_gaps());
    "select-all" "Select All" => |a| a.select_all();
    "select-none" "Select Nothing" => |a| a.pick = Pick::None;
    "select-forward" "Select Clips Forward" => |a| a.select_from_playhead(true);
    "select-backward" "Select Clips Backward" => |a| a.select_from_playhead(false);
    // Clip
    "split" "Split at Playhead" => |a| a.blade();
    "join" "Join Clips" => |a| a.join();
    "trim-start" "Trim Start to Playhead" => |a| a.trim_to_playhead(Edge::Start, false);
    "trim-end" "Trim End to Playhead" => |a| a.trim_to_playhead(Edge::End, false);
    "ripple-start" "Ripple Trim Start to Playhead" => |a| a.trim_to_playhead(Edge::Start, true);
    "ripple-end" "Ripple Trim End to Playhead" => |a| a.trim_to_playhead(Edge::End, true);
    "extend-edit" "Extend Edit to Playhead" => |a| a.extend_edit();
    "speed" "Change Speed…" [if sel] => |a| crate::ui::top::open_speed(a);
    "transition" "Add Cross Dissolve" => |a| a.add_transition(TransitionKind::CrossDissolve);
    "enable" "Enable / Disable" [if sel] => |a| a.toggle_enabled();
    "link" "Link / Unlink" [if sel] => |a| a.toggle_link();
    "clip-up" "Move Clip One Track Up" => |a| a.move_tracks(true);
    "clip-down" "Move Clip One Track Down" => |a| a.move_tracks(false);
    "nudge-left" "Nudge One Frame Left" [repeats] => |a| a.nudge(-1);
    "nudge-right" "Nudge One Frame Right" [repeats] => |a| a.nudge(1);
    "nudge-left-more" "Nudge Five Frames Left" [repeats] => |a| a.nudge(-5);
    "nudge-right-more" "Nudge Five Frames Right" [repeats] => |a| a.nudge(5);
    "select-edit" "Select Nearest Edit Point" => |a| a.select_edit();
    "cycle-edit" "Change Trim Side" => |a| a.cycle_edit();
    // Timeline
    "insert" "Insert" => |a| a.source_edit(SourceEdit::Insert);
    "overwrite" "Overwrite" => |a| a.source_edit(SourceEdit::Overwrite);
    "replace" "Replace" => |a| a.source_edit(SourceEdit::Replace);
    "place-on-top" "Place on Top" => |a| a.source_edit(SourceEdit::PlaceOnTop);
    "append" "Append at End" => |a| a.source_edit(SourceEdit::Append);
    "fit-to-fill" "Fit to Fill (In to Out)" => |a| a.source_edit(SourceEdit::FitToFill);
    "ripple-overwrite" "Ripple Overwrite" => |a| a.source_edit(SourceEdit::RippleOverwrite);
    "swap-left" "Swap with the Clip Before" [if sel] => |a| a.swap(false);
    "swap-right" "Swap with the Clip After" [if sel] => |a| a.swap(true);
    "add-video-track" "Add Video Track" => |a| _ = a.edit("Add Track", |t| Ok(t.add_track(TrackKind::Video, None)));
    "add-audio-track" "Add Audio Track" => |a| _ = a.edit("Add Track", |t| Ok(t.add_track(TrackKind::Audio, None)));
    "add-subtitle-track" "Add Subtitle Track" => |a| _ = a.edit("Add Track", |t| Ok(t.add_track(TrackKind::Subtitle, None)));
    "delete-empty-tracks" "Delete Empty Tracks" => |a| _ = a.edit("Delete Empty Tracks", |t| {
        t.delete_empty_tracks();
        Ok(())
    });
    "new-timeline" "New Timeline" => |a| a.new_timeline();
    "duplicate-timeline" "Duplicate Timeline" => |a| a.duplicate_timeline();
    "delete-timeline" "Delete Timeline" [if |a| a.doc.project().timelines.len() > 1] => |a| a.delete_timeline();
    "compound" "New Compound Clip" [if sel] => |a| a.make_compound();
    "decompose" "Decompose in Place" [if nested] => |a| a.decompose();
    "open-nested" "Open in Timeline" [if nested] => |a| a.open_selected();
    "leave-nested" "Back to the Timeline Above" [if |a| !a.trail.is_empty()] => |a| a.leave_nested();
    "multicam" "New Multicam Clip…" [if |a| a.pool_pick.len() > 1] => |a| a.multicam_dialog();
    "multicam-view" "Show Cameras in the Viewer" => |a| a.multicam_view = !a.multicam_view;
    "sync-sound" "Line Up by Sound" [if sel] => |a| a.sync_by_sound();
    "find-cuts" "Find Cuts in the Clip" [if sel] => |a| a.find_cuts();
    "stabilize" "Stabilize" [if sel] => |a| a.steady();
    "freeze" "Freeze Frame" [if sel] => |a| a.freeze_frame();
    "proxies" "Create Proxies" [if |a| !a.pool_pick.is_empty()] => |a| {
        let ids = a.pool_pick.clone();
        a.make_proxies(&ids);
    };
    "remove-pauses" "Remove Pauses…" [if |a| a.has_sounds()] => |a| a.find_pauses();
    "find-beats" "Find the Beat" [if |a| a.has_sounds()] => |a| a.find_beats();
    "forget-beats" "Remove Beat Markers" [if |a| a.has_beats()] => |a| a.forget_beats();
    "even-loudness" "Even Out Loudness…" [if |a| a.has_sounds()] => |a| a.dialog = Some(Dialog::Loudness(-16.0));
    "reframe" "Change Shape (16:9, 9:16…)" => |a| {
        let t = a.t();
        let upright = t.width > t.height;
        a.dialog = Some(Dialog::Reframe { width: if upright { 1080 } else { 1920 }, height: if upright { 1920 } else { 1080 }, fill: true, copy: t.duration() > 0 });
    };
    // Subtitles and other programs
    "auto-captions" "Captions from Speech…" [if |a| a.t().duration() > 0] => |a| a.dialog = Some(Dialog::Speech { track: None, translate: false, letters: 42 });
    "caption" "Add Caption" => |a| a.add_caption();
    "split-caption" "Split Caption at Playhead" => |a| a.split_caption();
    "import-subtitles" "Import Subtitles…" => |a| a.import_subtitles_dialog();
    "export-subtitles" "Export Subtitles…" [if |a| !a.t().subtitle.is_empty()] => |a| a.save_subtitles_dialog(0);
    "import-timeline" "Import Timeline…" => |a| a.import_timeline_dialog();
    "export-timeline" "Export Timeline…" => |a| a.export_timeline_dialog();
    "record" "Record Voice-over" => |a| a.toggle_record();
    "angle-1" "Cut to Angle 1" => |a| a.choose_angle(0, true);
    "angle-2" "Cut to Angle 2" => |a| a.choose_angle(1, true);
    "angle-3" "Cut to Angle 3" => |a| a.choose_angle(2, true);
    "angle-4" "Cut to Angle 4" => |a| a.choose_angle(3, true);
    "angle-5" "Cut to Angle 5" => |a| a.choose_angle(4, true);
    "angle-6" "Cut to Angle 6" => |a| a.choose_angle(5, true);
    "angle-7" "Cut to Angle 7" => |a| a.choose_angle(6, true);
    "angle-8" "Cut to Angle 8" => |a| a.choose_angle(7, true);
    "angle-9" "Cut to Angle 9" => |a| a.choose_angle(8, true);
    // Mark
    "mark-in" "Mark In" => |a| a.mark(Edge::Start);
    "mark-out" "Mark Out" => |a| a.mark(Edge::End);
    "mark-clip" "Mark Clip" => |a| a.mark_clip();
    "clear-in" "Clear In" => |a| a.clear_marks(true, false);
    "clear-out" "Clear Out" => |a| a.clear_marks(false, true);
    "clear-marks" "Clear In and Out" => |a| a.clear_marks(true, true);
    "go-in" "Go to In" => |a| if let Some(f) = a.t().mark_in { a.go(f) };
    "go-out" "Go to Out" => |a| if let Some(f) = a.t().mark_out { a.go(f - 1) };
    "marker" "Add / Remove Marker" => |a| a.toggle_marker();
    "edit-marker" "Edit Marker…" => |a| {
        let f = a.playhead();
        if !a.t().markers.iter().any(|m| m.frame == f) {
            a.toggle_marker();
        }
        crate::ui::dialogs::edit_marker(a, f);
    };
    "next-marker" "Next Marker" => |a| a.go_marker(true);
    "previous-marker" "Previous Marker" => |a| a.go_marker(false);
    // Playback
    "play" "Play / Pause" => |a| a.toggle_play(1.0);
    "play-back" "Play Backwards" => |a| a.toggle_play(-1.0);
    "stop" "Stop" => |a| a.pause_all();
    "faster" "Play Forward, Faster" => |a| {
        if a.ctx.input(|i| i.key_down(Key::K)) { a.step(1) } else { a.shuttle(1.0) }
    };
    "slower" "Play Backwards, Faster" => |a| {
        if a.ctx.input(|i| i.key_down(Key::K)) { a.step(-1) } else { a.shuttle(-1.0) }
    };
    "play-range" "Play In to Out" => |a| if let Some(r) = a.t().marked_range() {
        a.pause_all();
        a.player.seek(r.0);
        a.player.play(1.0, Some(r));
    };
    "loop" "Loop" => |a| a.looping = !a.looping;
    "frame-back" "One Frame Back" [repeats] => |a| a.step(-1);
    "frame-forward" "One Frame Forward" [repeats] => |a| a.step(1);
    "second-back" "One Second Back" [repeats] => |a| a.step(-a.second());
    "second-forward" "One Second Forward" [repeats] => |a| a.step(a.second());
    "previous-cut" "Previous Cut" [repeats] => |a| a.go_edit(false);
    "next-cut" "Next Cut" [repeats] => |a| a.go_edit(true);
    "start" "Go to Start" => |a| a.go(0);
    "end" "Go to End" => |a| {
        let end = match (&a.source, a.viewer) {
            (Some(s), Viewer::Source) => s.frames - 1,
            _ => a.t().duration(),
        };
        a.go(end);
    };
    // View and tools
    "tool-select" "Selection Tool" => |a| a.tool = Tool::Select;
    "tool-trim" "Trim Tool" => |a| a.tool = Tool::Trim;
    "tool-blade" "Blade Tool" => |a| a.tool = Tool::Blade;
    "snapping" "Snapping" => |a| a.snapping = !a.snapping;
    "linked" "Linked Selection" => |a| a.linked = !a.linked;
    "zoom-in" "Zoom In" [repeats] => |a| a.zoom_by(1.5, None);
    "zoom-out" "Zoom Out" [repeats] => |a| a.zoom_by(1.0 / 1.5, None);
    "zoom-fit" "Zoom to Fit" => |a| a.zoom_fit();
    "cinema" "Full Screen Picture" => |a| {
        a.cinema = !a.cinema;
        a.ctx.send_viewport_cmd(eframe::egui::ViewportCommand::Fullscreen(a.cinema));
    };
    "edit-index" "Edit Index" => |a| a.index_open = !a.index_open;
    "safe-areas" "Safe Areas" => |a| {
        a.prefs.safe_areas = !a.prefs.safe_areas;
        a.apply_prefs();
    };
    "browser" "Browser" => |a| a.prefs.layout.browser = !a.prefs.layout.browser;
    "inspector-panel" "Inspector" => |a| a.prefs.layout.inspector = !a.prefs.layout.inspector;
    "overview" "Whole Timeline Above the Tracks" => |a| a.prefs.layout.overview = !a.prefs.layout.overview;
    "reset-layout" "Put All Panels Back" => |a| a.reset_layout();
    "page-media" "Go to: Large Media Browser" => |a| a.go_page(Page::Media);
    "page-cut" "Go to: Fast Cutting" => |a| a.go_page(Page::Cut);
    "page-edit" "Go to: Edit" => |a| a.go_page(Page::Edit);
    "page-composite" "Go to: Compositing" => |a| a.go_page(Page::Composite);
    "page-color" "Go to: Color" => |a| a.go_page(Page::Color);
    "page-audio" "Go to: Audio" => |a| a.go_page(Page::Audio);
    "page-deliver" "Go to: Export" => |a| a.go_page(Page::Deliver);
    "preferences" "Preferences…" => |a| a.dialog = Some(Dialog::Preferences(0));
    "palette" "Find a Command…" => |a| a.dialog = Some(Dialog::Palette(String::new(), 0));
    "forget-proxies" "Remove Proxies" [if |a| !a.pool_pick.is_empty()] => |a| {
        let ids = a.pool_pick.clone();
        a.forget_proxies(&ids);
    };
    "keyframes" "Keyframes" => |a| a.keyframes.open = !a.keyframes.open;
    // Color
    "node-serial" "Add Serial Node" [color] => |a| crate::ui::nodes::add_node(a, Join::Serial);
    "node-parallel" "Add Parallel Node" [color] => |a| crate::ui::nodes::add_node(a, Join::Parallel);
    "node-layer" "Add Layer Node" [color] => |a| crate::ui::nodes::add_node(a, Join::Layer);
    "node-toggle" "Switch the Node On or Off" [color] => |a| crate::ui::nodes::toggle_node(a);
    "node-delete" "Delete the Node" [color] => |a| {
        let i = a.color.node;
        crate::ui::nodes::remove_node(a, i);
    };
    "bypass" "Bypass All Grades" [color] => |a| a.color.bypass = !a.color.bypass;
    "highlight" "Show the Selection of the Node" [color] => |a| {
        a.color.show = if a.color.show.is_some() { None } else { Some(Show::Selection) };
    };
    "grab-still" "Grab Still" [color] => |a| a.grab_still();
    // Compositing
    "comp-find" "Add a Node…" [comp] => |a| {
        let at = a.ctx.input(|i| i.pointer.latest_pos()).unwrap_or_default();
        composite::open_finder(a, at, None, None);
    };
    "comp-view" "Keep the Node in the Viewer" [comp] => composite::view;
    "comp-toggle" "Switch the Nodes On or Off" [comp] => composite::toggle;
    "comp-rename" "Rename the Node" [comp] => composite::rename;
    "comp-duplicate" "Duplicate the Nodes" [comp] => composite::duplicate;
    "comp-delete" "Delete the Nodes" [comp] => composite::delete;
    "comp-fit" "Show the Whole Graph" [comp] => crate::ui::graph::fit;
};

pub fn find(id: &str) -> Option<&'static Command> {
    ALL.iter().find(|c| c.id == id)
}

/// Shortcuts of the standard set; several are separated by spaces.
const STANDARD: &[(&str, &str)] = &[
    ("new", "Ctrl+N"),
    ("open", "Ctrl+O"),
    ("save", "Ctrl+S"),
    ("save-as", "Ctrl+Shift+S"),
    ("import", "Ctrl+I"),
    ("project-settings", "Shift+9"),
    ("shortcuts", "F1"),
    ("quit", "Ctrl+Q"),
    ("undo", "Ctrl+Z"),
    ("redo", "Ctrl+Shift+Z"),
    ("cut", "Ctrl+X"),
    ("copy", "Ctrl+C"),
    ("paste", "Ctrl+V"),
    ("paste-insert", "Ctrl+Shift+V"),
    ("paste-attributes", "Alt+V"),
    ("delete", "Backspace"),
    ("ripple-delete", "Delete Shift+Backspace"),
    ("select-all", "Ctrl+A"),
    ("select-none", "Ctrl+Shift+A"),
    ("select-forward", "Y"),
    ("select-backward", "Ctrl+Y"),
    ("split", "Ctrl+\\ Ctrl+B"),
    ("join", "Alt+\\"),
    ("trim-start", "Shift+["),
    ("trim-end", "Shift+]"),
    ("ripple-start", "Ctrl+Shift+["),
    ("ripple-end", "Ctrl+Shift+]"),
    ("extend-edit", "E"),
    ("speed", "R"),
    ("transition", "Ctrl+T"),
    ("enable", "D"),
    ("link", "Ctrl+Alt+L"),
    ("clip-up", "Alt+Up"),
    ("clip-down", "Alt+Down"),
    ("nudge-left", ","),
    ("nudge-right", "."),
    ("nudge-left-more", "Shift+,"),
    ("nudge-right-more", "Shift+."),
    ("select-edit", "V"),
    ("cycle-edit", "U"),
    ("insert", "F9"),
    ("overwrite", "F10"),
    ("replace", "F11"),
    ("place-on-top", "F12"),
    ("append", "Shift+F12"),
    ("new-timeline", "Ctrl+Shift+N"),
    ("freeze", "Shift+R"),
    ("caption", "Ctrl+Alt+C"),
    ("split-caption", "Ctrl+Alt+\\"),
    ("leave-nested", "Ctrl+Alt+Up"),
    ("open-nested", "Ctrl+Alt+Down"),
    ("angle-1", "1"),
    ("angle-2", "2"),
    ("angle-3", "3"),
    ("angle-4", "4"),
    ("angle-5", "5"),
    ("angle-6", "6"),
    ("angle-7", "7"),
    ("angle-8", "8"),
    ("angle-9", "9"),
    ("mark-in", "I"),
    ("mark-out", "O"),
    ("mark-clip", "X"),
    ("clear-in", "Alt+I"),
    ("clear-out", "Alt+O"),
    ("clear-marks", "Alt+X"),
    ("go-in", "Shift+I"),
    ("go-out", "Shift+O"),
    ("marker", "M"),
    ("edit-marker", "Ctrl+M"),
    ("next-marker", "Shift+Down"),
    ("previous-marker", "Shift+Up"),
    ("play", "Space"),
    ("play-back", "Shift+Space"),
    ("stop", "K"),
    ("faster", "L"),
    ("slower", "J"),
    ("play-range", "Alt+/"),
    ("loop", "Ctrl+/"),
    ("frame-back", "Left"),
    ("frame-forward", "Right"),
    ("second-back", "Shift+Left"),
    ("second-forward", "Shift+Right"),
    ("previous-cut", "Up"),
    ("next-cut", "Down"),
    ("start", "Home"),
    ("end", "End"),
    ("tool-select", "A"),
    ("tool-trim", "T"),
    ("tool-blade", "B"),
    ("snapping", "N"),
    ("linked", "Ctrl+Shift+L"),
    ("zoom-in", "Ctrl+="),
    ("zoom-out", "Ctrl+-"),
    ("zoom-fit", "Shift+Z"),
    ("keyframes", "Ctrl+Shift+K"),
    ("cinema", "P"),
    ("edit-index", "Ctrl+Shift+I"),
    ("browser", "Ctrl+1"),
    ("inspector-panel", "Ctrl+4"),
    ("page-edit", "Shift+4"),
    ("page-composite", "Shift+5"),
    ("page-color", "Shift+6"),
    ("page-audio", "Shift+7"),
    ("page-deliver", "Shift+8 Ctrl+E"),
    ("preferences", "Ctrl+,"),
    ("palette", "Ctrl+Shift+P"),
    ("node-serial", "Alt+S"),
    ("node-parallel", "Alt+P"),
    ("node-layer", "Alt+L"),
    ("node-toggle", "Ctrl+D"),
    ("node-delete", "Delete Backspace"),
    ("bypass", "Shift+D"),
    ("highlight", "Shift+H"),
    ("grab-still", "Ctrl+Alt+G"),
    ("comp-find", "Shift+Space"),
    ("comp-view", "1"),
    ("comp-toggle", "Ctrl+P"),
    ("comp-rename", "F2"),
    ("comp-duplicate", "Ctrl+D"),
    ("comp-delete", "Delete Backspace"),
    ("comp-fit", "F"),
];

/// Where Premiere Pro puts things.
const PREMIERE: &[(&str, &str)] = &[
    ("tool-select", "V"),
    ("tool-blade", "C"),
    ("tool-trim", "B N"),
    ("split", "Ctrl+K"),
    ("transition", "Ctrl+D"),
    ("insert", ","),
    ("overwrite", "."),
    ("nudge-left", "Alt+Left"),
    ("nudge-right", "Alt+Right"),
    ("nudge-left-more", "Shift+Alt+Left"),
    ("nudge-right-more", "Shift+Alt+Right"),
    ("snapping", "S"),
    ("speed", "Ctrl+R"),
    ("trim-start", "Ctrl+Alt+Q"),
    ("trim-end", "Ctrl+Alt+W"),
    ("ripple-start", "Q"),
    ("ripple-end", "W"),
    ("ripple-delete", "Shift+Delete Shift+Backspace"),
    ("delete", "Delete Backspace"),
    ("zoom-in", "="),
    ("zoom-out", "-"),
    ("zoom-fit", "\\"),
    ("mark-clip", "X"),
    ("clear-marks", "Ctrl+Shift+X"),
    ("clear-in", "Ctrl+Shift+I"),
    ("clear-out", "Ctrl+Shift+O"),
    ("next-marker", "Shift+M"),
    ("previous-marker", "Ctrl+Shift+M"),
    ("select-edit", "Shift+T"),
    ("cycle-edit", "Ctrl+Shift+T"),
    ("enable", "Shift+E"),
    ("link", "Ctrl+L"),
    ("select-forward", "A"),
    ("select-backward", "Shift+A"),
    ("play-range", "Ctrl+Shift+Space"),
    ("paste-attributes", "Ctrl+Alt+V"),
    ("replace", ""),
    ("append", ""),
];

/// Where Final Cut Pro puts things.
const FINAL_CUT: &[(&str, &str)] = &[
    ("tool-select", "A"),
    ("tool-trim", "T"),
    ("tool-blade", "B"),
    ("split", "Ctrl+B"),
    ("insert", "W"),
    ("overwrite", "D"),
    ("place-on-top", "Q"),
    ("append", "E"),
    ("replace", "Shift+R"),
    ("freeze", "Alt+F"),
    ("extend-edit", "Shift+X"),
    ("enable", "V"),
    ("select-edit", ""),
    ("ripple-start", "Alt+["),
    ("ripple-end", "Alt+]"),
    ("ripple-delete", "Delete Backspace"),
    ("delete", "Shift+Delete Shift+Backspace"),
    ("speed", "Ctrl+R"),
    ("edit-marker", "Alt+M"),
    ("next-marker", "Ctrl+'"),
    ("previous-marker", "Ctrl+;"),
    ("second-back", "Shift+Left"),
    ("second-forward", "Shift+Right"),
    ("previous-cut", "Up ;"),
    ("next-cut", "Down '"),
    ("clear-marks", "Alt+X"),
    ("play-range", "/"),
    ("loop", "Ctrl+L"),
    ("project-settings", "Ctrl+J"),
    ("paste-attributes", "Ctrl+Shift+V"),
    ("paste-insert", "Alt+V"),
];

/// A key with the modifiers held.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Chord {
    pub command: bool,
    pub shift: bool,
    pub alt: bool,
    pub key: Key,
}

const NAMES: &[(&str, Key)] = &[
    ("[", Key::OpenBracket),
    ("]", Key::CloseBracket),
    ("\\", Key::Backslash),
    ("/", Key::Slash),
    ("=", Key::Equals),
    ("-", Key::Minus),
    (",", Key::Comma),
    (".", Key::Period),
    (";", Key::Semicolon),
    ("'", Key::Quote),
    ("`", Key::Backtick),
    ("Left", Key::ArrowLeft),
    ("Right", Key::ArrowRight),
    ("Up", Key::ArrowUp),
    ("Down", Key::ArrowDown),
    ("0", Key::Num0),
    ("1", Key::Num1),
    ("2", Key::Num2),
    ("3", Key::Num3),
    ("4", Key::Num4),
    ("5", Key::Num5),
    ("6", Key::Num6),
    ("7", Key::Num7),
    ("8", Key::Num8),
    ("9", Key::Num9),
];

impl Chord {
    pub fn new(key: Key, m: eframe::egui::Modifiers) -> Self {
        // The same key, whatever Shift makes of it.
        let key = match key {
            Key::OpenCurlyBracket => Key::OpenBracket,
            Key::CloseCurlyBracket => Key::CloseBracket,
            Key::Pipe => Key::Backslash,
            Key::Questionmark => Key::Slash,
            Key::Plus => Key::Equals,
            Key::Colon => Key::Semicolon,
            k => k,
        };
        Self { command: m.command, shift: m.shift, alt: m.alt, key }
    }

    pub fn parse(text: &str) -> Option<Self> {
        let mut c = Self { command: false, shift: false, alt: false, key: Key::Space };
        let mut rest = text;
        loop {
            if let Some(r) = rest.strip_prefix("Ctrl+") {
                (c.command, rest) = (true, r);
            } else if let Some(r) = rest.strip_prefix("Shift+") {
                (c.shift, rest) = (true, r);
            } else if let Some(r) = rest.strip_prefix("Alt+") {
                (c.alt, rest) = (true, r);
            } else {
                break;
            }
        }
        c.key = NAMES.iter().find(|n| n.0 == rest).map(|n| n.1).or_else(|| Key::from_name(rest))?;
        Some(c)
    }

    /// How it is saved, and how it is shown away from a Mac.
    pub fn text(self) -> String {
        let name = NAMES.iter().find(|n| n.1 == self.key).map_or(self.key.name(), |n| n.0);
        let m = |on: bool, t: &'static str| if on { t } else { "" };
        format!("{}{}{}{name}", m(self.command, "Ctrl+"), m(self.shift, "Shift+"), m(self.alt, "Alt+"))
    }

    pub fn shown(self) -> String {
        let t = self.text().replace("Left", "←").replace("Right", "→").replace("Up", "↑").replace("Down", "↓");
        if cfg!(target_os = "macos") { t.replace("Ctrl+", "⌘").replace("Shift+", "⇧").replace("Alt+", "⌥") } else { t }
    }
}

/// The shortcuts in use.
#[derive(Default)]
pub struct Keymap {
    by_key: HashMap<(Option<Page>, Chord), &'static Command>,
    by_id: BTreeMap<&'static str, Vec<Chord>>,
}

impl Keymap {
    /// The chosen set with the user's own shortcuts over it. A key that is given anew is taken
    /// from the command that had it.
    pub fn new(set: KeySet, own: &BTreeMap<String, String>) -> Self {
        let mut map = Self::default();
        let over: &[(&str, &str)] = match set {
            KeySet::Premiere => PREMIERE,
            KeySet::FinalCut => FINAL_CUT,
            _ => &[],
        };
        let own: Vec<(&str, &str)> = own.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        for list in [STANDARD, over, &own] {
            for (id, keys) in list {
                let Some(c) = find(id) else { continue };
                map.by_id.insert(c.id, Vec::new());
                map.by_key.retain(|_, x| x.id != c.id);
                for k in keys.split_whitespace().filter_map(Chord::parse) {
                    map.give(c, k);
                }
            }
        }
        map
    }

    fn give(&mut self, c: &'static Command, k: Chord) {
        if let Some(old) = self.by_key.insert((c.page, k), c) {
            if let Some(v) = self.by_id.get_mut(old.id) {
                v.retain(|x| *x != k);
            }
        }
        self.by_id.entry(c.id).or_default().push(k);
    }

    pub fn command(&self, page: Page, k: Chord) -> Option<&'static Command> {
        self.by_key.get(&(Some(page), k)).or_else(|| self.by_key.get(&(None, k))).copied()
    }

    pub fn keys(&self, id: &str) -> &[Chord] {
        self.by_id.get(id).map_or(&[], |v| v.as_slice())
    }

    /// The first shortcut of a command, for menus.
    pub fn shown(&self, id: &str) -> String {
        self.keys(id).first().map_or(String::new(), |k| k.shown())
    }
}

impl App {
    /// Runs a command by its name.
    pub fn run(&mut self, id: &str) {
        if let Some(c) = find(id).filter(|c| (c.on)(self)) {
            (c.run)(self);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_shortcut_names_a_command_and_a_key() {
        for (id, keys) in STANDARD.iter().chain(PREMIERE).chain(FINAL_CUT) {
            assert!(find(id).is_some(), "{id}");
            for k in keys.split_whitespace() {
                let c = Chord::parse(k).unwrap_or_else(|| panic!("{id}: {k}"));
                assert_eq!(c.text(), k);
            }
        }
        let ids: std::collections::BTreeSet<_> = ALL.iter().map(|c| c.id).collect();
        assert_eq!(ids.len(), ALL.len());
        // In the standard set no key is given twice.
        let mut seen = std::collections::BTreeSet::new();
        for (id, keys) in STANDARD {
            for k in keys.split_whitespace() {
                assert!(seen.insert((find(id).unwrap().page.map(|p| p as u8), k)), "{k} twice");
            }
        }
    }

    #[test]
    fn own_shortcuts_win() {
        let own = [("split".to_string(), "Space".to_string())].into();
        let m = Keymap::new(KeySet::Premiere, &own);
        let space = Chord::parse("Space").unwrap();
        assert_eq!(m.command(Page::Edit, space).unwrap().id, "split");
        assert!(m.keys("play").is_empty());
        assert_eq!(m.command(Page::Edit, Chord::parse("C").unwrap()).unwrap().id, "tool-blade");
        // The same key does something else on the Color page.
        let del = Chord::parse("Delete").unwrap();
        assert_eq!(m.command(Page::Color, del).unwrap().id, "node-delete");
        assert_eq!(m.command(Page::Edit, del).unwrap().id, "delete");
    }
}
