// SPDX-License-Identifier: GPL-3.0-or-later
//! The timeline: tool bar, ruler, track headers and clips, and every mouse gesture on them.
//! A gesture always starts over from the timeline as it was at the press, so dragging back and
//! forth never damages what it passes over; Esc puts everything back.

use super::widgets::*;
use crate::app::*;
use crate::lang::tr;
use crate::theme::*;
use eframe::egui::{
    self, pos2, vec2, Align2, Color32, CursorIcon, FontId, Painter, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui,
};
use std::sync::Arc;
use yc_core::edit::SourceEdit;
use yc_core::time::timecode;
use yc_core::*;
use yc_media::THUMB_HEIGHT;

const HEADER_W: f32 = 158.0;
const RULER_H: f32 = 34.0;
const VIDEO_H: f32 = 58.0;
const AUDIO_H: f32 = 52.0;
const SUBTITLE_H: f32 = 30.0;
const DIVIDER: f32 = 8.0;
const SNAP: f64 = 8.0;
const EDGE: f32 = 6.0;

#[derive(Clone, Debug)]
pub enum Drag {
    Scrub,
    /// `at`: frame under the pointer at the press, `row`: track under it.
    Move { ids: Vec<Id>, clip: Id, at: f64, row: TrackRef, moved: bool },
    Trim { ids: Vec<Id>, edge: Edge, from: i64, at: f64, ripple: bool },
    Roll { left: Vec<Id>, from: i64, at: f64 },
    Slip { ids: Vec<Id>, at: f64 },
    Slide { ids: Vec<Id>, at: f64 },
    Band { from: Pos2, start_scroll: f64, keep: Vec<Id> },
    Fade { id: Id, edge: Edge },
    Volume { id: Id, from: f64, y: f32 },
    TransitionLength { id: Id, edge: Edge, cut: i64 },
    Marker { index: usize },
    TrackHeight { row: TrackRef, from: f32, y: f32 },
    /// A key of a track's volume automation, by its frame at the press.
    AutoKey { track: Id, frame: i64 },
    Pan { scroll: f64, up: f32, from: Pos2 },
}

/// What lies under the pointer.
#[derive(Clone, Debug, PartialEq)]
enum Hit {
    Clip { id: Id, name_band: bool },
    Edge { id: Id, edge: Edge },
    Cut { left: Id },
    Fade { id: Id, edge: Edge },
    Volume { id: Id },
    Transition { id: Id, edge: Edge },
    TransitionEdge { id: Id, edge: Edge },
    AutoKey { track: Id, frame: i64 },
    AutoLine { track: Id },
    Track(TrackRef),
    Nothing,
}

struct Rows {
    rows: Vec<(TrackRef, Rect)>,
    divider: f32,
    total: f32,
}

struct Geo {
    area: Rect,
    scroll: f64,
    zoom: f64,
}

impl Geo {
    fn x(&self, frame: f64) -> f32 {
        self.area.left() + ((frame - self.scroll) * self.zoom) as f32
    }
    fn frame(&self, x: f32) -> f64 {
        self.scroll + (x - self.area.left()) as f64 / self.zoom
    }
}

fn track_height(t: &Track, kind: TrackKind) -> f32 {
    match kind {
        _ if t.height > 0.0 => t.height,
        TrackKind::Video => VIDEO_H,
        TrackKind::Audio => AUDIO_H,
        TrackKind::Subtitle => SUBTITLE_H,
    }
}

fn rows(t: &Timeline, area: Rect, up: f32) -> Rows {
    let (mut rows, mut y) = (Vec::new(), area.top() - up);
    let mut add = |r: TrackRef, y: &mut f32| {
        let h = track_height(t.track(r).unwrap(), r.kind);
        rows.push((r, Rect::from_min_size(pos2(area.left(), *y), vec2(area.width(), h - 1.0))));
        *y += h;
    };
    (0..t.subtitle.len()).rev().for_each(|i| add(TrackRef::subtitle(i), &mut y));
    (0..t.video.len()).rev().for_each(|i| add(TrackRef::video(i), &mut y));
    let divider = y;
    y += DIVIDER;
    (0..t.audio.len()).for_each(|i| add(TrackRef::audio(i), &mut y));
    Rows { rows, divider, total: y - (area.top() - up) }
}

impl Rows {
    fn at(&self, y: f32) -> Option<TrackRef> {
        self.rows.iter().find(|r| r.1.top() <= y && y < r.1.bottom() + 1.0).map(|r| r.0)
    }
    fn rect(&self, r: TrackRef) -> Option<Rect> {
        self.rows.iter().find(|x| x.0 == r).map(|x| x.1)
    }
    /// The track under `y`, or the one that a drop beyond the outer tracks would create.
    fn target(&self, y: f32, kind: TrackKind, count: usize) -> TrackRef {
        if let Some(r) = self.at(y).filter(|r| r.kind == kind) {
            return r;
        }
        let video = kind != TrackKind::Audio;
        let first = self.rows.iter().filter(|r| r.0.kind == kind).map(|r| r.1);
        let (top, bottom) = first.fold((f32::MAX, f32::MIN), |m, r| (m.0.min(r.top()), m.1.max(r.bottom())));
        let index = match (video, y < top, y > bottom) {
            (true, true, _) | (false, _, true) => count,
            (true, _, _) => 0,
            (false, _, _) => 0,
        };
        TrackRef { kind, index }
    }
}

pub fn show(app: &mut App, ui: &mut Ui) {
    toolbar(app, ui);
    let full = ui.available_rect_before_wrap();
    let area = Rect::from_min_max(full.min + vec2(HEADER_W, RULER_H), full.max - vec2(0.0, 10.0));
    if area.width() < 50.0 || area.height() < 20.0 {
        return;
    }
    app.view.width = area.width();
    if std::mem::take(&mut app.view.fit_next) {
        app.fit();
    }
    // Page turns while playing.
    if app.player.is_playing() && app.drag.is_none() {
        let f = app.playhead();
        app.reveal(f);
    }
    let t = app.doc.project().timeline().clone();
    let mut geo = Geo { area, scroll: app.view.scroll, zoom: app.view.zoom };
    let layout = rows(&t, area, app.view.up);
    app.view.up = app.view.up.clamp(0.0, (layout.total - area.height()).max(0.0));

    let id = ui.scope_id().with("tracks");
    let resp = ui.interact(area, id, Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, "Timeline tracks"));
    wheel_input(app, ui, &geo, &layout);
    gestures(app, ui, &resp, &geo, &layout, &t);
    geo.scroll = app.view.scroll;
    geo.zoom = app.view.zoom;

    // The gesture may have changed the timeline: draw the new one.
    let t = app.doc.project().timeline().clone();
    let layout = rows(&t, area, app.view.up);
    draw_tracks(app, ui, &geo, &layout, &t);
    ruler(app, ui, Rect::from_min_max(pos2(area.left(), full.top()), pos2(area.right(), area.top())), &geo, &t);
    headers(app, ui, Rect::from_min_max(pos2(full.left(), area.top()), pos2(area.left(), area.bottom())), &layout, &t);
    corner(app, ui, Rect::from_min_size(full.min, vec2(HEADER_W, RULER_H)), &t);
    drops(app, ui, &resp, &geo, &layout, &t);
    overlay(app, ui, &geo, &t);
    scroll_bar(app, ui, Rect::from_min_max(pos2(area.left(), area.bottom()), full.max), &t);
}

fn rule(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(9.0, 20.0), Sense::hover());
    ui.painter().vline(r.center().x, r.y_range().shrink(2.0), Stroke::new(1.0, th().gray(58)));
}

/// A button for a command, as good as the command is at the moment.
fn act(app: &mut App, ui: &mut Ui, id: &str, icon: Icon, tip: &str) {
    let Some(c) = crate::commands::find(id) else { return };
    let keys = app.keymap.shown(id);
    let tip = if keys.is_empty() { tr(tip).to_string() } else { format!("{} ({keys})", tr(tip)) };
    if ui.add_enabled_ui((c.on)(app), |ui| icon_button(ui, icon, false, &tip)).inner.clicked() {
        (c.run)(app);
    }
}

fn toolbar(app: &mut App, ui: &mut Ui) {
    // What is used least goes first when the window is narrow.
    let room = ui.available_width();
    bar(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        super::top::step_button(app, ui, "undo", Icon::Undo);
        super::top::step_button(app, ui, "redo", Icon::Redo);
        rule(ui);
        for (tool, icon, tip) in [
            (Tool::Select, Icon::Arrow, "Selection tool (A)"),
            (Tool::Trim, Icon::Trim, "Trim tool (T): ripple, roll, slip and slide"),
            (Tool::Blade, Icon::Blade, "Blade tool (B)"),
        ] {
            if icon_button(ui, icon, app.tool == tool, tip).clicked() {
                app.tool = tool;
            }
        }
        rule(ui);
        act(app, ui, "split", Icon::Split, "Split at the playhead");
        act(app, ui, "ripple-delete", Icon::Trash, "Delete and close the gap");
        if room > 820.0 {
            act(app, ui, "speed", Icon::Gauge, "Change the speed");
            act(app, ui, "freeze", Icon::Freeze, "Freeze the picture");
            act(app, ui, "transition", Icon::Dissolve, "Cross dissolve at the nearest cut");
        }
        rule(ui);
        if room > 940.0 {
            for (mode, icon, tip) in [
                (SourceEdit::Insert, Icon::Insert, "Insert (F9)"),
                (SourceEdit::Overwrite, Icon::Overwrite, "Overwrite (F10)"),
                (SourceEdit::PlaceOnTop, Icon::OnTop, "Place on top (F12)"),
            ] {
                if icon_button(ui, icon, false, tip).clicked() {
                    app.source_edit(mode);
                }
            }
            rule(ui);
        }
        act(app, ui, "marker", Icon::Marker, "Marker");
        if icon_button(ui, Icon::Magnet, app.snapping, "Snapping (N)").clicked() {
            app.snapping = !app.snapping;
        }
        if icon_button(ui, Icon::Link, app.linked, "Linked selection (Ctrl+Shift+L)").clicked() {
            app.linked = !app.linked;
        }
        if icon_button(ui, Icon::Loop, app.looping, "Loop (Ctrl+/)").clicked() {
            app.looping = !app.looping;
        }
        if !app.trail.is_empty() {
            rule(ui);
            let p = app.doc.project().clone();
            let names: Vec<String> = app.trail.iter().filter_map(|t| p.timeline_by_id(t.0)).map(|t| t.name.clone()).collect();
            if labelled(ui, Icon::Prev, &names.join(" › "), "Back to the Timeline Above").clicked() {
                app.leave_nested();
            }
            ui.label(egui::RichText::new(&p.timeline().name).font(heavy(12.5)).color(th().bright));
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if icon_button(ui, Icon::Plus, false, "Zoom in (Ctrl+=)").clicked() {
                app.zoom_by(1.5, None);
            }
            let mut z = app.view.zoom.ln();
            ui.spacing_mut().slider_width = if room > 900.0 { 110.0 } else { 60.0 };
            let s = ui.add(egui::Slider::new(&mut z, 0.01f64.ln()..=48f64.ln()).show_value(false)).named("Zoom");
            if s.changed() {
                app.zoom_by(z.exp() / app.view.zoom, None);
            }
            if icon_button(ui, Icon::Minus, false, "Zoom out (Ctrl+−)").clicked() {
                app.zoom_by(1.0 / 1.5, None);
            }
            if icon_button(ui, Icon::Fit, false, "Zoom to fit (Shift+Z)").clicked() {
                app.zoom_fit();
            }
            rule(ui);
            if matches!(app.page, Page::Edit) && icon_button(ui, Icon::Overview, app.prefs.layout.overview, "Show the whole timeline above the tracks").clicked() {
                app.prefs.layout.overview = !app.prefs.layout.overview;
            }
            if !matches!(app.page, Page::Audio) && icon_button(ui, Icon::Curve, app.keyframes.open, "Keyframes and curves (Ctrl+Shift+K)").clicked() {
                app.run("keyframes");
            }
            let b = icon_button(ui, Icon::List, false, "Tracks");
            egui::Popup::menu(&b).show(|ui| {
                super::top::entries(app, ui, &["add-video-track", "add-audio-track", "add-subtitle-track", "-", "delete-empty-tracks"]);
                ui.separator();
                ui.label(egui::RichText::new(tr("Height of the tracks")).color(th().dim).small());
                for (name, k) in [("Low", 0.6), ("Usual", 1.0), ("High", 1.7)] {
                    if ui.button(tr(name)).clicked() {
                        app.edit("Track Heights", |t| {
                            for (v, h) in [(&mut t.video, VIDEO_H), (&mut t.audio, AUDIO_H)] {
                                v.iter_mut().for_each(|x| x.height = if k == 1.0 { 0.0 } else { (h * k).round() });
                            }
                            Ok(())
                        });
                        ui.close();
                    }
                }
            });
        });
    });
}

