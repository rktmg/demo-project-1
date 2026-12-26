// SPDX-License-Identifier: GPL-3.0-or-later
//! The source and timeline viewers: picture, scrub bar, transport.

use super::widgets::*;
use crate::app::*;
use crate::lang::tr;
use crate::theme::*;
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, Sense, Stroke, Ui};
use yc_core::edit::SourceEdit;
use yc_core::time::{parse_timecode, timecode};
use yc_core::{Edge, Rational};

/// Both viewers side by side; a narrow window shows the active one.
pub fn pair(app: &mut App, ui: &mut Ui) {
    if !app.multicam_view {
        app.cameras = None;
    }
    if app.source.is_none() && !app.multicam_view {
        return timeline(app, ui);
    }
    if ui.available_width() < 560.0 {
        return if app.viewer == Viewer::Source && app.source.is_some() { one(app, ui, Viewer::Source) } else { timeline(app, ui) };
    }
    let r = ui.available_rect_before_wrap();
    let mid = r.center().x.round();
    let left = Rect::from_min_max(r.min, pos2(mid - 1.0, r.max.y));
    let right = Rect::from_min_max(pos2(mid + 1.0, r.min.y), r.max);
    ui.scope_builder(egui::UiBuilder::new().max_rect(left), |ui| {
        if app.multicam_view { super::multicam::show(app, ui) } else { one(app, ui, Viewer::Source) }
    });
    ui.scope_builder(egui::UiBuilder::new().max_rect(right), |ui| timeline(app, ui));
    ui.painter().vline(mid, r.y_range(), Stroke::new(2.0, th().line));
}

pub fn timeline(app: &mut App, ui: &mut Ui) {
    one(app, ui, Viewer::Timeline);
}

/// Nothing but the picture, over the whole screen.
pub fn whole(app: &mut App, ui: &mut Ui) {
    let i = info(app, Viewer::Timeline);
    let r = ui.available_rect_before_wrap();
    let page = std::mem::replace(&mut app.page, Page::Deliver);
    picture_area(app, ui, Viewer::Timeline, &i, r);
    app.page = page;
}

struct Info {
    name: String,
    fps: Rational,
    frames: i64,
    size: (u32, u32),
    marks: (Option<i64>, Option<i64>),
    start: i64,
    frame: i64,
    playing: bool,
}

fn info(app: &App, which: Viewer) -> Info {
    match (which, &app.source) {
        (Viewer::Source, Some(s)) => {
            let item = app.doc.project().media_item(s.media);
            Info {
                name: item.map_or(String::new(), |m| m.name.clone()),
                fps: s.fps,
                frames: s.frames,
                size: item.filter(|m| m.has_video()).map_or((16, 9), |m| (m.width, m.height)),
                marks: (s.mark_in, s.mark_out),
                start: 0,
                frame: s.player.frame(),
                playing: s.player.is_playing(),
            }
        }
        _ => {
            let t = app.t();
            Info {
                name: t.name.clone(),
                fps: t.fps,
                frames: t.duration(),
                size: (t.width, t.height),
                marks: (t.mark_in, t.mark_out),
                start: t.start_timecode,
                frame: app.player.frame(),
                playing: app.player.is_playing(),
            }
        }
    }
}

fn one(app: &mut App, ui: &mut Ui, which: Viewer) {
    let i = info(app, which);
    let active = app.viewer == which || app.source.is_none();
    let area = ui.available_rect_before_wrap();
    // A click anywhere in a viewer makes it the one the transport keys act on.
    if ui.input(|p| p.pointer.any_pressed() && p.pointer.interact_pos().is_some_and(|q| area.contains(q))) && app.dialog.is_none() {
        app.viewer = which;
    }
    head(app, ui, which, &i, active);
    let r = ui.available_rect_before_wrap();
    let picture = Rect::from_min_max(r.min, pos2(r.max.x, r.max.y - 58.0));
    picture_area(app, ui, which, &i, picture.shrink(6.0));
    let bar = Rect::from_min_size(pos2(r.min.x + 10.0, picture.max.y), vec2(r.width() - 20.0, 20.0));
    scrub(app, ui, which, &i, bar);
    let foot = Rect::from_min_max(pos2(r.min.x, bar.max.y + 2.0), r.max);
    ui.scope_builder(egui::UiBuilder::new().max_rect(foot), |ui| transport(app, ui, which, &i));
}

