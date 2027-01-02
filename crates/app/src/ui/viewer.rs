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
    let picture = Rect::from_min_max(r.min, pos2(r.max.x, r.max.y - 60.0));
    picture_area(app, ui, which, &i, picture.shrink2(vec2(10.0, 8.0)));
    let bar = Rect::from_min_size(pos2(r.min.x + 12.0, picture.max.y), vec2(r.width() - 24.0, 18.0));
    scrub(app, ui, which, &i, bar);
    let foot = Rect::from_min_max(pos2(r.min.x + 12.0, bar.max.y), r.max - vec2(12.0, 2.0));
    transport(app, ui, which, &i, foot);
}

/// The bar over a picture: what it is, and how it is shown.
fn head(app: &mut App, ui: &mut Ui, which: Viewer, i: &Info, active: bool) {
    let both = app.source.is_some() || app.multicam_view;
    let wide = ui.available_width() > 430.0;
    bar(ui, |ui| {
        let c = if active { th().bright } else { th().dim };
        if both && active {
            let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 3.0, th().accent);
        }
        let title = if which == Viewer::Source { format!("{}: {}", tr("Source"), i.name) } else { i.name.clone() };
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if which == Viewer::Source {
                if icon_button(ui, Icon::Close, false, "Close the source viewer").clicked() {
                    app.source = None;
                    app.viewer = Viewer::Timeline;
                }
            } else {
                if icon_button(ui, Icon::Full, false, "Full screen (P)").clicked() {
                    app.run("cinema");
                }
                if icon_button(ui, Icon::Crop, app.prefs.safe_areas, "Guides: what televisions and apps may cover").clicked() {
                    app.run("safe-areas");
                }
                let names = ["Full Res", "Half Res", "Quarter Res"];
                let now = [1, 2, 4].iter().position(|p| *p == app.proxy).unwrap_or(0);
                let shown = if wide { names[now] } else { ["1/1", "1/2", "1/4"][now] };
                egui::ComboBox::from_id_salt("res").selected_text(tr(shown)).width(if wide { 92.0 } else { 52.0 }).show_ui(ui, |ui| {
                    for (n, k) in names.iter().zip([1, 2, 4]) {
                        ui.selectable_value(&mut app.proxy, k, tr(n));
                    }
                }).response.on_hover_text(tr("Less detail plays more smoothly. Exports are always full")).named("Viewer resolution");
                let b = egui::Button::new(egui::RichText::new(crate::tools::shape(i.size.0, i.size.1)).size(12.0));
                if ui.add(b).on_hover_text(tr("Shape of the film: wide, upright or square")).clicked() {
                    app.run("reframe");
                }
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.add(egui::Label::new(egui::RichText::new(title).font(heavy(12.5)).color(c)).truncate());
            });
        });
    });
}

/// The time under the playhead as a field: typing a time goes there.
fn clock(app: &mut App, ui: &mut Ui, which: Viewer, i: &Info, field: Rect) {
    let tc = timecode(i.start + i.frame, i.fps);
    let id = ui.scope_id().with(("tc", which == Viewer::Source));
    let mut text = ui.data(|d| d.get_temp::<String>(id));
    let editing = text.is_some();
    let mut shown = text.clone().unwrap_or(tc);
    let edit = egui::TextEdit::singleline(&mut shown)
        .id(id.with("edit"))
        .font(FontId::monospace(13.0))
        .text_color(th().bright)
        .frame(egui::Frame::NONE);
    let resp = ui.put(field, edit).on_hover_text(tr("Click and type a time to go there")).named("Timecode");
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
        guides(ui, r, i.size);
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
        label_at(ui.painter(), r.center(), Align2::CENTER_CENTER, tr("Overwrite at the playhead"), 18.0, th().bright);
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
        if app.doc.project().media.is_empty() && !app.cinema {
            welcome(app, ui, area);
        } else {
            let text = tr("Press the plus on a clip, or drag it to the timeline");
            label_at(ui.painter(), r.center(), Align2::CENTER_CENTER, text, 13.0, Color32::from_gray(150));
        }
    }
}