fn wheel_input(app: &mut App, ui: &Ui, geo: &Geo, layout: &Rows) {
    let Some(p) = ui.ctx().pointer_hover_pos().filter(|p| geo.area.expand2(vec2(0.0, RULER_H)).contains(*p)) else { return };
    if !ui.rect_contains_pointer(geo.area.expand2(vec2(0.0, RULER_H))) {
        return;
    }
    let (delta, zoom, m) = ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta(), i.modifiers));
    let time = |app: &mut App, d: f32| {
        app.view.scroll = (app.view.scroll - d as f64 / app.view.zoom).max(0.0);
    };
    if m.alt && (delta.y != 0.0 || delta.x != 0.0) {
        app.zoom_by(((delta.y + delta.x) as f64 / 180.0).exp(), Some(geo.frame(p.x)));
    } else if zoom != 1.0 {
        // The window turns Ctrl+wheel into a zoom; here it scrolls in time. A pinch zooms.
        if m.command {
            time(app, zoom.ln() * 220.0);
        } else {
            app.zoom_by(zoom as f64, Some(geo.frame(p.x)));
        }
    } else {
        if delta.x != 0.0 {
            time(app, delta.x);
        }
        let most = (layout.total - geo.area.height()).max(0.0);
        app.view.up = (app.view.up - delta.y).clamp(0.0, most);
    }
}

// ---- hit testing ----------------------------------------------------------------------------

fn transition_span(t: &Track, i: usize, edge: Edge) -> Option<(i64, i64)> {
    let c = &t.clips[i];
    match edge {
        Edge::Start => {
            let x = c.transition_in?;
            let cut = i > 0 && t.clips[i - 1].end() == c.start;
            let a = if cut { c.start - x.before_cut() } else { c.start };
            Some((a, a + x.duration))
        }
        Edge::End => c.transition_out.map(|x| (c.end() - x.duration, c.end())),
    }
}

fn volume_y(r: Rect, db: f64) -> f32 {
    // +12 dB at the top, silence at the bottom, 0 dB a third down.
    let k = if db >= 0.0 { 0.33 * (1.0 - (db / 12.0).min(1.0)) } else { 0.33 + 0.67 * (1.0 - 10f64.powf(db / 30.0)) };
    r.top() + 15.0 + (r.height() - 18.0) * k as f32
}

fn volume_from_y(y: f32, r: Rect) -> f64 {
    let k = (((y - r.top() - 15.0) / (r.height() - 18.0)) as f64).clamp(0.0, 1.0);
    if k <= 0.33 {
        12.0 * (1.0 - k / 0.33)
    } else {
        let g = 1.0 - (k - 0.33) / 0.67;
        if g < 0.001 { -96.0 } else { (30.0 * g.log10()).max(-96.0) }
    }
}

fn hit(app: &App, geo: &Geo, layout: &Rows, t: &Timeline, p: Pos2) -> Hit {
    let Some(r) = layout.at(p.y) else { return Hit::Nothing };
    let track = t.track(r).unwrap();
    if track.locked {
        return Hit::Track(r);
    }
    let row = layout.rect(r).unwrap();
    let f = geo.frame(p.x);
    if let Some(a) = curve(app, r, track) {
        let near = |k: &&Key| pos2(geo.x(k.frame as f64), volume_y(row, k.value)).distance(p) < 7.0;
        if let Some(k) = a.keys.iter().find(near) {
            return Hit::AutoKey { track: track.id, frame: k.frame };
        }
        if app.tool == Tool::Select && (p.y - volume_y(row, a.at_f(f))).abs() < 3.5 {
            return Hit::AutoLine { track: track.id };
        }
    }
    // Transitions lie on top of the clips, in the upper part of the row.
    for (i, c) in track.clips.iter().enumerate() {
        for edge in [Edge::Start, Edge::End] {
            if let Some((a, b)) = transition_span(track, i, edge) {
                let (x0, x1) = (geo.x(a as f64), geo.x(b as f64));
                if p.x >= x0 && p.x <= x1 && p.y < row.top() + row.height() * 0.6 {
                    let near = (p.x - x0).abs() < 5.0 || (p.x - x1).abs() < 5.0;
                    if near && x1 - x0 > 16.0 {
                        return Hit::TransitionEdge { id: c.id, edge };
                    }
                    return Hit::Transition { id: c.id, edge };
                }
            }
        }
    }
    let i = track.clips.partition_point(|c| (c.end() as f64) <= f);
    let near = |c: &Clip, edge: Edge| {
        let x = geo.x(if edge == Edge::Start { c.start } else { c.end() } as f64);
        (p.x - x).abs()
    };
    let wide = |c: &Clip| geo.zoom * c.duration as f64 > 18.0;
    if let Some(c) = track.clips.get(i).filter(|c| c.start as f64 <= f) {
        let at = |frame: i64| (p.x - geo.x(frame as f64)).abs() < 7.0 && p.y < row.top() + 13.0;
        if wide(c) && app.tool == Tool::Select && geo.zoom * c.duration as f64 > 40.0 && r.kind != TrackKind::Subtitle {
            // The handles rest in the upper corners, a little inside so the edges stay free.
            if c.fade_in > 0 && at(c.start + c.fade_in) || c.fade_in == 0 && (p.x - geo.x(c.start as f64) - 12.0).abs() < 5.0 && p.y < row.top() + 11.0 {
                return Hit::Fade { id: c.id, edge: Edge::Start };
            }
            if c.fade_out > 0 && at(c.end() - c.fade_out) || c.fade_out == 0 && (geo.x(c.end() as f64) - p.x - 12.0).abs() < 5.0 && p.y < row.top() + 11.0 {
                return Hit::Fade { id: c.id, edge: Edge::End };
            }
        }
        if wide(c) && app.tool != Tool::Blade {
            if near(c, Edge::Start) < EDGE {
                let cut = i > 0 && track.clips[i - 1].end() == c.start;
                if cut && near(c, Edge::Start) < 2.5 {
                    return Hit::Cut { left: track.clips[i - 1].id };
                }
                return Hit::Edge { id: c.id, edge: Edge::Start };
            }
            if near(c, Edge::End) < EDGE {
                let cut = track.clips.get(i + 1).is_some_and(|n| n.start == c.end());
                if cut && near(c, Edge::End) < 2.5 {
                    return Hit::Cut { left: c.id };
                }
                return Hit::Edge { id: c.id, edge: Edge::End };
            }
        }
        if r.kind == TrackKind::Audio && app.tool == Tool::Select && wide(c) {
            let db = c.params.at_f(ParamId::Volume, f - c.start as f64);
            if (p.y - volume_y(row, db)).abs() < 3.5 {
                return Hit::Volume { id: c.id };
            }
        }
        return Hit::Clip { id: c.id, name_band: p.y > row.bottom() - 17.0 };
    }
    Hit::Track(r)
}

/// The automation curve shown over a track, if any.
fn curve<'a>(app: &App, r: TrackRef, track: &'a Track) -> Option<&'a Anim> {
    let shown = r.kind == TrackKind::Audio && app.sound.show_curves;
    track.automation.get(&Auto::Volume).filter(|a| shown && a.is_animated())
}

// ---- gestures -------------------------------------------------------------------------------

/// The nearest snap target within reach of any of `frames`: how far to move, and the target.
fn snap(app: &App, t: &Timeline, frames: &[f64], skip: &[Id], shift: bool, playhead: bool) -> Option<(f64, i64)> {
    if app.snapping == shift {
        return None;
    }
    let reach = SNAP / app.view.zoom;
    let points = t.snap_points(skip, playhead.then(|| app.home.unwrap_or(app.playhead())));
    let mut best: Option<(f64, i64)> = None;
    for f in frames {
        let i = points.partition_point(|p| (*p as f64) < *f);
        for p in [i.checked_sub(1).map(|i| points[i]), points.get(i).copied()].into_iter().flatten() {
            let d = p as f64 - f;
            if d.abs() <= reach && best.is_none_or(|b| d.abs() < b.0.abs()) {
                best = Some((d, p));
            }
        }
    }
    best
}