fn head(app: &mut App, ui: &mut Ui, which: Viewer, i: &Info, active: bool) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, th().header);
    let c = if active { th().bright } else { th().dim };
    let title = if which == Viewer::Source { format!("Source: {}", i.name) } else { i.name.clone() };
    let g = fit_text(ui.painter(), &title, FontId::proportional(13.0), c, r.width() - 230.0);
    let at = pos2(r.center().x - g.size().x / 2.0, r.center().y - g.size().y / 2.0);
    ui.painter().galley(at, g, c);
    let tc = timecode(i.start + i.frame, i.fps);
    // The timecode is a field: typing a time goes there.
    let field = Rect::from_min_max(pos2(r.max.x - 100.0, r.min.y + 4.0), pos2(r.max.x - 6.0, r.max.y - 4.0));
    let id = ui.scope_id().with(("tc", which == Viewer::Source));
    let mut text = ui.data(|d| d.get_temp::<String>(id));
    let editing = text.is_some();
    let mut shown = text.clone().unwrap_or(tc);
    let edit = egui::TextEdit::singleline(&mut shown)
        .id(id.with("edit"))
        .font(FontId::monospace(12.5))
        .text_color(th().bright)
        .frame(egui::Frame::NONE)
        .align(Align2::RIGHT_CENTER);
    let resp = ui.put(field, edit).named("Timecode");
    if resp.gained_focus() {
        text = Some(String::new());
    } else if resp.has_focus() && editing {
        text = Some(shown.clone());
    }
    if resp.lost_focus() {
        if ui.input(|i| i.key_pressed(egui::Key::Enter)) {
            if let Some(f) = parse_timecode(&shown, i.fps) {
                // Times inside the first hour are positions from the start.
                let f = if f >= i.start { f - i.start } else { f };
                app.viewer = which;
                app.go(f);
            }
        }
        text = None;
    }
    ui.data_mut(|d| match text {
        Some(t) => drop(d.insert_temp(id, t)),
        None => d.remove::<String>(id),
    });
    if which == Viewer::Timeline {
        let left = Rect::from_min_size(r.min + vec2(6.0, 4.0), vec2(90.0, 20.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(left), |ui| {
            let names = ["Full Res", "Half Res", "Quarter Res"];
            let now = [1, 2, 4].iter().position(|p| *p == app.proxy).unwrap_or(0);
            egui::ComboBox::from_id_salt("res").selected_text(tr(names[now])).width(86.0).show_ui(ui, |ui| {
                for (n, k) in names.iter().zip([1, 2, 4]) {
                    ui.selectable_value(&mut app.proxy, k, tr(n));
                }
            }).response.named("Viewer resolution");
        });
    } else {
        let left = Rect::from_min_size(r.min + vec2(6.0, 4.0), vec2(20.0, 20.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(left), |ui| {
            if ui.small_button("×").on_hover_text(tr("Close the source viewer")).clicked() {
                app.source = None;
                app.viewer = Viewer::Timeline;
            }
        });
    }
}

fn picture_area(app: &mut App, ui: &mut Ui, which: Viewer, i: &Info, area: Rect) {
    if area.width() < 20.0 || area.height() < 20.0 {
        return;
    }
    let k = (area.width() / i.size.0 as f32).min(area.height() / i.size.1 as f32);
    let r = Rect::from_center_size(area.center(), vec2(i.size.0 as f32 * k, i.size.1 as f32 * k));
    // Draw at the size on screen, never larger than the timeline itself.
    let dpi = ui.ctx().pixels_per_point();
    let s = (k * dpi).min(1.0) / if which == Viewer::Timeline { app.proxy as f32 } else { 1.0 };
    let even = |v: f32| ((v / 2.0).round() as usize * 2).max(2);
    let size = (even(i.size.0 as f32 * s), even(i.size.1 as f32 * s));
    let (key, player) = match (which, &app.source) {
        (Viewer::Source, Some(s)) => ("source", &s.player),
        _ => ("program", &app.player),
    };
    // While the window is being resized the old size stays, stretched.
    if !ui.input(|i| i.pointer.any_down()) || player.with_shown(|_| ()).is_none() {
        player.set_size(size.0, size.1);
    }
    let shown = player.with_shown(|s| (s.serial, s.image.clone()));
    ui.painter().rect_filled(r, 0.0, Color32::BLACK);
    if let Some((serial, img)) = shown {
        let id = texture(app, key, serial, [img.w, img.h], || img.data.clone());
        ui.painter().image(id, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    }
    if which == Viewer::Timeline && app.page == Page::Color {
        wipe(app, ui, r);
    }
    if which == Viewer::Timeline && app.prefs.safe_areas && !app.cinema {
        for k in [0.9, 0.8] {
            outline(ui.painter(), Rect::from_center_size(r.center(), r.size() * k), Color32::from_white_alpha(90), 1.0);
        }
        for d in [vec2(10.0, 0.0), vec2(0.0, 10.0)] {
            ui.painter().line_segment([r.center() - d, r.center() + d], Stroke::new(1.0, Color32::from_white_alpha(90)));
        }
    }
    let resp = ui.interact(r, ui.scope_id().with(("picture", key)), Sense::click_and_drag());
    if which == Viewer::Source {
        if let Some(p) = app.source_payload() {
            resp.dnd_set_drag_payload(p);
        }
        return;
    }
    if resp.dnd_hover_payload::<Payload>().is_some() {
        outline(ui.painter(), r, th().accent, 2.0);
        label_at(ui.painter(), r.center(), Align2::CENTER_CENTER, "Overwrite at the playhead", 18.0, th().bright);
    }
    if let Some(p) = resp.dnd_release_payload::<Payload>() {
        match (*p).clone() {
            Payload::Media(m) => app.place(vec![(m, None)], SourceEdit::Overwrite, None),
            Payload::SourceRange(m, a, b) => app.place(vec![(m, Some((a, b)))], SourceEdit::Overwrite, None),
            Payload::Library(l) => app.add_library(l),
        }
        return;
    }
    if app.page == Page::Color {
        if app.color.picking {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
            if let (true, Some(p)) = (resp.clicked(), resp.interact_pointer_pos()) {
                super::windows::pick_colour(app, r, p, ui.input(|i| i.modifiers));
            }
        } else if matches!(app.color.palette, super::color::Palette::Window | super::color::Palette::Tracker) && !app.player.is_playing() {
            super::windows::overlay(app, ui, r);
        }
        return;
    }
    if app.page == Page::Edit && !app.player.is_playing() {
        if let Some((_, c)) = app.primary().filter(|c| c.1.zoom_move.is_some() && c.1.contains(app.player.frame())) {
            super::extras::zoom_frames(app, ui, &c, r);
            return;
        }
    }
    transform_box(app, ui, r, k, &resp);
    if app.t().duration() == 0 {
        let text = if app.doc.project().media.is_empty() {
            "Drop video, sound or pictures here,\nor press Ctrl+I to import"
        } else {
            "Drag a clip from the Media Pool to the timeline"
        };
        label_at(ui.painter(), r.center(), Align2::CENTER_CENTER, text, 14.0, th().dim);
    }
}

/// The still that is compared with, over a part of the picture. Its edge can be dragged.
fn wipe(app: &mut App, ui: &mut Ui, r: Rect) {
    let Some(w) = &app.color.wipe else { return };
    let (img, at, upright) = (w.picture.clone(), w.at, w.upright);
    let id = texture(app, "wipe", std::sync::Arc::as_ptr(&img) as u64, [img.w, img.h], || img.data.clone());
    let edge = if upright { pos2(r.left() + r.width() * at, r.bottom()) } else { pos2(r.right(), r.top() + r.height() * at) };
    let part = Rect::from_min_max(r.min, edge);
    let uv = Rect::from_min_max(pos2(0.0, 0.0), if upright { pos2(at, 1.0) } else { pos2(1.0, at) });
    ui.painter().image(id, part, uv, Color32::WHITE);
    let line = if upright { [edge - vec2(0.0, r.height()), edge] } else { [edge - vec2(r.width(), 0.0), edge] };
    ui.painter().line_segment(line, Stroke::new(1.5, th().bright));
    let grip = ui.interact(Rect::from_two_pos(line[0], line[1]).expand(6.0), ui.scope_id().with("wipe"), Sense::click_and_drag());
    if let (true, Some(m)) = (grip.dragged(), grip.interact_pointer_pos()) {
        let new = if upright { (m.x - r.left()) / r.width() } else { (m.y - r.top()) / r.height() };
        app.color.wipe.as_mut().unwrap().at = new.clamp(0.0, 1.0);
    }
    if grip.double_clicked() {
        app.color.wipe.as_mut().unwrap().upright = !upright;
    }
    grip.on_hover_cursor(if upright { egui::CursorIcon::ResizeHorizontal } else { egui::CursorIcon::ResizeVertical });
}

/// Moves the selected clip by dragging the picture; its frame shows as a thin outline.
fn transform_box(app: &mut App, ui: &mut Ui, r: Rect, k: f32, resp: &egui::Response) {
    use yc_core::ParamId::*;
    let frame = app.player.frame();
    if app.player.is_playing() || app.page != Page::Edit {
        return;
    }
    let Some((track, clip)) = app.primary() else { return };
    if track.kind != yc_core::TrackKind::Video || !clip.contains(frame) || clip.kind == yc_core::ClipKind::Adjustment {
        return;
    }
    let local = frame - clip.start;
    let pts = super::windows::Map::clip(app, &clip, local, r).frame().to_vec();
    ui.painter().add(egui::Shape::closed_line(pts, Stroke::new(1.0, th().selected.gamma_multiply(0.8))));
    if resp.drag_started() {
        app.doc.begin("Move Picture");
        let start = resp.interact_pointer_pos().unwrap_or_default() - resp.drag_delta();
        ui.data_mut(|d| d.insert_temp(resp.id, start));
    }
    if resp.dragged() && app.doc.in_gesture() {
        let from: egui::Pos2 = ui.data(|d| d.get_temp(resp.id)).unwrap_or_default();
        let mut d = (resp.interact_pointer_pos().unwrap_or(from) - from) / k;
        if ui.input(|i| i.modifiers.shift) {
            if d.x.abs() > d.y.abs() { d.y = 0.0 } else { d.x = 0.0 }
        }
        // Always from where the clip was when the drag began.
        let _ = app.doc.update(|p| {
            let c = p.timeline_mut().clip_mut(clip.id).ok_or(yc_core::EditError::NoSuchClip)?;
            for (id, by) in [(PosX, d.x), (PosY, d.y)] {
                let was = c.params.at(id, local);
                c.params.set(id, local, (was + by as f64).round());
            }
            Ok(())
        });
    }
    if resp.drag_stopped() {
        app.doc.commit();
    }
}

fn scrub(app: &mut App, ui: &mut Ui, which: Viewer, i: &Info, r: Rect) {
    let resp = ui.interact(r, ui.scope_id().with(("scrub", which == Viewer::Source)), Sense::click_and_drag());
    let y = r.center().y;
    let len = i.frames.max(1) as f32;
    let x = |f: i64| r.left() + r.width() * (f as f32 / len).clamp(0.0, 1.0);
    ui.painter().hline(r.x_range(), y, Stroke::new(3.0, th().gray(52)));
    if i.marks.0.is_some() || i.marks.1.is_some() {
        let (a, b) = (x(i.marks.0.unwrap_or(0)), x(i.marks.1.unwrap_or(i.frames)));
        ui.painter().hline(a..=b, y, Stroke::new(3.0, th().accent));
    }
    let head = x(i.frame);
    ui.painter().vline(head, r.y_range(), Stroke::new(1.5, th().playhead));
    ui.painter().circle_filled(pos2(head, y), 5.0, th().playhead);
    if resp.is_pointer_button_down_on() || resp.clicked() {
        if let Some(p) = resp.interact_pointer_pos() {
            app.viewer = which;
            let f = ((p.x - r.left()) / r.width() * len).floor() as i64;
            app.go(f.clamp(0, (i.frames - 1).max(0)));
        }
    }
}

fn transport(app: &mut App, ui: &mut Ui, which: Viewer, i: &Info) {
    let mut act = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        let n = if which == Viewer::Source { 11.0 } else { 8.0 };
        ui.add_space(((ui.available_width() - n * 26.0) / 2.0).max(4.0));
        let mut button = |ui: &mut Ui, icon, on, tip: &str, what: u8| {
            if icon_button(ui, icon, on, tip).clicked() {
                act = Some(what);
            }
        };
        button(ui, Icon::First, false, "Go to start (Home)", 0);
        button(ui, Icon::Prev, false, "One frame back (←)", 1);
        button(ui, Icon::PlayBack, false, "Play backwards (J)", 2);
        let (icon, tip) = if i.playing { (Icon::Pause, "Pause (Space)") } else { (Icon::Play, "Play (Space)") };
        button(ui, icon, i.playing, tip, 3);
        button(ui, Icon::Next, false, "One frame forward (→)", 4);
        button(ui, Icon::Last, false, "Go to end (End)", 5);
        button(ui, Icon::MarkIn, i.marks.0.is_some(), "Mark in (I)", 6);
        button(ui, Icon::MarkOut, i.marks.1.is_some(), "Mark out (O)", 7);
        if which == Viewer::Source {
            button(ui, Icon::Insert, false, "Insert into the timeline (F9)", 8);
            button(ui, Icon::Overwrite, false, "Overwrite (F10)", 9);
            button(ui, Icon::OnTop, false, "Place on top (F12)", 10);
        }
    });
    let Some(a) = act else { return };
    app.viewer = which;
    match a {
        0 => app.go(0),
        1 => app.step(-1),
        2 => app.shuttle(-1.0),
        3 => app.toggle_play(1.0),
        4 => app.step(1),
        5 => app.go((i.frames - 1).max(0)),
        6 => app.mark(Edge::Start),
        7 => app.mark(Edge::End),
        8 => app.source_edit(SourceEdit::Insert),
        9 => app.source_edit(SourceEdit::Overwrite),
        _ => app.source_edit(SourceEdit::PlaceOnTop),
    }
}