/// What televisions cut off, or on upright films, what apps lay over the picture.
fn guides(ui: &mut Ui, r: Rect, size: (u32, u32)) {
    let p = ui.painter();
    let faint = Stroke::new(1.0, Color32::from_white_alpha(90));
    if size.1 > size.0 {
        // Roughly where the buttons and texts of short-video apps are.
        let clear = Rect::from_min_max(r.min + vec2(r.width() * 0.05, r.height() * 0.12), pos2(r.right() - r.width() * 0.17, r.bottom() - r.height() * 0.2));
        let dark = Color32::from_black_alpha(110);
        for part in [
            Rect::from_min_max(r.min, pos2(r.right(), clear.top())),
            Rect::from_min_max(pos2(r.left(), clear.bottom()), r.max),
            Rect::from_min_max(pos2(clear.right(), clear.top()), pos2(r.right(), clear.bottom())),
        ] {
            p.rect_filled(part, 0.0, dark);
        }
        p.rect_stroke(clear, 2.0, faint, egui::StrokeKind::Inside);
        label_at(p, pos2(r.center().x, r.bottom() - 6.0), Align2::CENTER_BOTTOM, tr("Apps may cover the dark parts"), 10.0, Color32::from_white_alpha(190));
        return;
    }
    for k in [0.9, 0.8] {
        outline(p, Rect::from_center_size(r.center(), r.size() * k), Color32::from_white_alpha(90), 1.0);
    }
    for d in [vec2(10.0, 0.0), vec2(0.0, 10.0)] {
        p.line_segment([r.center() - d, r.center() + d], faint);
    }
}

/// An empty project: the first steps, where the picture will be.
fn welcome(app: &mut App, ui: &mut Ui, area: Rect) {
    ui.painter().rect_filled(area.expand2(vec2(10.0, 8.0)), 0.0, th().back);
    let recent: Vec<_> = app.prefs.recent.iter().filter(|p| p.exists()).take(3).cloned().collect();
    let shapes = [("16:9", 1920, 1080, "YouTube, television"), ("9:16", 1080, 1920, "Shorts, Reels, TikTok"), ("1:1", 1080, 1080, "Square posts"), ("4:5", 1080, 1350, "Upright posts")];
    let high = area.height() > 300.0;
    let h = 130.0 + if high { 108.0 } else { 0.0 } + if recent.is_empty() || !high { 0.0 } else { 26.0 + recent.len() as f32 * 24.0 };
    let w = 380f32.min(area.width() - 8.0);
    let r = Rect::from_center_size(area.center(), vec2(w, h.min(area.height())));
    ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
        ui.vertical_centered(|ui| {
            let (m, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
            super::top::mark(ui.painter(), m);
            ui.add_space(2.0);
            ui.label(egui::RichText::new(tr("Start a film")).font(heavy(17.0)).color(th().bright));
            ui.label(egui::RichText::new(tr("Drop video, sound or pictures anywhere on the window")).color(th().dim));
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space((w - 250.0) / 2.0);
            if primary(ui, "Import Media", vec2(122.0, 30.0)).clicked() {
                app.import_dialog();
            }
            if ui.add(egui::Button::new(tr("Open Project")).min_size(vec2(118.0, 30.0))).clicked() {
                app.run("open");
            }
        });
        if !high {
            return;
        }
        ui.add_space(10.0);
        ui.vertical_centered(|ui| ui.label(egui::RichText::new(tr("Shape of the film")).color(th().dim).small()));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let cell = (w - 24.0) / 4.0;
            for (name, x, y, what) in shapes {
                let (b, resp) = ui.allocate_exact_size(vec2(cell, 68.0), Sense::click());
                let on = (app.t().width, app.t().height) == (x, y);
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, format!("Shape {name}")));
                ui.painter().rect_filled(b, size::ROUND_CARD, if resp.hovered() { th().hover } else { th().panel });
                if on {
                    ui.painter().rect_stroke(b, size::ROUND_CARD, Stroke::new(1.5, th().accent), egui::StrokeKind::Inside);
                }
                let k = 28.0 / x.max(y) as f32;
                let f = Rect::from_center_size(pos2(b.center().x, b.top() + 22.0), vec2(x as f32 * k, y as f32 * k));
                ui.painter().rect_stroke(f, 2.0, Stroke::new(1.5, if on { th().accent } else { th().dim }), egui::StrokeKind::Inside);
                label_at(ui.painter(), pos2(b.center().x, b.bottom() - 15.0), Align2::CENTER_CENTER, name, 12.0, th().text);
                if resp.on_hover_text(tr(what)).clicked() {
                    app.edit("Shape of the Film", |t| {
                        (t.width, t.height) = (x, y);
                        Ok(())
                    });
                }
            }
        });
        if !recent.is_empty() {
            ui.add_space(6.0);
            ui.label(egui::RichText::new(tr("Recent")).color(th().dim).small());
            for p in recent {
                let (b, resp) = ui.allocate_exact_size(vec2(w, 22.0), Sense::click());
                if resp.hovered() {
                    ui.painter().rect_filled(b, size::ROUND, th().hover);
                }
                let name = p.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                label_at(ui.painter(), b.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, &name, 12.0, th().text);
                if resp.on_hover_text(p.display().to_string()).clicked() {
                    app.guarded(After::Open(p));
                }
            }
        }
    });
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
    let pts = super::windows::Map::clip(app, &clip, local, r).frame();
    let line = Stroke::new(1.2, th().selected);
    ui.painter().add(egui::Shape::closed_line(pts.to_vec(), line));
    if handles(app, ui, &clip, local, pts) {
        return;
    }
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