fn gestures(app: &mut App, ui: &mut Ui, resp: &Response, geo: &Geo, layout: &Rows, t: &Timeline) {
    let (m, middle) = ui.input(|i| (i.modifiers, i.pointer.middle_down()));
    let pointer = ui.ctx().pointer_interact_pos();
    let hover = resp.hover_pos();

    if let (Some(p), None) = (hover, &app.drag) {
        let h = hit(app, geo, layout, t, p);
        let cursor = match (&h, app.tool) {
            (Hit::Edge { .. } | Hit::TransitionEdge { .. }, _) => CursorIcon::ResizeHorizontal,
            (Hit::Cut { .. }, _) => CursorIcon::ResizeColumn,
            (Hit::Volume { .. } | Hit::AutoLine { .. }, _) => CursorIcon::ResizeVertical,
            (Hit::AutoKey { .. }, _) => CursorIcon::Move,
            (Hit::Fade { .. }, _) => CursorIcon::PointingHand,
            (Hit::Clip { .. }, Tool::Trim) => CursorIcon::AllScroll,
            (Hit::Clip { .. }, Tool::Blade) => CursorIcon::VerticalText,
            _ => CursorIcon::Default,
        };
        ui.ctx().set_cursor_icon(cursor);
        ui.data_mut(|d| d.insert_temp(resp.id.with("hit"), format!("{h:?}")));
    }

    if resp.drag_started_by(egui::PointerButton::Middle) || (middle && resp.hovered() && app.drag.is_none()) {
        if let Some(p) = pointer {
            app.drag = Some(Drag::Pan { scroll: app.view.scroll, up: app.view.up, from: p });
        }
    }
    let pressed = ui.input(|i| i.pointer.primary_pressed());
    if let (true, Some(p), None) = (pressed && resp.contains_pointer(), pointer, &app.drag) {
        app.viewer = Viewer::Timeline;
        app.home = Some(app.playhead());
        press(app, geo, layout, t, p, m);
    }
    if let Some(d) = app.drag.clone() {
        let released = ui.input(|i| !i.pointer.any_down());
        if released {
            release(app, geo, &d, pointer, m);
        } else if let Some(p) = pointer {
            drag(app, ui, geo, layout, &d, p, m);
        }
    }
    if let (true, Some(p)) = (resp.double_clicked(), pointer) {
        let at = hit(app, geo, layout, t, p);
        if let Hit::AutoKey { track, frame } = at {
            app.drag = None;
            app.doc.cancel();
            app.edit("Delete Automation Point", |t| {
                let x = t.audio.iter_mut().find(|t| t.id == track).ok_or(EditError::NoTrack)?;
                if let Some(a) = x.automation.get_mut(&Auto::Volume) {
                    a.keys.retain(|k| k.frame != frame);
                    if a.keys.is_empty() {
                        x.automation.remove(&Auto::Volume);
                    }
                }
                Ok(())
            });
        }
        if let Hit::Clip { id, .. } = at {
            if let Some(n) = t.clip(id).and_then(|c| c.nested_id()) {
                app.open_nested(n);
            } else if t.clip(id).is_some_and(|c| matches!(c.kind, ClipKind::Caption(_) | ClipKind::Title(_))) {
                app.focus_text = true;
            } else if let Some(media) = t.clip(id).and_then(|c| c.media_id()) {
                // Back to the source, at the picture under the pointer.
                let c = t.clip(id).unwrap().clone();
                let us = c.source_us((geo.frame(p.x) as i64 - c.start).clamp(0, c.duration - 1), t.fps);
                let (a, b) = (c.source_in_us, c.source_in_us + c.span_us(c.duration, t.fps));
                app.load_source(media);
                if let Some(s) = &mut app.source {
                    s.mark_in = Some(s.fps.us_to_frames(a + 50));
                    s.mark_out = Some(s.fps.us_to_frames_round(b));
                    s.player.seek(s.fps.us_to_frames(us + 50).clamp(0, s.frames - 1));
                }
            }
        }
    }
    if resp.secondary_clicked() {
        if let Some(p) = pointer {
            match hit(app, geo, layout, t, p) {
                Hit::Clip { id, .. } | Hit::Edge { id, .. } | Hit::Volume { id } | Hit::Fade { id, .. } => {
                    if !app.selected().contains(&id) {
                        app.pick = Pick::Clips(app.with_links(&[id]));
                    }
                }
                Hit::Transition { id, edge } | Hit::TransitionEdge { id, edge } => {
                    app.pick = Pick::Transition { clip: id, edge }
                }
                Hit::Track(r) if t.track(r).unwrap().gap_at(geo.frame(p.x) as i64).is_some() => {
                    app.pick = Pick::Gap(r, geo.frame(p.x) as i64)
                }
                _ => app.pick = Pick::None,
            }
        }
    }
    resp.context_menu(|ui| match app.pick.clone() {
        Pick::Clips(_) => {
            super::top::clip_menu(app, ui);
            ui.separator();
            if ui.button(tr("Copy")).clicked() {
                app.copy(false);
                ui.close();
            }
            if ui.button(tr("Paste Attributes")).clicked() {
                app.paste_attributes();
                ui.close();
            }
            if ui.button(tr("Ripple Delete")).clicked() {
                app.delete(true);
                ui.close();
            }
            if ui.button(tr("Delete")).clicked() {
                app.delete(false);
                ui.close();
            }
        }
        Pick::Transition { .. } => {
            if ui.button(tr("Remove Transition")).clicked() {
                app.delete(false);
                ui.close();
            }
        }
        Pick::Gap(..) => {
            if ui.button(tr("Close Gap")).clicked() {
                app.delete(true);
                ui.close();
            }
        }
        _ => {
            if ui.button(tr("Paste")).clicked() {
                app.paste(false);
                ui.close();
            }
            if ui.button(tr("Select All")).clicked() {
                app.select_all();
                ui.close();
            }
            if ui.button(tr("Add Video Track")).clicked() {
                app.edit("Add Track", |t| Ok(t.add_track(TrackKind::Video, None)));
                ui.close();
            }
            if ui.button(tr("Add Audio Track")).clicked() {
                app.edit("Add Track", |t| Ok(t.add_track(TrackKind::Audio, None)));
                ui.close();
            }
        }
    });
}

fn press(app: &mut App, geo: &Geo, layout: &Rows, t: &Timeline, p: Pos2, m: egui::Modifiers) {
    let f = geo.frame(p.x);
    let add = m.command || m.shift;
    let ripple = app.tool == Tool::Trim;
    match hit(app, geo, layout, t, p) {
        Hit::Clip { id, .. } if app.tool == Tool::Blade => {
            let mut at = f.round();
            if let Some((d, _)) = snap(app, t, &[f], &[], m.shift, true) {
                at = f + d;
            }
            let ids = app.with_links(&[id]);
            app.edit("Blade", |t| t.split(&ids, at.round() as i64));
        }
        Hit::Clip { id, name_band } if app.tool == Tool::Trim => {
            let ids = app.with_links(&[id]);
            app.pick = Pick::Clips(ids.clone());
            // The name band slides the clip, the picture slips its content; Alt swaps them.
            app.drag = Some(if name_band != m.alt {
                app.doc.begin("Slide Clip");
                Drag::Slide { ids, at: f }
            } else {
                app.doc.begin("Slip Clip");
                Drag::Slip { ids, at: f }
            });
        }
        Hit::Clip { id, .. } => {
            let mut sel = app.selected();
            let hit = if m.alt && !add { vec![id] } else { app.with_links(&[id]) };
            if add {
                if sel.contains(&id) {
                    sel.retain(|i| !hit.contains(i));
                    app.pick = if sel.is_empty() { Pick::None } else { Pick::Clips(sel) };
                    return;
                }
                sel.extend(hit.into_iter().filter(|i| !sel.contains(i)).collect::<Vec<_>>());
            } else if !sel.contains(&id) || m.alt {
                sel = hit;
            }
            app.pick = Pick::Clips(sel.clone());
            let row = layout.at(p.y).unwrap();
            app.drag = Some(Drag::Move { ids: sel, clip: id, at: f, row, moved: false });
        }
        Hit::Edge { id, edge } => {
            let ids = t.trim_group(id, edge, app.linked && !m.alt);
            app.pick = Pick::Edit { clip: id, edge, roll: false };
            let c = t.clip(id).unwrap();
            let from = if edge == Edge::Start { c.start } else { c.end() };
            app.doc.begin(if ripple { "Ripple Trim" } else { "Trim" });
            app.drag = Some(Drag::Trim { ids, edge, from, at: f, ripple });
        }
        Hit::Cut { left } => {
            let ids: Vec<Id> = t
                .trim_group(left, Edge::End, app.linked && !m.alt)
                .into_iter()
                .filter(|i| {
                    let (r, n) = t.find(*i).unwrap();
                    let c = &t.track(r).unwrap().clips;
                    c.get(n + 1).is_some_and(|x| x.start == c[n].end())
                })
                .collect();
            app.pick = Pick::Edit { clip: left, edge: Edge::End, roll: true };
            app.doc.begin("Roll Edit");
            app.drag = Some(Drag::Roll { left: ids, from: t.clip(left).unwrap().end(), at: f });
        }
        Hit::Fade { id, edge } => {
            app.pick = Pick::Clips(app.with_links(&[id]));
            app.doc.begin("Fade");
            app.drag = Some(Drag::Fade { id, edge });
        }
        Hit::Volume { id } => {
            app.pick = Pick::Clips(app.with_links(&[id]));
            app.doc.begin("Clip Volume");
            let db = t.clip(id).unwrap().params.at_f(ParamId::Volume, f - t.clip(id).unwrap().start as f64);
            app.drag = Some(Drag::Volume { id, from: db, y: p.y });
        }
        Hit::AutoKey { track, frame } => {
            app.doc.begin("Automation");
            app.drag = Some(Drag::AutoKey { track, frame });
        }
        Hit::AutoLine { track } => {
            // A point is made where the curve is taken hold of.
            let frame = f.round() as i64;
            app.doc.begin("Automation");
            app.drag = Some(Drag::AutoKey { track, frame });
        }
        Hit::Transition { id, edge } => app.pick = Pick::Transition { clip: id, edge },
        Hit::TransitionEdge { id, edge } => {
            app.pick = Pick::Transition { clip: id, edge };
            let c = t.clip(id).unwrap();
            app.doc.begin("Transition Length");
            let cut = if edge == Edge::Start { c.start } else { c.end() };
            app.drag = Some(Drag::TransitionLength { id, edge, cut });
        }
        Hit::Track(_) | Hit::Nothing => {
            let keep = if add { app.selected() } else { Vec::new() };
            app.drag = Some(Drag::Band { from: p, start_scroll: app.view.scroll, keep });
        }
    }
}

/// The offset a gesture shows next to the pointer.
fn offset_label(app: &App, d: i64) -> String {
    let fps = app.t().fps;
    format!("{}{}", if d < 0 { "−" } else { "+" }, timecode(d.abs(), fps))
}

fn drag(app: &mut App, ui: &Ui, geo: &Geo, layout: &Rows, d: &Drag, p: Pos2, m: egui::Modifiers) {
    // Dragging against the edge of the view scrolls it.
    if !matches!(d, Drag::Pan { .. } | Drag::TrackHeight { .. } | Drag::Volume { .. } | Drag::AutoKey { .. }) {
        let out = (p.x - geo.area.right()).max(0.0) + (p.x - geo.area.left()).min(0.0);
        if out != 0.0 {
            app.view.scroll = (app.view.scroll + out.clamp(-40.0, 40.0) as f64 * 0.4 / app.view.zoom).max(0.0);
            ui.ctx().request_repaint();
        }
    }
    let f = geo.frame(p.x);
    let base = app.doc.gesture_base().map(|b| b.timeline().clone());
    let mut tip = None;
    let mut line = None;
    match d {
        Drag::Pan { scroll, up, from } => {
            app.view.scroll = (scroll - (p.x - from.x) as f64 / app.view.zoom).max(0.0);
            app.view.up = (up - (p.y - from.y)).max(0.0);
        }
        Drag::Scrub => {
            let t = app.t().clone();
            let at = snap(app, &t, &[f], &[], m.shift, false).map_or(f, |s| s.1 as f64);
            app.pause_all();
            app.viewer = Viewer::Timeline;
            let to = at.floor().max(0.0) as i64;
            if app.prefs.scrub_sound && to != app.playhead() {
                app.player.scrub(to);
            }
            app.player.seek(to);
        }
        Drag::AutoKey { track, frame } => {
            let Some(i) = app.t().audio.iter().position(|t| t.id == *track) else { return };
            let row = layout.rect(TrackRef::audio(i)).unwrap();
            let to = f.round().max(0.0) as i64;
            let db = (volume_from_y(p.y, row) * 10.0).round() / 10.0;
            let _ = app.doc.update(|p| {
                let t = p.timeline_mut().audio.get_mut(i).ok_or(EditError::NoTrack)?;
                let a = t.automation.entry(Auto::Volume).or_default();
                a.keys.retain(|k| k.frame != *frame);
                a.set_key(to, db);
                Ok(())
            });
            tip = Some(format!("{db:+.1} dB"));
        }
        Drag::Move { ids, clip, at, row, moved } => {
            if !moved && ((f - at) * app.view.zoom).abs() < 4.0 && layout.at(p.y) == Some(*row) {
                return;
            }
            if !moved {
                app.doc.begin(if m.alt { "Duplicate Clips" } else { "Move Clips" });
                app.drag = Some(Drag::Move { ids: ids.clone(), clip: *clip, at: *at, row: *row, moved: true });
                app.pause_all();
                return ui.ctx().request_repaint();
            }
            let Some(base) = base else { return };
            let mut by = f - at;
            let ends: Vec<f64> = ids
                .iter()
                .filter_map(|i| base.clip(*i))
                .flat_map(|c| [c.start as f64 + by, c.end() as f64 + by])
                .collect();
            // With Alt the originals stay and are targets too.
            let skip: &[Id] = if m.alt { &[] } else { ids };
            if let Some((d, target)) = snap(app, &base, &ends, skip, m.shift, true) {
                by += d;
                line = Some(target);
            }
            let by = by.round() as i64;
            let target = layout.target(p.y, row.kind, base.tracks(row.kind).len());
            let rows = target.index as i64 - row.index as i64;
            let r = app.doc.update(|p| {
                let t = p.timeline_mut();
                let new = t.move_clips(ids, by, rows, row.kind, m.alt)?;
                Ok((new, m.command))
            });
            match r {
                Ok((new, _)) => app.pick = Pick::Clips(new),
                Err(e) => tip = Some(e.to_string()),
            }
            let start = base.clip(*clip).map_or(0, |c| c.start);
            tip = tip.or(Some(format!("{}\n{}", offset_label(app, by.max(-start)), timecode((start + by).max(0), base.fps))));
        }
        Drag::Trim { ids, edge, from, at, ripple } => {
            let Some(base) = base else { return };
            let mut to = *from as f64 + f - at;
            if let Some((d, target)) = snap(app, &base, &[to], ids, m.shift, true) {
                to += d;
                line = Some(target);
            }
            let by = to.round() as i64 - from;
            match app.doc.update(|p| p.timeline_mut().trim(ids, *edge, by, *ripple)) {
                Ok(got) => {
                    if got != by {
                        line = None;
                    }
                    let len = app.t().clip(ids[0]).map_or(0, |c| c.duration);
                    tip = Some(format!("{}\nLength {}", offset_label(app, got), timecode(len, base.fps)));
                    // The picture follows the edge.
                    if let Some(c) = app.t().clip(ids[0]) {
                        let show = if *edge == Edge::Start { c.start } else { c.end() - 1 };
                        app.player.seek(show);
                    }
                }
                Err(e) => tip = Some(e.to_string()),
            }
        }
        Drag::Roll { left, from, at } => {
            let Some(base) = base else { return };
            let mut to = *from as f64 + f - at;
            if let Some((d, target)) = snap(app, &base, &[to], left, m.shift, true) {
                // The cut itself is a point of the clip on its right.
                if target != *from {
                    to += d;
                    line = Some(target);
                }
            }
            let by = to.round() as i64 - from;
            match app.doc.update(|p| p.timeline_mut().roll(left, by)) {
                Ok(got) => {
                    tip = Some(offset_label(app, got));
                    app.player.seek(from + got);
                }
                Err(e) => tip = Some(e.to_string()),
            }
        }
        Drag::Slip { ids, at } => {
            let by = (at - f).round() as i64;
            if let Ok(got) = app.doc.update(|p| p.timeline_mut().slip(ids, by)) {
                tip = Some(format!("Slip {}", offset_label(app, got)));
                if let Some(c) = app.t().clip(ids[0]) {
                    app.player.seek(c.start);
                }
            }
        }
        Drag::Slide { ids, at } => {
            let by = (f - at).round() as i64;
            if let Ok(got) = app.doc.update(|p| p.timeline_mut().slide(ids, by)) {
                tip = Some(format!("Slide {}", offset_label(app, got)));
            }
        }
        Drag::Band { from, start_scroll, keep } => {
            // The corner stays on its frame when the view scrolls.
            let x0 = from.x - ((app.view.scroll - start_scroll) * app.view.zoom) as f32;
            let band = Rect::from_two_pos(pos2(x0, from.y), p);
            if band.width() < 3.0 && band.height() < 3.0 {
                return;
            }
            let (a, b) = (geo.frame(band.left()), geo.frame(band.right()));
            let t = app.t();
            let mut ids = keep.clone();
            for (r, rect) in &layout.rows {
                let track = t.track(*r).unwrap();
                if track.locked || !rect.y_range().intersects(band.y_range()) {
                    continue;
                }
                let inside = track.clips.iter().filter(|c| (c.start as f64) < b && (c.end() as f64) > a);
                ids.extend(inside.map(|c| c.id));
            }
            ids = app.with_links(&ids);
            app.pick = if ids.is_empty() { Pick::None } else { Pick::Clips(ids) };
            ui.data_mut(|d| d.insert_temp(egui::Id::unique("band"), band));
        }
        Drag::Fade { id, edge } => {
            let Some(c) = base.as_ref().and_then(|b| b.clip(*id)).cloned() else { return };
            let len = if *edge == Edge::Start { f - c.start as f64 } else { c.end() as f64 - f };
            let len = len.round().max(0.0) as i64;
            let _ = app.doc.update(|p| {
                let c = p.timeline_mut().clip_mut(*id).ok_or(EditError::NoSuchClip)?;
                match edge {
                    Edge::Start => c.fade_in = len.min(c.duration - c.fade_out),
                    Edge::End => c.fade_out = len.min(c.duration - c.fade_in),
                }
                Ok(())
            });
            tip = Some(format!("Fade {}", timecode(len.min(c.duration), app.t().fps)));
        }
        Drag::Volume { id, from, y } => {
            let Some((r, _)) = app.t().find(*id) else { return };
            let row = layout.rect(r).unwrap();
            // Relative to the press, so a click does not change the level.
            let grabbed = volume_from_y(*y, row);
            let mut db = from + volume_from_y(p.y, row) - grabbed;
            if m.shift {
                db = from + (db - from) * 0.2;
            }
            let db = ((db * 10.0).round() / 10.0).clamp(-96.0, 24.0);
            let _ = app.doc.update(|p| {
                let c = p.timeline_mut().clip_mut(*id).ok_or(EditError::NoSuchClip)?;
                // Keyframed volume moves as a whole.
                c.params.modify(ParamId::Volume, |a| {
                    a.base += db - from;
                    a.keys.iter_mut().for_each(|k| k.value = (k.value + db - from).clamp(-96.0, 24.0));
                });
                Ok(())
            });
            tip = Some(format!("{db:+.1} dB"));
        }
        Drag::TransitionLength { id, edge, cut } => {
            let Some(base) = base else { return };
            let half = (f - *cut as f64).abs();
            let c = base.clip(*id).unwrap();
            let (r, i) = base.find(*id).unwrap();
            let at_cut = *edge == Edge::Start && i > 0 && base.track(r).unwrap().clips[i - 1].end() == c.start;
            let len = (if at_cut { half * 2.0 } else { half }).round().max(2.0) as i64;
            let linked = app.linked;
            let _ = app.doc.update(|p| {
                let t = p.timeline_mut();
                for i in t.trim_group(*id, *edge, linked) {
                    let c = t.clip(i).unwrap();
                    if let Some(x) = if *edge == Edge::Start { c.transition_in } else { c.transition_out } {
                        t.set_transition(i, *edge, x.kind, len)?;
                    }
                }
                Ok(())
            });
            let now = app.t().clip(*id).and_then(|c| if *edge == Edge::Start { c.transition_in } else { c.transition_out });
            tip = now.map(|n| format!("{} frames", n.duration));
        }
        Drag::Marker { index } => {
            let Some(base) = base else { return };
            let to = snap(app, &base, &[f], &[], m.shift, true).map_or(f, |s| s.1 as f64).round().max(0.0) as i64;
            let _ = app.doc.update(|p| {
                let t = p.timeline_mut();
                if t.markers.iter().enumerate().any(|(i, m)| i != *index && m.frame == to) {
                    return Err(EditError::BadValue);
                }
                t.markers[*index].frame = to;
                t.markers.sort_by_key(|m| m.frame);
                Ok(())
            });
        }
        Drag::TrackHeight { row, from, y } => {
            let by = if row.kind == TrackKind::Audio { p.y - y } else { y - p.y };
            let h = (from + by).clamp(26.0, 300.0);
            let _ = app.doc.update(|p| {
                p.timeline_mut().track_mut(*row).ok_or(EditError::NoTrack)?.height = h;
                Ok(())
            });
        }
    }
    ui.data_mut(|d| {
        match line {
            Some(f) => drop(d.insert_temp(egui::Id::unique("snap-line"), f)),
            None => d.remove::<i64>(egui::Id::unique("snap-line")),
        }
        if let Some(t) = tip {
            d.insert_temp(egui::Id::unique("drag-tip"), t);
        }
    });
}

fn release(app: &mut App, geo: &Geo, d: &Drag, p: Option<Pos2>, m: egui::Modifiers) {
    app.drag = None;
    let home = app.home.take();
    if let (Drag::Trim { .. } | Drag::Roll { .. } | Drag::Slip { .. }, Some(h)) = (d, home) {
        app.player.seek(h);
    }
    match d {
        Drag::Move { clip, moved: false, .. } => {
            // A click on one clip of a selection leaves only that clip.
            if !m.command && !m.shift {
                app.pick = Pick::Clips(if m.alt { vec![*clip] } else { app.with_links(&[*clip]) });
            }
        }
        Drag::Band { from, .. } if p.is_none_or(|p| p.distance(*from) < 3.0) => {
            // A click on an empty place: the gap there, or nothing.
            let f = geo.frame(from.x) as i64;
            let area = Rect::from_min_max(geo.area.min, geo.area.max);
            let layout = rows(app.t(), area, app.view.up);
            app.pick = match layout.at(from.y) {
                Some(r) if app.t().track(r).is_some_and(|t| !t.locked && t.gap_at(f).is_some()) => Pick::Gap(r, f),
                _ => Pick::None,
            };
        }
        _ => app.doc.commit(),
    }
    app.ctx.data_mut(|d| {
        d.remove::<i64>(egui::Id::unique("snap-line"));
        d.remove::<String>(egui::Id::unique("drag-tip"));
        d.remove::<Rect>(egui::Id::unique("band"));
    });
}

// ---- drawing --------------------------------------------------------------------------------