/// Corners that scale and a handle that turns the clip. Returns whether one is held.
fn handles(app: &mut App, ui: &mut Ui, clip: &yc_core::Clip, local: i64, pts: [egui::Pos2; 4]) -> bool {
    use yc_core::ParamId::*;
    let middle = egui::Pos2::ZERO + pts.iter().fold(vec2(0.0, 0.0), |s, p| s + p.to_vec2()) / 4.0;
    let size = (pts[1] - pts[0]).length().min((pts[3] - pts[0]).length());
    // On tiny pictures the handles would leave no place to take the picture itself.
    if size < 40.0 {
        return false;
    }
    let top = pts[0] + (pts[1] - pts[0]) * 0.5;
    let knob = top + (top - middle).normalized() * 20.0;
    let turn = ui.clip_rect().contains(knob);
    let mut held = false;
    for (n, at) in pts.into_iter().chain(turn.then_some(knob)).enumerate() {
        let id = ui.scope_id().with(("handle", n));
        let resp = ui.interact(Rect::from_center_size(at, vec2(16.0, 16.0)), id, Sense::drag());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, if n == 4 { "Turn the clip".into() } else { format!("Scale the clip {n}") }));
        let hot = resp.hovered() || resp.dragged();
        let p = ui.painter();
        if n == 4 {
            p.line_segment([top, knob], Stroke::new(1.0, th().selected));
            p.circle(at, if hot { 6.0 } else { 5.0 }, Color32::WHITE, Stroke::new(1.0, Color32::from_black_alpha(160)));
        } else {
            p.rect(Rect::from_center_size(at, vec2(9.0, 9.0) * if hot { 1.2 } else { 1.0 }), 2.0, Color32::WHITE, Stroke::new(1.0, Color32::from_black_alpha(160)), egui::StrokeKind::Outside);
        }
        if resp.drag_started() {
            app.doc.begin(if n == 4 { "Turn Picture" } else { "Scale Picture" });
            let from = resp.interact_pointer_pos().unwrap_or(at) - resp.drag_delta();
            ui.data_mut(|d| d.insert_temp(id, (from, middle)));
        }
        if resp.dragged() && app.doc.in_gesture() {
            let (from, middle): (egui::Pos2, egui::Pos2) = ui.data(|d| d.get_temp(id)).unwrap_or((at, middle));
            let now = resp.interact_pointer_pos().unwrap_or(from);
            let (a, b) = (from - middle, now - middle);
            let free = ui.input(|i| i.modifiers.shift);
            let _ = app.doc.update(|p| {
                let c = p.timeline_mut().clip_mut(clip.id).ok_or(yc_core::EditError::NoSuchClip)?;
                if n == 4 {
                    let by = (b.angle() - a.angle()).to_degrees();
                    let by = (by + 540.0).rem_euclid(360.0) - 180.0;
                    let mut v = c.params.at(Rotation, local) + by as f64;
                    // Upright and level are easy to find again; Shift turns freely.
                    let near = (v / 90.0).round() * 90.0;
                    if !free && (v - near).abs() < 3.0 {
                        v = near;
                    }
                    c.params.set(Rotation, local, (v * 10.0).round() / 10.0);
                } else {
                    let k = (b.length() / a.length().max(1.0)) as f64;
                    for id in [ZoomX, ZoomY] {
                        let v = (c.params.at(id, local) * k).clamp(0.01, 20.0);
                        c.params.set(id, local, (v * 1000.0).round() / 1000.0);
                    }
                }
                Ok(())
            });
            held = true;
        }
        if resp.drag_stopped() {
            app.doc.commit();
        }
        resp.on_hover_and_drag_cursor(if n == 4 { egui::CursorIcon::Grab } else if n % 2 == 0 { egui::CursorIcon::ResizeNwSe } else { egui::CursorIcon::ResizeNeSw });
    }
    held
}