fn draw_tracks(app: &mut App, ui: &Ui, geo: &Geo, layout: &Rows, t: &Timeline) {
    let p = ui.painter().with_clip_rect(geo.area);
    p.rect_filled(geo.area, 0.0, th().back);
    let hovered = ui.ctx().pointer_hover_pos().filter(|p| geo.area.contains(*p));
    for (r, rect) in &layout.rows {
        if rect.bottom() < geo.area.top() || rect.top() > geo.area.bottom() {
            continue;
        }
        let track = t.track(*r).unwrap();
        p.rect_filled(*rect, 0.0, th().panel.lerp_to_gamma(th().back, if r.index % 2 == 0 { 0.25 } else { 0.55 }));
        if let Pick::Gap(g, f) = &app.pick {
            if let Some((a, b)) = (g == r).then(|| track.gap_at(*f)).flatten() {
                let gap = Rect::from_x_y_ranges(geo.x(a as f64)..=geo.x(b as f64), rect.y_range());
                p.rect(gap, 2.0, Color32::from_rgba_unmultiplied(255, 176, 66, 30), Stroke::new(1.0, th().selected), StrokeKind::Inside);
            }
        }
        let end = geo.frame(geo.area.right());
        let from = track.clips.partition_point(|c| (c.end() as f64) < geo.scroll);
        for c in track.clips[from..].iter().take_while(|c| (c.start as f64) < end) {
            let cr = Rect::from_min_max(
                pos2(geo.x(c.start as f64), rect.top()),
                pos2(geo.x(c.end() as f64).max(geo.x(c.start as f64) + 1.0), rect.bottom()),
            );
            let on = matches!(&app.pick, Pick::Clips(v) if v.contains(&c.id));
            let hover = hovered.is_some_and(|h| cr.contains(h));
            draw_clip(app, &p, geo, t, *r, c, cr, on, hover);
        }
        for i in from.saturating_sub(1)..track.clips.len() {
            for edge in [Edge::Start, Edge::End] {
                if let Some((a, b)) = transition_span(track, i, edge) {
                    let tr = Rect::from_min_max(pos2(geo.x(a as f64), rect.top() + 1.0), pos2(geo.x(b as f64), rect.top() + rect.height() * 0.6));
                    let on = app.pick == Pick::Transition { clip: track.clips[i].id, edge };
                    let fill = Color32::from_rgba_unmultiplied(225, 228, 238, 70);
                    let line = if on { th().selected } else { Color32::from_rgba_unmultiplied(235, 238, 245, 170) };
                    p.rect(tr, 2.0, fill, Stroke::new(if on { 2.0 } else { 1.0 }, line), StrokeKind::Inside);
                    p.line_segment([tr.left_bottom(), tr.right_top()], Stroke::new(1.0, line));
                }
            }
            if track.clips[i].start as f64 > end {
                break;
            }
        }
        if track.locked {
            // Hatching says why nothing here reacts.
            let mut x = rect.left() - rect.height();
            while x < rect.right() {
                let a = [pos2(x, rect.bottom()), pos2(x + rect.height(), rect.top())];
                p.with_clip_rect(rect.intersect(geo.area)).line_segment(a, Stroke::new(1.0, Color32::from_white_alpha(14)));
                x += 9.0;
            }
        }
        if let Some(a) = curve(app, *r, track) {
            let color = th().accent.lerp_to_gamma(th().bright, 0.35);
            let mut x = geo.area.left();
            let mut pts = Vec::new();
            while x <= geo.area.right() {
                pts.push(pos2(x, volume_y(*rect, a.at_f(geo.frame(x)))));
                x += 3.0;
            }
            p.add(Shape::line(pts, Stroke::new(1.6, color)));
            for k in a.keys.iter().filter(|k| k.frame as f64 > geo.scroll - 9.0 && (k.frame as f64) < end + 9.0) {
                p.circle(pos2(geo.x(k.frame as f64), volume_y(*rect, k.value)), 3.6, color, Stroke::new(1.0, th().line));
            }
        }
        if let Some(tool) = &app.pauses {
            for (id, cuts) in tool.found(t, app.linked).0 {
                if track.clips.iter().any(|c| c.id == id) {
                    for (a, b) in cuts {
                        let cut = Rect::from_x_y_ranges(geo.x(a as f64)..=geo.x(b as f64), rect.y_range());
                        p.rect_filled(cut, 0.0, th().danger.gamma_multiply(0.5));
                    }
                }
            }
        }
        if let Some((_, a, b)) = app.recording_span().filter(|s| s.0 == track.id) {
            let rr = Rect::from_x_y_ranges(geo.x(a as f64)..=geo.x(b as f64), rect.y_range());
            p.rect(rr, 3.0, th().danger.gamma_multiply(0.55), Stroke::new(1.0, th().danger), StrokeKind::Inside);
        }
        if r.kind != TrackKind::Audio && !track.enabled || r.kind == TrackKind::Audio && !eval::audible(t)[r.index] {
            p.rect_filled(*rect, 0.0, Color32::from_black_alpha(110));
        }
    }
    let line = Rect::from_x_y_ranges(geo.area.x_range(), layout.divider..=layout.divider + DIVIDER - 1.0);
    p.rect_filled(line, 0.0, th().line);
    // The selected edit point.
    if let Pick::Edit { clip, edge, roll } = &app.pick {
        if let Some((r, i)) = t.find(*clip) {
            let c = &t.track(r).unwrap().clips[i];
            let x = geo.x(if *edge == Edge::Start { c.start } else { c.end() } as f64);
            let y = layout.rect(r).unwrap().y_range();
            let side = |dir: f32| {
                let pts = vec![pos2(x + dir * 5.0, y.min + 1.0), pos2(x + dir, y.min + 1.0), pos2(x + dir, y.max - 1.0), pos2(x + dir * 5.0, y.max - 1.0)];
                p.add(Shape::line(pts, Stroke::new(2.5, th().selected)));
            };
            if *roll || *edge == Edge::End {
                side(-1.0);
            }
            if *roll || *edge == Edge::Start {
                side(1.0);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_clip(app: &mut App, p: &Painter, geo: &Geo, t: &Timeline, r: TrackRef, c: &Arc<Clip>, rect: Rect, on: bool, hover: bool) {
    let item = c.media_id().and_then(|m| app.doc.project().media_item(m)).cloned();
    let offline = c.media_id().is_some() && item.as_ref().is_none_or(|m| app.is_offline(&m.path));
    let mut color = match (&c.kind, r.kind) {
        _ if offline => th().clip_offline,
        (ClipKind::Title(_), _) => th().clip_title,
        (ClipKind::Solid(_), _) => th().clip_solid,
        (ClipKind::Adjustment, _) => th().clip_adjust,
        (ClipKind::Caption(_), _) => th().clip_title,
        (ClipKind::Nested { .. } | ClipKind::Composition, TrackKind::Video) => th().clip_nested,
        (ClipKind::Generator(_), _) => th().clip_solid,
        (_, TrackKind::Audio) => th().clip_audio,
        _ => th().clip_video,
    };
    if let Some([a, b, d]) = c.color {
        color = Color32::from_rgb(a, b, d).lerp_to_gamma(Color32::BLACK, 0.35);
    }
    if !c.enabled {
        color = color.lerp_to_gamma(th().gray(50), 0.75);
    }
    let visible = rect.intersect(geo.area);
    let cp = p.with_clip_rect(visible);
    cp.rect_filled(rect, size::ROUND - 1.0, color);
    let band = 16.0f32.min(rect.height());
    let body = Rect::from_min_max(rect.min, pos2(rect.max.x, rect.max.y - band));
    if rect.width() > 6.0 && !offline {
        match (r.kind, &item) {
            (TrackKind::Video, Some(m)) if body.height() > 14.0 && app.prefs.timeline_thumbnails => filmstrip(app, &cp, t, c, m, body, visible),
            (TrackKind::Audio, Some(m)) if app.prefs.waveforms => {
                let wave = Rect::from_min_max(pos2(rect.left(), rect.top() + 13.0), pos2(rect.right(), rect.bottom() - 2.0));
                waveform(app, &cp, geo, t, c, m, wave, visible);
            }
            (TrackKind::Audio, None) if c.nested_id().is_some() => {
                let wave = Rect::from_min_max(pos2(rect.left(), rect.top() + 13.0), pos2(rect.right(), rect.bottom() - 2.0));
                nested_waveform(app, &cp, geo, t, c, wave, visible);
            }
            _ => {}
        }
    }
    if let ClipKind::Solid([a, b, d]) = c.kind {
        cp.rect_filled(body.shrink(3.0), 2.0, Color32::from_rgb(a, b, d));
    }
    // The name: below the picture for video, above the waveform for sound.
    let name_y = match r.kind {
        TrackKind::Video => rect.max.y - band / 2.0,
        TrackKind::Audio => rect.min.y + 7.0,
        TrackKind::Subtitle => rect.center().y,
    };
    if rect.width() > 24.0 {
        let mut text = match &c.kind {
            ClipKind::Title(t) => t.text.lines().next().unwrap_or("Text").to_string(),
            ClipKind::Caption(t) => t.replace('\n', " / "),
            ClipKind::Nested { .. } => match c.angle {
                Some(a) => format!("{} · {} {}", c.name, tr("Angle"), a + 1),
                None => c.name.clone(),
            },
            _ => c.name.clone(),
        };
        if offline {
            text = format!("Media offline: {text}");
        }
        if c.speed != 1.0 || c.reverse {
            text = format!("{}{:.0}%  {text}", if c.reverse { "◀ " } else { "" }, c.speed * 100.0);
        }
        // The handle of the fade rests where the name of a sound begins.
        let aside = if r.kind == TrackKind::Audio && (on || hover) && visible.left() <= rect.left() { 22.0 } else { 6.0 };
        let x = visible.left().max(rect.left()) + aside;
        let g = fit_text(&cp, &text, FontId::proportional(11.0), Color32::from_white_alpha(if c.enabled { 225 } else { 120 }), rect.right() - x - 6.0);
        cp.galley(pos2(x, name_y - g.size().y / 2.0), g, th().text);
    }
    let mut badge = rect.right() - 6.0;
    if rect.width() > 90.0 {
        for (yes, label, keys) in [(!c.effects.is_empty(), "fx", false), (c.is_animated(), "", true), (c.is_graded(), "", false)] {
            if yes {
                if label.is_empty() {
                    // A diamond for keyframes, a dot for a grade.
                    badge -= 8.0;
                    let at = pos2(badge + 4.0, name_y);
                    if keys {
                        let d = |x: f32, y: f32| at + vec2(x, y) * 4.5;
                        cp.add(Shape::convex_polygon(vec![d(0.0, -1.0), d(1.0, 0.0), d(0.0, 1.0), d(-1.0, 0.0)], th().bright, Stroke::NONE));
                    } else {
                        cp.circle_filled(at, 3.2, th().bright);
                    }
                    badge -= 7.0;
                    continue;
                }
                let g = cp.layout_no_wrap(label.into(), FontId::proportional(10.0), th().bright);
                badge -= g.size().x;
                let at = pos2(badge, name_y - g.size().y / 2.0);
                cp.rect_filled(Rect::from_min_size(at, g.size()).expand2(vec2(2.0, -1.0)), 2.0, color);
                cp.galley(at, g, th().bright);
                badge -= 7.0;
            }
        }
    }
    // Fades: the dark corner is what is lost.
    let dark = Color32::from_black_alpha(120);
    let (fi, fo) = (geo.x((c.start + c.fade_in) as f64), geo.x((c.end() - c.fade_out) as f64));
    if c.fade_in > 0 {
        cp.add(Shape::convex_polygon(vec![rect.left_top(), pos2(fi, rect.top()), rect.left_bottom()], dark, Stroke::NONE));
        cp.line_segment([rect.left_bottom(), pos2(fi, rect.top())], Stroke::new(1.0, th().bright));
    }
    if c.fade_out > 0 {
        cp.add(Shape::convex_polygon(vec![pos2(fo, rect.top()), rect.right_top(), rect.right_bottom()], dark, Stroke::NONE));
        cp.line_segment([pos2(fo, rect.top()), rect.right_bottom()], Stroke::new(1.0, th().bright));
    }
    if r.kind == TrackKind::Audio && rect.width() > 18.0 {
        volume_line(&cp, geo, c, rect);
    }
    let mut last = f32::MIN;
    for m in &c.markers {
        let x = geo.x((c.start + m.frame) as f64);
        if m.name == crate::tools::BEAT {
            // So close together that they would be a wall, they are left out.
            if x - last > 4.0 {
                cp.vline(x, rect.top() + 14.0..=rect.bottom() - 2.0, Stroke::new(1.0, Color32::from_rgb(m.color[0], m.color[1], m.color[2]).gamma_multiply(0.55)));
                cp.circle_filled(pos2(x, rect.bottom() - 4.0), 1.8, Color32::from_rgb(m.color[0], m.color[1], m.color[2]));
                last = x;
            }
            continue;
        }
        cp.circle_filled(pos2(x, rect.top() + 6.0), 3.5, Color32::from_rgb(m.color[0], m.color[1], m.color[2]));
    }
    if (hover || on) && rect.width() > 40.0 && app.tool == Tool::Select {
        for (x, at_rest) in [(fi, c.fade_in == 0), (fo, c.fade_out == 0)] {
            let x = if at_rest { if x < rect.center().x { x + 12.0 } else { x - 12.0 } } else { x };
            cp.rect(Rect::from_center_size(pos2(x, rect.top() + 5.0), vec2(7.0, 7.0)), 1.5, th().bright, Stroke::new(1.0, th().line), StrokeKind::Outside);
        }
    }
    let edge = if on { Stroke::new(2.0, th().selected) } else if hover { Stroke::new(1.0, Color32::from_white_alpha(110)) } else { Stroke::new(1.0, Color32::from_black_alpha(150)) };
    cp.rect_stroke(rect, size::ROUND - 1.0, edge, StrokeKind::Inside);
}

fn filmstrip(app: &mut App, p: &Painter, t: &Timeline, c: &Clip, m: &MediaItem, body: Rect, visible: Rect) {
    let w = body.height() * m.width as f32 / m.height.max(1) as f32;
    if w < 4.0 {
        return;
    }
    // Pictures sit at fixed places of the clip, so scrolling does not shuffle them. Their times
    // are rounded to a grid that fits the zoom, so a trim finds most of them ready.
    let frames = c.duration as f64 / body.width() as f64;
    let step = (t.fps.frames_to_us(1) as f64 * frames * w as f64 * c.speed).max(1.0);
    let grid = (step.log2().floor().exp2() as i64).max(100_000);
    let first = ((visible.left() - body.left()) / w).floor().max(0.0) as i64;
    let mut i = first;
    while body.left() + i as f32 * w < visible.right() {
        let x = body.left() + i as f32 * w;
        let us = c.source_us((i as f64 * w as f64 * frames) as i64, t.fps);
        let us = us.div_euclid(grid) * grid;
        if let Some(f) = app.thumbs.get(m, us) {
            let key = format!("film{}-{us}", m.id);
            let id = texture(app, &key, 1, [f.w, f.h], || f.data.clone());
            let right = (x + w).min(body.right());
            let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2((right - x) / w, 1.0));
            let tint = if c.enabled { Color32::WHITE } else { th().gray(90) };
            p.image(id, Rect::from_min_max(pos2(x, body.top()), pos2(right, body.bottom())), uv, tint);
            debug_assert_eq!(f.h, THUMB_HEIGHT);
        } else {
            p.rect_filled(Rect::from_min_size(pos2(x, body.top()), vec2(w - 1.0, body.height())), 0.0, Color32::from_black_alpha(60));
        }
        i += 1;
    }
    // Keep the number of small textures bounded.
    if app.textures.len() > 900 {
        app.textures.retain(|k, _| !k.starts_with("film"));
    }
}

#[allow(clippy::too_many_arguments)]
fn waveform(app: &mut App, p: &Painter, geo: &Geo, t: &Timeline, c: &Clip, m: &MediaItem, r: Rect, visible: Rect) {
    let pcm = app.store.open(m);
    let mut x = visible.left().max(r.left()).floor();
    let end = visible.right().min(r.right());
    let us = |x: f32| {
        let f = geo.frame(x) - c.start as f64;
        let f = if c.reverse { c.duration as f64 - f } else { f };
        c.source_in_us + c.span_us_f(f, t.fps) as i64
    };
    let color = Color32::from_rgba_unmultiplied(214, 245, 226, if c.enabled { 200 } else { 70 });
    let mid = r.center().y;
    let k = r.height() / 2.0;
    while x < end {
        let (a, b) = (us(x), us(x + 1.0));
        let (lo, hi) = pcm.peak(a.min(b), a.max(b));
        let g = 10f64.powf(c.params.at_f(ParamId::Volume, geo.frame(x) - c.start as f64) / 20.0) as f32;
        let (lo, hi) = ((lo * g).max(-1.0), (hi * g).min(1.0));
        p.vline(x + 0.5, mid - hi * k..=mid - lo * k + 0.6, Stroke::new(1.0, color));
        x += 1.0;
    }
    if !pcm.is_done() {
        p.text(pos2(visible.right().min(r.right()) - 6.0, mid), Align2::RIGHT_CENTER, "reading…", FontId::proportional(10.0), th().dim);
    }
}

/// The loudest of the sounds inside a compound or multicam clip.
fn nested_waveform(app: &mut App, p: &Painter, geo: &Geo, t: &Timeline, c: &Clip, r: Rect, visible: Rect) {
    let project = app.doc.project().clone();
    let Some(n) = c.nested_id().and_then(|n| project.timeline_by_id(n)) else { return };
    let only = (n.kind == TimelineKind::Multicam).then(|| c.angle.unwrap_or(0));
    let color = Color32::from_rgba_unmultiplied(214, 245, 226, if c.enabled { 200 } else { 70 });
    let (mid, k) = (r.center().y, r.height() / 2.0);
    let mut x = visible.left().max(r.left()).floor();
    while x < visible.right().min(r.right()) {
        let local = geo.frame(x) - c.start as f64;
        let local = if c.reverse { c.duration as f64 - local } else { local };
        let us = c.source_in_us + c.span_us_f(local, t.fps) as i64;
        let step = (1e6 / t.fps.as_f64() / geo.zoom * c.speed) as i64;
        let v = loudest(app, &project, n, only, us, us + step, 0);
        p.vline(x + 0.5, mid - v * k..=mid + v * k + 0.6, Stroke::new(1.0, color));
        x += 1.0;
    }
}

fn loudest(app: &App, p: &Project, t: &Timeline, only: Option<usize>, a: i64, b: i64, depth: usize) -> f32 {
    let frame = t.fps.us_to_frames(a);
    let mut top = 0.0f32;
    for (_, track) in t.audio.iter().enumerate().filter(|(i, t)| only.map_or(!t.muted, |o| o == *i)) {
        let Some(c) = track.clip_at(frame).filter(|c| c.enabled) else { continue };
        let from = c.source_us(frame - c.start, t.fps);
        let v = match c.kind {
            ClipKind::Media { media } => p.media_item(media).filter(|m| m.has_audio).map_or(0.0, |m| {
                let (lo, hi) = app.store.open(m).peak(from, from + b - a);
                hi.max(-lo)
            }),
            ClipKind::Nested { timeline } if depth < 4 => p.timeline_by_id(timeline).map_or(0.0, |n| {
                let only = (n.kind == TimelineKind::Multicam).then(|| c.angle.unwrap_or(0));
                loudest(app, p, n, only, from, from + b - a, depth + 1)
            }),
            _ => 0.0,
        };
        let db = track.gain_db + c.params.at(ParamId::Volume, frame - c.start);
        top = top.max(v * 10f32.powf(db as f32 / 20.0));
    }
    top.min(1.0)
}

fn volume_line(p: &Painter, geo: &Geo, c: &Clip, r: Rect) {
    let color = Color32::from_rgba_unmultiplied(255, 214, 120, 210);
    let a = c.params.get(ParamId::Volume);
    if a.is_animated() {
        let mut x = r.left().max(geo.area.left());
        let end = r.right().min(geo.area.right());
        let mut pts = Vec::new();
        while x <= end {
            pts.push(pos2(x, volume_y(r, a.at_f(geo.frame(x) - c.start as f64))));
            x += 3.0;
        }
        p.add(Shape::line(pts, Stroke::new(1.2, color)));
        for k in &a.keys {
            p.circle_filled(pos2(geo.x((c.start + k.frame) as f64), volume_y(r, k.value)), 3.0, color);
        }
    } else {
        p.hline(r.x_range(), volume_y(r, a.base), Stroke::new(1.2, color));
    }
}

fn ruler(app: &mut App, ui: &mut Ui, r: Rect, geo: &Geo, t: &Timeline) {
    let resp = ui.interact(r, ui.scope_id().with("ruler"), Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, "Ruler"));
    let p = ui.painter().with_clip_rect(r);
    p.rect_filled(r, 0.0, th().panel);
    // Labels at round times, at least 90 pixels apart.
    let base = t.fps.timecode_base();
    let steps = [1, 2, 5, 10].into_iter().chain([1, 2, 5, 10, 15, 30, 60, 120, 300, 600, 1800, 3600, 7200, 36000].map(|s| s * base));
    let step = steps.filter(|s| *s as f64 * geo.zoom >= 90.0).min().unwrap_or(36000 * base);
    let parts = [10, 5, 4, 2].into_iter().find(|n| step % n == 0 && (step / n) as f64 * geo.zoom >= 7.0).unwrap_or(1);
    let small = step / parts;
    let mut f = (geo.scroll as i64).div_euclid(small) * small;
    while geo.x(f as f64) < r.right() {
        let x = geo.x(f as f64).round() + 0.5;
        let big = f % step == 0;
        p.vline(x, r.bottom() - if big { 12.0 } else { 6.0 }..=r.bottom(), Stroke::new(1.0, th().gray(if big { 110 } else { 70 })));
        if big && f >= 0 {
            p.text(pos2(x + 4.0, r.top() + 5.0), Align2::LEFT_TOP, t.timecode(f), FontId::proportional(10.5), th().dim);
        }
        f += small;
    }
    for (a, b) in app.ready_ranges(geo.scroll as i64, geo.frame(r.right()) as i64 + 1) {
        p.hline(geo.x(a as f64)..=geo.x(b as f64), r.bottom() - 1.0, Stroke::new(2.0, th().good));
    }
    if t.mark_in.is_some() || t.mark_out.is_some() {
        let a = geo.x(t.mark_in.unwrap_or(0) as f64);
        let b = geo.x(t.mark_out.unwrap_or(t.duration()) as f64);
        p.rect_filled(Rect::from_min_max(pos2(a, r.bottom() - 5.0), pos2(b, r.bottom())), 0.0, th().accent);
    }
    // Markers: a click goes there, a drag moves them, a double click edits.
    let mut grabbed = None;
    let pointer = ui.ctx().pointer_interact_pos();
    for (i, m) in t.markers.iter().enumerate() {
        let x = geo.x(m.frame as f64);
        let c = Color32::from_rgb(m.color[0], m.color[1], m.color[2]);
        let flag = Rect::from_center_size(pos2(x, r.bottom() - 12.0), vec2(10.0, 12.0));
        draw_icon(&p, flag.expand(2.0), Icon::Marker, c);
        if pointer.is_some_and(|q| flag.expand(1.0).contains(q)) && resp.contains_pointer() {
            grabbed = Some(i);
        }
    }
    let pressed = ui.input(|i| i.pointer.primary_pressed()) && resp.contains_pointer();
    if pressed && app.drag.is_none() {
        app.viewer = Viewer::Timeline;
        match grabbed {
            Some(i) => {
                app.pause_all();
                app.player.seek(t.markers[i].frame);
                app.doc.begin("Move Marker");
                app.drag = Some(Drag::Marker { index: i });
            }
            None => app.drag = Some(Drag::Scrub),
        }
    }
    if resp.double_clicked() {
        if let Some(i) = grabbed {
            app.drag = None;
            app.doc.cancel();
            let f = t.markers[i].frame;
            super::dialogs::edit_marker(app, f);
        }
    }
    if let Some(i) = grabbed {
        let m = &t.markers[i];
        resp.on_hover_text(if m.note.is_empty() { m.name.clone() } else { format!("{}\n{}", m.name, m.note) });
    }
}

/// Playhead, snap line, blade line, rubber band and the text at the pointer.
fn overlay(app: &mut App, ui: &Ui, geo: &Geo, t: &Timeline) {
    let full = geo.area.expand2(vec2(0.0, RULER_H)).intersect(Rect::everything_above(geo.area.bottom()));
    let p = ui.painter().with_clip_rect(full);
    let x = geo.x(app.playhead() as f64).round() + 0.5;
    let top = geo.area.top();
    p.vline(x, top - 10.0..=geo.area.bottom(), Stroke::new(1.0, th().playhead));
    let head = vec![pos2(x - 6.0, top - 17.0), pos2(x + 6.0, top - 17.0), pos2(x + 6.0, top - 9.0), pos2(x, top - 2.0), pos2(x - 6.0, top - 9.0)];
    p.add(Shape::convex_polygon(head, th().playhead, Stroke::NONE));
    let (line, tip, band) = ui.data(|d| {
        (
            d.get_temp::<i64>(egui::Id::unique("snap-line")),
            d.get_temp::<String>(egui::Id::unique("drag-tip")),
            d.get_temp::<Rect>(egui::Id::unique("band")),
        )
    });
    if let Some(f) = line {
        p.vline(geo.x(f as f64), geo.area.y_range(), Stroke::new(1.0, th().bright));
    }
    if let (Some(b), Some(Drag::Band { .. })) = (band, &app.drag) {
        p.rect(b.intersect(geo.area), 0.0, Color32::from_rgba_unmultiplied(74, 146, 255, 36), Stroke::new(1.0, th().accent), StrokeKind::Inside);
    }
    let pointer = ui.ctx().pointer_hover_pos();
    if let (Some(text), Some(at), true) = (tip, pointer, app.drag.is_some()) {
        let fp = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("drag-tip-layer")));
        let g = fp.layout_no_wrap(text, FontId::proportional(11.5), th().bright);
        let b = Rect::from_min_size(at + vec2(14.0, 12.0), g.size() + vec2(10.0, 6.0));
        fp.rect_filled(b, 4.0, Color32::from_black_alpha(210));
        fp.galley(b.min + vec2(5.0, 3.0), g, th().bright);
    }
    if let (Tool::Blade, Some(at)) = (app.tool, pointer.filter(|q| geo.area.contains(*q))) {
        let shift = ui.input(|i| i.modifiers.shift);
        let f = geo.frame(at.x);
        let f = snap(app, t, &[f], &[], shift, true).map_or(f.round(), |s| s.1 as f64);
        p.vline(geo.x(f), geo.area.y_range(), Stroke::new(1.0, th().selected));
    }
}

fn corner(app: &mut App, ui: &mut Ui, r: Rect, t: &Timeline) {
    ui.painter().rect_filled(r, 0.0, th().panel);
    let tc = t.timecode(app.playhead());
    ui.painter().text(r.center(), Align2::CENTER_CENTER, tc, FontId::monospace(15.0), th().accent.lerp_to_gamma(th().bright, 0.45));
}

fn headers(app: &mut App, ui: &mut Ui, r: Rect, layout: &Rows, t: &Timeline) {
    ui.painter().rect_filled(r, 0.0, th().panel);
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(r).id_salt("headers"));
    ui.set_clip_rect(r.intersect(ui.clip_rect()));
    let ui = &mut ui;
    for (r_, row) in &layout.rows {
        let track = t.track(*r_).unwrap();
        let h = Rect::from_min_max(pos2(r.left(), row.top()), pos2(r.right() - 1.0, row.bottom()));
        if h.bottom() < r.top() || h.top() > r.bottom() {
            continue;
        }
        let video = r_.kind == TrackKind::Video;
        let titles = r_.kind == TrackKind::Subtitle;
        ui.painter().rect_filled(h, 0.0, th().header);
        let back = ui.interact(h, ui.scope_id().with(("head", track.id)), Sense::click());
        // The patch: which track source edits go to.
        let target = if titles { None } else if video { app.video_target } else { app.audio_target };
        let on = target == Some(r_.index);
        let patch = Rect::from_min_size(h.min + vec2(6.0, 5.0), vec2(28.0, 18.0));
        let pr = ui.interact(patch, ui.scope_id().with(("patch", track.id)), Sense::click());
        pr.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, format!("Target {}", r_.label())));
        ui.painter().rect(
            patch,
            3.0,
            if on { th().accent_dark } else { th().panel },
            Stroke::new(1.0, if on { th().accent } else { th().gray(62) }),
            StrokeKind::Inside,
        );
        label_at(ui.painter(), patch.center(), Align2::CENTER_CENTER, &r_.label(), 11.0, if on { th().bright } else { th().dim });
        if pr.on_hover_text(tr("Target track: source edits land here")).clicked() {
            let new = if on { None } else { Some(r_.index) };
            match r_.kind {
                TrackKind::Video => app.video_target = new,
                TrackKind::Audio => app.audio_target = new,
                TrackKind::Subtitle => {}
            }
        }
        let set = |app: &mut App, name: &str, f: &dyn Fn(&mut Track)| {
            app.edit(name, |t| {
                f(t.track_mut(*r_).ok_or(EditError::NoTrack)?);
                Ok(())
            });
        };
        let line = Rect::from_min_max(pos2(patch.right() + 4.0, h.top() + 4.0), pos2(h.right() - 4.0, h.top() + 25.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(line).id_salt(("buttons", track.id)), |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 1.0;
                let icon = if track.locked { Icon::Lock } else { Icon::Unlock };
                if sized_icon(ui, icon, track.locked, "Lock the track", 20.0).clicked() {
                    set(app, if track.locked { "Unlock Track" } else { "Lock Track" }, &|t| t.locked = !t.locked);
                }
                if sized_icon(ui, Icon::Sync, track.sync_lock, "Sync lock: ripple edits on other tracks move this one", 20.0).clicked() {
                    set(app, "Sync Lock", &|t| t.sync_lock = !t.sync_lock);
                }
                if sized_icon(ui, Icon::Arrow, track.auto_select, "Auto select: commands at the playhead act on this track", 20.0).clicked() {
                    set(app, "Auto Track Selector", &|t| t.auto_select = !t.auto_select);
                }
                if video || titles {
                    let icon = if track.enabled { Icon::Eye } else { Icon::EyeOff };
                    if sized_icon(ui, icon, !track.enabled, "Show or hide the track", 20.0).clicked() {
                        set(app, "Enable / Disable Track", &|t| t.enabled = !t.enabled);
                    }
                } else {
                    for (label, on, name) in [("M", track.muted, "Mute"), ("S", track.solo, "Solo")] {
                        let c = if on { if label == "M" { th().danger } else { th().selected } } else { th().dim };
                        let b = egui::Button::new(egui::RichText::new(label).color(c).strong().size(11.5)).frame(false);
                        if ui.add_sized([17.0, 20.0], b).on_hover_text(name).clicked() {
                            set(app, name, &|t| if label == "M" { t.muted = !t.muted } else { t.solo = !t.solo });
                        }
                    }
                }
            });
        });
        // The name: a double click renames.
        if h.height() > 40.0 {
            let at = Rect::from_min_max(pos2(h.left() + 7.0, h.top() + 26.0), pos2(h.right() - 6.0, h.top() + 44.0));
            let renaming = app.renaming.as_ref().is_some_and(|x| x.0 == *r_);
            if renaming {
                let (_, text) = app.renaming.as_mut().unwrap();
                let e = ui.put(at, egui::TextEdit::singleline(text).font(FontId::proportional(11.5))).named("Track name");
                e.request_focus();
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    app.renaming = None;
                } else if e.lost_focus() || ui.input(|i| i.key_pressed(egui::Key::Enter)) || e.clicked_elsewhere() {
                    let name = app.renaming.take().unwrap().1.trim().to_string();
                    set(app, "Rename Track", &|t| t.name = name.clone());
                }
            } else {
                let g = fit_text(ui.painter(), &t.track_name(*r_), FontId::proportional(11.5), th().text, at.width());
                ui.painter().galley(at.min + vec2(1.0, 1.0), g, th().text);
                if h.height() > 54.0 {
                    let n = track.clips.len();
                    label_at(ui.painter(), at.left_bottom() + vec2(1.0, -2.0), Align2::LEFT_TOP, &format!("{n} clip{}", if n == 1 { "" } else { "s" }), 10.0, th().dim);
                }
                if back.double_clicked() {
                    app.renaming = Some((*r_, t.track_name(*r_)));
                }
            }
        }
        // Video tracks grow at their top edge, sound tracks at the bottom.
        let y = if video || titles { h.top() } else { h.bottom() };
        let grip = Rect::from_x_y_ranges(h.x_range(), y - 3.0..=y + 3.0);
        let gr = ui.interact(grip, ui.scope_id().with(("grip", track.id)), Sense::drag()).on_hover_and_drag_cursor(CursorIcon::ResizeVertical);
        if gr.drag_started() {
            app.doc.begin("Track Height");
            let from = track_height(track, r_.kind);
            let y = gr.interact_pointer_pos().map_or(y, |p| p.y);
            app.drag = Some(Drag::TrackHeight { row: *r_, from, y });
        }
        back.context_menu(|ui| {
            let kind = r_.kind;
            let up_is_more = kind != TrackKind::Audio;
            if ui.button(tr("Rename…")).clicked() {
                app.renaming = Some((*r_, t.track_name(*r_)));
                ui.close();
            }
            if ui.button(tr("Add Track Above")).clicked() {
                app.edit("Add Track", |t| Ok(t.add_track(kind, Some(if up_is_more { r_.index + 1 } else { r_.index }))));
                ui.close();
            }
            if ui.button(tr("Add Track Below")).clicked() {
                app.edit("Add Track", |t| Ok(t.add_track(kind, Some(if up_is_more { r_.index } else { r_.index + 1 }))));
                ui.close();
            }
            let n = t.tracks(kind).len();
            let (up, down) = if up_is_more { (r_.index + 1 < n, r_.index > 0) } else { (r_.index > 0, r_.index + 1 < n) };
            let step = |up: bool| if up_is_more == up { r_.index + 1 } else { r_.index.wrapping_sub(1) };
            if ui.add_enabled(up, egui::Button::new(tr("Move Track Up"))).clicked() {
                app.edit("Move Track", |t| t.swap_tracks(kind, r_.index, step(true)));
                ui.close();
            }
            if ui.add_enabled(down, egui::Button::new(tr("Move Track Down"))).clicked() {
                app.edit("Move Track", |t| t.swap_tracks(kind, r_.index, step(false)));
                ui.close();
            }
            ui.separator();
            if kind == TrackKind::Audio {
                let has = track.automation.contains_key(&Auto::Volume);
                if ui.button(tr(if has { "Remove Volume Automation" } else { "Add Volume Automation" })).clicked() {
                    let at = app.playhead();
                    app.sound.show_curves = true;
                    app.edit("Volume Automation", |t| {
                        let x = t.track_mut(*r_).ok_or(EditError::NoTrack)?;
                        if x.automation.remove(&Auto::Volume).is_none() {
                            let mut a = Anim::default();
                            a.set_key(at, 0.0);
                            x.automation.insert(Auto::Volume, a);
                        }
                        Ok(())
                    });
                    ui.close();
                }
                ui.checkbox(&mut app.sound.show_curves, tr("Automation curves"));
                ui.separator();
            }
            if titles {
                if ui.button(tr("Export Subtitles…")).clicked() {
                    app.save_subtitles_dialog(r_.index);
                    ui.close();
                }
                ui.separator();
            }
            if ui.add_enabled((n > 1 || titles) && !track.locked, egui::Button::new(tr("Delete Track"))).clicked() {
                app.edit("Delete Track", |t| t.delete_track(*r_));
                ui.close();
            }
        });
    }
    ui.painter().vline(r.right(), r.y_range(), Stroke::new(1.0, th().line));
}