fn scrub(app: &mut App, ui: &mut Ui, which: Viewer, i: &Info, r: Rect) {
    let resp = ui.interact(r, ui.scope_id().with(("scrub", which == Viewer::Source)), Sense::click_and_drag());
    let y = r.center().y;
    let len = i.frames.max(1) as f32;
    let x = |f: i64| r.left() + r.width() * (f as f32 / len).clamp(0.0, 1.0);
    ui.painter().hline(r.x_range(), y, Stroke::new(3.0, th().gray(48)));
    ui.painter().hline(r.left()..=x(i.frame), y, Stroke::new(3.0, th().gray(110)));
    if i.marks.0.is_some() || i.marks.1.is_some() {
        let (a, b) = (x(i.marks.0.unwrap_or(0)), x(i.marks.1.unwrap_or(i.frames)));
        ui.painter().hline(a..=b, y, Stroke::new(3.0, th().accent));
    }
    let head = x(i.frame);
    let hot = resp.hovered() || resp.dragged();
    ui.painter().circle_filled(pos2(head, y), if hot { 6.5 } else { 5.0 }, th().playhead);
    if resp.is_pointer_button_down_on() || resp.clicked() {
        if let Some(p) = resp.interact_pointer_pos() {
            app.viewer = which;
            let f = ((p.x - r.left()) / r.width() * len).floor() as i64;
            app.go(f.clamp(0, (i.frames - 1).max(0)));
        }
    }
}

fn transport(app: &mut App, ui: &mut Ui, which: Viewer, i: &Info, r: Rect) {
    let mut act = None;
    let source = which == Viewer::Source;
    // The clock at the left, the marks at the right, the buttons in the middle of the picture.
    let y = r.center().y;
    clock(app, ui, which, i, Rect::from_min_size(pos2(r.left(), y - 7.0), vec2(94.0, 20.0)));
    let right = if source { 5.0 } else { 2.0 } * 28.0;
    if r.width() > 520.0 {
        let end = timecode(i.start + i.frames, i.fps);
        label_at(ui.painter(), pos2(r.left() + 96.0, y), Align2::LEFT_CENTER, &format!("/  {end}"), 11.5, th().dim);
    }
    let mut button = |ui: &mut Ui, icon, on, tip: &str, what: u8| {
        if icon_button(ui, icon, on, tip).clicked() {
            act = Some(what);
        }
    };
    let side = Rect::from_min_max(pos2(r.right() - right, y - 13.0), pos2(r.right(), y + 13.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(side).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        button(ui, Icon::MarkIn, i.marks.0.is_some(), "Mark in (I)", 6);
        button(ui, Icon::MarkOut, i.marks.1.is_some(), "Mark out (O)", 7);
        if source {
            button(ui, Icon::Insert, false, "Insert into the timeline (F9)", 8);
            button(ui, Icon::Overwrite, false, "Overwrite (F10)", 9);
            button(ui, Icon::OnTop, false, "Place on top (F12)", 10);
        }
    });
    let (few, mut play) = (r.width() < 420.0, false);
    let w = if few { 3.0 * 28.0 + 8.0 } else { 6.0 * 28.0 + 8.0 };
    let x = (r.center().x - w / 2.0).clamp(r.left() + 96.0, (r.right() - right - w).max(r.left() + 96.0));
    let mid = Rect::from_min_size(pos2(x, y - 17.0), vec2(w, 34.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(mid).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        if !few {
            button(ui, Icon::First, false, "Go to start (Home)", 0);
            button(ui, Icon::PlayBack, false, "Play backwards (J)", 2);
        }
        button(ui, Icon::Prev, false, "One frame back (←)", 1);
        let (icon, tip) = if i.playing { (Icon::Pause, "Pause (Space)") } else { (Icon::Play, "Play (Space)") };
        let (b, resp) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::click());
        let tip = tr(tip);
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, i.playing, tip));
        ui.painter().circle_filled(b.center(), 16.0, if resp.hovered() { th().bright } else { th().text });
        let sign = Rect::from_center_size(b.center() + vec2(if i.playing { 0.0 } else { 0.8 }, 0.0), vec2(16.0, 16.0));
        draw_icon(ui.painter(), sign, icon, th().back);
        if resp.on_hover_text(tip).clicked() {
            play = true;
        }
        button(ui, Icon::Next, false, "One frame forward (→)", 4);
        if !few {
            button(ui, Icon::Last, false, "Go to end (End)", 5);
        }
    });
    let Some(a) = act.or(play.then_some(3)) else { return };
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