/// Media and library items held over or dropped on the tracks.
fn drops(app: &mut App, ui: &mut Ui, resp: &Response, geo: &Geo, layout: &Rows, t: &Timeline) {
    let Some(p) = ui.ctx().pointer_interact_pos().filter(|p| geo.area.contains(*p)) else { return };
    let m = ui.input(|i| i.modifiers);
    let Some(held) = resp.dnd_hover_payload::<Payload>().or_else(|| resp.dnd_release_payload::<Payload>()) else { return };
    let released = ui.input(|i| i.pointer.any_released());
    let f = geo.frame(p.x);
    let paint = ui.painter().with_clip_rect(geo.area);
    let ghost = |r: TrackRef, a: i64, len: i64, name: &str| {
        let row = layout.rect(r).unwrap_or_else(|| {
            // A track that does not exist yet.
            let video = r.kind == TrackKind::Video;
            let top = layout.rows.iter().find(|x| x.0.kind == r.kind).map_or(layout.divider, |x| x.1.top());
            let y = if video { top - VIDEO_H } else { layout.rows.last().unwrap().1.bottom() + 1.0 };
            Rect::from_min_size(pos2(geo.area.left(), y), vec2(geo.area.width(), AUDIO_H))
        });
        let g = Rect::from_x_y_ranges(geo.x(a as f64)..=geo.x((a + len) as f64), row.y_range());
        paint.rect(g, 3.0, Color32::from_rgba_unmultiplied(74, 146, 255, 80), Stroke::new(1.5, th().accent), StrokeKind::Inside);
        let gal = fit_text(&paint, name, FontId::proportional(11.0), th().bright, g.width() - 8.0);
        paint.galley(g.min + vec2(5.0, 4.0), gal, th().bright);
    };
    let row_locked = |r: TrackRef| t.track(r).is_some_and(|t| t.locked);
    match &*held {
        Payload::Media(_) | Payload::SourceRange(..) => {
            // Everything selected in the pool comes along, one after the other.
            let list: Vec<(Id, Option<(i64, i64)>)> = match &*held {
                Payload::SourceRange(m, a, b) => vec![(*m, Some((*a, *b)))],
                Payload::Media(m) if app.pool_pick.contains(m) => app.pool_pick.iter().map(|i| (*i, None)).collect(),
                Payload::Media(m) => vec![(*m, None)],
                _ => return,
            };
            let project = app.doc.project().clone();
            let still = app.still_frames(&project);
            let all: Vec<_> = list.iter().map(|(m, r)| project.make_clips(*m, *r, still)).collect();
            let len: i64 = all.iter().filter_map(|c| c.first()).map(|c| c.1.duration).sum();
            let mut at = f.max(0.0);
            if let Some((d, _)) = snap(app, t, &[at, at + len as f64], &[], m.shift, true) {
                at += d;
            }
            let at = at.round().max(0.0) as i64;
            let video = all.iter().flatten().any(|c| c.0 == TrackKind::Video);
            let (v, a) = if video {
                let v = layout.target(p.y, TrackKind::Video, t.video.len()).index;
                // The sound goes to the track with the same number, or the last one.
                (v, if layout.at(p.y).is_some_and(|r| r.kind == TrackKind::Audio) { layout.at(p.y).unwrap().index } else { v.min(t.audio.len() - 1) })
            } else {
                (0, layout.target(p.y, TrackKind::Audio, t.audio.len()).index)
            };
            let mut x = at;
            for (clips, (id, _)) in all.iter().zip(&list) {
                let name = project.media_item(*id).map_or("", |m| m.name.as_str());
                for (k, c) in clips {
                    ghost(TrackRef { kind: *k, index: if *k == TrackKind::Video { v } else { a } }, x, c.duration, name);
                }
                x += clips.first().map_or(0, |c| c.1.duration);
            }
            if released {
                if row_locked(TrackRef::video(v)) && video || row_locked(TrackRef::audio(a)) {
                    return app.complain(EditError::Locked.to_string());
                }
                let old = (app.video_target, app.audio_target);
                (app.video_target, app.audio_target) = (Some(v), Some(a));
                let mode = if m.command { SourceEdit::Insert } else { SourceEdit::Overwrite };
                app.place(list, mode, Some(at));
                (app.video_target, app.audio_target) = old;
            }
        }
        Payload::Library(LibraryItem::Effect(kind)) => {
            let target = layout.at(p.y).and_then(|r| Some((r, t.track(r)?.clip_at(f as i64)?.clone())));
            if let Some((r, c)) = target.filter(|x| x.0.kind == TrackKind::Video && !row_locked(x.0)) {
                ghost(r, c.start, c.duration, kind.label());
                if released {
                    app.add_effect(&[c.id], *kind);
                }
            }
        }
        Payload::Library(LibraryItem::Look(i)) => {
            let target = layout.at(p.y).and_then(|r| Some((r, t.track(r)?.clip_at(f as i64)?.clone())));
            if let Some((r, c)) = target.filter(|x| x.0.kind == TrackKind::Video && !row_locked(x.0)) {
                ghost(r, c.start, c.duration, LibraryItem::Look(*i).label());
                if released {
                    app.add_look(&[c.id], *i);
                }
            }
        }
        Payload::Library(LibraryItem::AudioEffect(kind)) => {
            let target = layout.at(p.y).and_then(|r| Some((r, t.track(r)?.clip_at(f as i64)?.clone())));
            if let Some((r, c)) = target.filter(|x| x.0.kind == TrackKind::Audio && !row_locked(x.0)) {
                ghost(r, c.start, c.duration, kind.label());
                if released {
                    app.add_audio_effect(&[c.id], *kind);
                }
            }
        }
        Payload::Library(LibraryItem::Transition(kind)) => {
            let Some(r) = layout.at(p.y).filter(|r| !row_locked(*r)) else { return };
            let near = t
                .track(r)
                .unwrap()
                .clips
                .iter()
                .flat_map(|c| [(c.id, Edge::Start, c.start), (c.id, Edge::End, c.end())])
                .min_by(|a, b| (a.2 as f64 - f).abs().total_cmp(&(b.2 as f64 - f).abs()))
                .filter(|e| (e.2 as f64 - f).abs() * geo.zoom < 80.0);
            if let Some((id, edge, at)) = near {
                let len = t.fps.timecode_base();
                ghost(r, at - len / 2, len, kind.label());
                if released {
                    app.add_transitions_at(vec![(id, edge)], *kind);
                }
            }
        }
        Payload::Library(item) => {
            let r = layout.target(p.y, TrackKind::Video, t.video.len());
            let len = app.still_frames(app.doc.project());
            let mut at = f.max(0.0);
            if let Some((d, _)) = snap(app, t, &[at, at + len as f64], &[], m.shift, true) {
                at += d;
            }
            let at = at.round().max(0.0) as i64;
            ghost(r, at, len, item.label());
            if released {
                app.place_generator(*item, Some(r), at);
            }
        }
    }
    if released {
        egui::DragAndDrop::clear_payload(ui.ctx());
    }
}

fn scroll_bar(app: &mut App, ui: &mut Ui, r: Rect, t: &Timeline) {
    let span = r.width() as f64 / app.view.zoom;
    let total = (t.duration() as f64 * 1.1).max(app.view.scroll + span).max(1.0);
    ui.painter().rect_filled(r, 0.0, th().panel);
    let k = r.width() as f64 / total;
    let w = (span * k).max(24.0) as f32;
    let x = r.left() + (app.view.scroll * k) as f32;
    let bar = Rect::from_min_size(pos2(x.min(r.right() - w), r.top() + 2.0), vec2(w, r.height() - 4.0));
    let resp = ui.interact(r, ui.scope_id().with("scroll"), Sense::click_and_drag());
    let c = if resp.dragged() { th().accent } else if resp.hovered() { th().gray(110) } else { th().gray(75) };
    ui.painter().rect_filled(bar, 3.0, c);
    if resp.dragged() {
        app.view.scroll = (app.view.scroll + resp.drag_delta().x as f64 / k).clamp(0.0, (total - span * 0.2).max(0.0));
    }
}

/// The whole timeline in a narrow strip: a click goes there, and the lower timeline follows.
pub fn overview(app: &mut App, ui: &mut Ui) {
    let t = app.t().clone();
    let rows = t.video.len() + t.audio.len();
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), (rows as f32 * 9.0 + 10.0).clamp(30.0, 80.0)), Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, "Whole timeline"));
    let p = ui.painter().with_clip_rect(r);
    p.rect_filled(r, 0.0, th().back);
    let len = t.duration().max(1) as f32;
    let x = |f: i64| r.left() + 6.0 + (r.width() - 12.0) * f as f32 / len;
    let h = (r.height() - 8.0) / rows.max(1) as f32;
    for (i, (track, sound)) in t.video.iter().rev().map(|t| (t, false)).chain(t.audio.iter().map(|t| (t, true))).enumerate() {
        let y = r.top() + 4.0 + i as f32 * h;
        for c in &track.clips {
            let b = Rect::from_min_max(pos2(x(c.start), y), pos2((x(c.end()) - 1.0).max(x(c.start) + 1.0), y + h - 1.0));
            let color = match c.kind {
                _ if sound => th().clip_audio,
                ClipKind::Title(_) => th().clip_title,
                ClipKind::Media { .. } => th().clip_video,
                _ => th().clip_nested,
            };
            p.rect_filled(b, 1.5, if app.pick.has(c.id) { th().selected } else { color });
        }
    }
    // The part the lower timeline shows.
    let (a, b) = (app.view.scroll as i64, (app.view.scroll + app.view.width as f64 / app.view.zoom) as i64);
    p.rect_stroke(Rect::from_x_y_ranges(x(a)..=x(b), r.y_range()).shrink(1.0), 2.0, Stroke::new(1.0, th().dim), StrokeKind::Inside);
    p.vline(x(app.playhead()), r.y_range(), Stroke::new(1.5, th().playhead));
    if let (true, Some(q)) = (resp.is_pointer_button_down_on() || resp.clicked(), resp.interact_pointer_pos()) {
        let f = ((q.x - r.left() - 6.0) / (r.width() - 12.0) * len) as i64;
        app.viewer = Viewer::Timeline;
        app.go(f.clamp(0, len as i64));
        app.reveal(f.max(0));
    }
}
