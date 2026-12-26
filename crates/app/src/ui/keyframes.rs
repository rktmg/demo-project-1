// SPDX-License-Identifier: GPL-3.0-or-later
//! The keyframe panel: everything of the chosen clips that moves, as rows of keys or as curves
//! with handles.

use super::inspector::settle;
use super::widgets::*;
use crate::app::*;
use crate::lang::tr;
use crate::theme::*;
use eframe::egui::{self, pos2, vec2, Align2, Color32, CursorIcon, FontId, PointerButton, Pos2, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Ui, Vec2};
use std::sync::Arc;
use yc_core::*;

/// A number of a clip.
type Row = (Id, Slot);

#[derive(Clone, Debug)]
enum Drag {
    /// Keys and the numbers they belonged to when the drag began.
    Keys { from: Pos2, before: Vec<(Row, Anim)>, picked: Vec<(Row, i64)>, moved: bool },
    /// A handle of a key: the first or the second one of the segment that begins there.
    Handle { row: Row, frame: i64, second: bool },
    Box(Pos2),
    Seek,
}

#[derive(Default)]
pub struct KeyState {
    pub open: bool,
    /// Curves instead of rows.
    pub curves: bool,
    /// First frame at the left edge, and pixels per frame.
    from: f64,
    scale: f64,
    fitted: Vec<Id>,
    pub picked: Vec<(Row, i64)>,
    /// Rows whose curves show; none means all.
    chosen: Vec<Row>,
    drag: Option<Drag>,
    /// Lowest and highest value of the curves; held while something is dragged.
    range: (f64, f64),
    /// Copied keys, from the first one on.
    copied: Vec<(Row, Key)>,
}

const LIST: f32 = 200.0;
const ROW: f32 = 20.0;
const RULER: f32 = 20.0;
const COLORS: [[u8; 3]; 8] = [[232, 100, 92], [104, 192, 110], [92, 148, 238], [232, 178, 72], [186, 126, 226], [86, 196, 202], [236, 134, 178], [170, 184, 96]];

fn row_color(i: usize) -> Color32 {
    let c = COLORS[i % COLORS.len()];
    Color32::from_rgb(c[0], c[1], c[2])
}

/// The clips whose keys show, with the numbers that move.
fn rows(app: &App) -> Vec<(Arc<Clip>, Vec<Slot>)> {
    let clips: Vec<Arc<Clip>> = match app.page {
        Page::Composite => super::composite::subject(app).into_iter().collect(),
        Page::Color => super::color::clip_of(app).into_iter().collect(),
        _ => app.selected().iter().filter_map(|i| app.t().clip(*i)).cloned().collect(),
    };
    clips
        .into_iter()
        .map(|c| {
            let mut s = c.animated();
            match app.page {
                // Of the chosen nodes, or of all without a choice.
                Page::Composite => s.retain(|s| matches!(s, Slot::Comp(n, _) if app.comp.picked.is_empty() || app.comp.picked.contains(n))),
                Page::Color => s.retain(|s| matches!(s, Slot::Grade(..) | Slot::Window(..))),
                _ => {}
            }
            (c, s)
        })
        .filter(|r| !r.1.is_empty())
        .collect()
}

fn set_rows(app: &mut App, name: &str, live: bool, new: &[(Row, Anim)]) {
    let run = |p: &mut Project| {
        for ((id, slot), a) in new {
            let c = p.timeline_mut().clip_mut(*id).ok_or(EditError::NoSuchClip)?;
            slot.modify(c, |x| *x = a.clone());
        }
        Ok(())
    };
    if live {
        app.doc.begin(name);
        let now = app.doc.project().clone();
        let _ = app.doc.update(|p| {
            *p = (*now).clone();
            run(p)
        });
    } else {
        app.doc.commit();
        app.edit_project(name, run);
    }
}

fn number(app: &App, row: Row) -> Option<Anim> {
    app.t().clip(row.0).and_then(|c| row.1.get(c))
}

/// The numbers the picked keys belong to, each once.
fn touched(app: &App) -> Vec<(Row, Anim)> {
    let mut out: Vec<(Row, Anim)> = Vec::new();
    for (r, _) in &app.keyframes.picked {
        if !out.iter().any(|o| o.0 == *r) {
            out.extend(number(app, *r).map(|a| (*r, a)));
        }
    }
    out
}

pub fn delete(app: &mut App) {
    let picked = std::mem::take(&mut app.keyframes.picked);
    app.keyframes.picked = picked.clone();
    let mut new = touched(app);
    for (r, a) in &mut new {
        let last = a.keys.last().map(|k| k.value);
        a.keys.retain(|k| !picked.contains(&(*r, k.frame)));
        if let (true, Some(v)) = (a.keys.is_empty(), last) {
            a.base = v;
        }
    }
    app.keyframes.picked.clear();
    set_rows(app, "Delete Keyframes", false, &new);
}

fn move_as(app: &mut App, how: Interp) {
    let picked = app.keyframes.picked.clone();
    let mut new = touched(app);
    for (r, a) in &mut new {
        a.keys.iter_mut().filter(|k| picked.contains(&(*r, k.frame))).for_each(|k| k.interp = how);
    }
    set_rows(app, "Keyframe Movement", false, &new);
}

pub fn copy(app: &mut App, cut: bool) {
    let first = app.keyframes.picked.iter().map(|k| k.1).min().unwrap_or(0);
    let keys = |app: &App| -> Vec<(Row, Key)> {
        app.keyframes
            .picked
            .iter()
            .filter_map(|(r, f)| {
                let a = number(app, *r)?;
                let k = a.keys[a.key_at(*f)?];
                Some((*r, Key { frame: k.frame - first, ..k }))
            })
            .collect()
    };
    app.keyframes.copied = keys(app);
    if cut {
        delete(app);
    }
}

/// Puts the copied keys at the playhead, into the numbers they came from.
pub fn paste(app: &mut App) {
    let list = app.keyframes.copied.clone();
    let mut new: Vec<(Row, Anim)> = Vec::new();
    let mut picked = Vec::new();
    for (r, k) in list {
        let Some(c) = app.t().clip(r.0) else { continue };
        let at = (app.playhead() - c.start).clamp(0, c.duration - 1) + k.frame;
        let i = match new.iter().position(|n| n.0 == r) {
            Some(i) => i,
            None => {
                let Some(a) = r.1.get(c) else { continue };
                new.push((r, a));
                new.len() - 1
            }
        };
        let a = &mut new[i].1;
        a.set_key(at, k.value);
        let n = a.key_at(at).unwrap();
        a.keys[n].interp = k.interp;
        picked.push((r, at));
    }
    if !new.is_empty() {
        set_rows(app, "Paste Keyframes", false, &new);
        app.keyframes.picked = picked;
    }
}

/// Moves picked keys: `by` frames, and to other values through `lift`.
fn shifted(before: &[(Row, Anim)], picked: &[(Row, i64)], by: i64, lift: &dyn Fn(f64) -> f64, bounds: &dyn Fn(Row) -> Option<Bounds>) -> Vec<(Row, Anim)> {
    before
        .iter()
        .map(|(r, a)| {
            let mine = |f: i64| picked.contains(&(*r, f));
            let mut b = a.clone();
            let moved: Vec<Key> = a.keys.iter().filter(|k| mine(k.frame)).copied().collect();
            b.keys.retain(|k| !mine(k.frame));
            for mut k in moved {
                k.frame += by;
                k.value = lift(k.value);
                if let Some(x) = bounds(*r) {
                    k.value = k.value.clamp(x.min, x.max);
                }
                // One that lands on another key takes its place.
                b.keys.retain(|x| x.frame != k.frame);
                b.keys.push(k);
            }
            b.keys.sort_by_key(|k| k.frame);
            (*r, b)
        })
        .collect()
}

fn diamond(p: &egui::Painter, at: Pos2, s: f32, fill: Color32, edge: Color32) {
    let pts = vec![at - vec2(s, 0.0), at - vec2(0.0, s), at + vec2(s, 0.0), at + vec2(0.0, s)];
    p.add(Shape::convex_polygon(pts, fill, Stroke::new(1.0, edge)));
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let list = rows(app);
    toolbar(app, ui, &list);
    let area = ui.available_rect_before_wrap();
    if list.is_empty() {
        label_at(ui.painter(), area.center(), Align2::CENTER_CENTER, tr("Nothing moves yet. The diamond beside a value in the inspector sets its first keyframe."), 12.5, th().dim);
        return;
    }
    let all: Vec<Row> = list.iter().flat_map(|(c, s)| s.iter().map(|s| (c.id, *s))).collect();
    app.keyframes.picked.retain(|(r, _)| all.contains(r));
    app.keyframes.chosen.retain(|r| all.contains(r));
    let first = &list[0].0;
    let body = Rect::from_min_max(pos2(area.left() + LIST, area.top()), area.max);
    let ids: Vec<Id> = list.iter().map(|l| l.0.id).collect();
    if app.keyframes.fitted != ids || app.keyframes.scale <= 0.0 {
        app.keyframes.fitted = ids;
        app.keyframes.from = first.start as f64 - 1.0;
        let end = list.iter().map(|l| l.0.end()).max().unwrap_or(1);
        app.keyframes.scale = (body.width() - 16.0) as f64 / (end - first.start + 2).max(1) as f64;
    }
    names(app, ui, &list, Rect::from_min_max(area.min, pos2(body.left() - 1.0, area.max.y)));
    ui.painter().vline(body.left() - 0.5, area.y_range(), Stroke::new(1.0, th().line));
    graph(app, ui, &list, body);
    settle(app, ui);
}

fn toolbar(app: &mut App, ui: &mut Ui, list: &[(Arc<Clip>, Vec<Slot>)]) {
    egui::Frame::new().fill(th().header).inner_margin(egui::Margin::symmetric(6, 1)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.x = 4.0;
            let k = &mut app.keyframes;
            if ui.selectable_label(!k.curves, tr("Keys")).clicked() {
                k.curves = false;
            }
            if ui.selectable_label(k.curves, tr("Curves")).clicked() {
                k.curves = true;
            }
            ui.separator();
            let some = !app.keyframes.picked.is_empty();
            ui.add_enabled_ui(some, |ui| {
                for i in Interp::ALL {
                    let (r, resp) = ui.allocate_exact_size(vec2(24.0, 22.0), Sense::click());
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, some, i.label()));
                    if resp.hovered() {
                        ui.painter().rect_filled(r, 4.0, th().hover);
                    }
                    let c = if some { th().text } else { th().gray(80) };
                    let b = r.shrink(6.0);
                    let pts = if i == Interp::Hold {
                        vec![b.left_bottom(), b.right_bottom(), b.right_top()]
                    } else {
                        (0..=10).map(|n| n as f32 / 10.0).map(|t| pos2(b.left() + t * b.width(), b.bottom() - i.at(t as f64) as f32 * b.height())).collect()
                    };
                    ui.painter().add(Shape::line(pts, Stroke::new(1.5, c)));
                    if resp.on_hover_text(tr(i.label())).clicked() {
                        move_as(app, i);
                    }
                }
                if icon_button(ui, Icon::Trash, false, "Delete the chosen keyframes").clicked() {
                    delete(app);
                }
            });
            // Exact numbers of one key.
            if let [(row, frame)] = app.keyframes.picked.clone()[..] {
                exact(app, ui, row, frame);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_button(ui, Icon::Fit, false, "Show the whole clip").clicked() {
                    app.keyframes.scale = 0.0;
                }
                if icon_button(ui, Icon::Last, false, "Next keyframe").clicked() {
                    step(app, list, true);
                }
                if icon_button(ui, Icon::First, false, "Previous keyframe").clicked() {
                    step(app, list, false);
                }
            });
        });
    });
}

/// Fields for the frame and the value of a key.
fn exact(app: &mut App, ui: &mut Ui, row: Row, frame: i64) {
    let Some(a) = number(app, row) else { return };
    let (Some(i), Some(c)) = (a.key_at(frame), app.t().clip(row.0).cloned()) else { return };
    let b = row.1.bounds(&c);
    let (mut f, mut v) = (frame, a.keys[i].value);
    ui.separator();
    ui.label(RichText::new(tr("Frame")).small().color(th().dim));
    let rf = ui.add_sized([54.0, 18.0], egui::DragValue::new(&mut f)).named("Keyframe frame");
    ui.label(RichText::new(tr("Value")).small().color(th().dim));
    let step = b.map_or(0.01, |b| b.step);
    let rv = ui.add_sized([70.0, 18.0], egui::DragValue::new(&mut v).speed(step).max_decimals(3)).named("Keyframe value");
    if rf.changed() || rv.changed() {
        let live = ui.input(|i| i.pointer.any_down());
        let by = f - frame;
        let new = shifted(&[(row, a)], &[(row, frame)], by, &|_| v, &|r| r.1.bounds(&c));
        set_rows(app, "Move Keyframes", live, &new);
        app.keyframes.picked = vec![(row, f)];
    }
}

/// The playhead to the nearest key on one side.
fn step(app: &mut App, list: &[(Arc<Clip>, Vec<Slot>)], ahead: bool) {
    let now = app.playhead();
    let frames = list.iter().flat_map(|(c, s)| s.iter().filter_map(|s| s.get(c)).flat_map(|a| a.keys.iter().map(|k| k.frame + c.start).collect::<Vec<_>>()));
    let to = if ahead { frames.filter(|f| *f > now).min() } else { frames.filter(|f| *f < now).max() };
    if let Some(f) = to {
        app.viewer = Viewer::Timeline;
        app.go(f);
    }
}

fn names(app: &mut App, ui: &mut Ui, list: &[(Arc<Clip>, Vec<Slot>)], area: Rect) {
    let mut i = 0;
    let mut y = area.top() + RULER;
    let p = ui.painter().with_clip_rect(area);
    for (c, slots) in list {
        for s in slots {
            let r = Rect::from_min_size(pos2(area.left(), y), vec2(area.width(), ROW));
            y += ROW;
            let row = (c.id, *s);
            let color = row_color(i);
            i += 1;
            if !area.intersects(r) {
                continue;
            }
            let resp = ui.interact(r.intersect(area), ui.scope_id().with(("key row", c.id, s)), Sense::click());
            let (group, name) = s.label(c);
            let on = app.keyframes.chosen.contains(&row);
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, format!("{group} {name} keyframes")));
            if on || resp.hovered() {
                p.rect_filled(r, 0.0, if on { th().accent_dark.gamma_multiply(0.7) } else { th().hover });
            }
            p.circle_filled(r.left_center() + vec2(10.0, 0.0), 3.5, color);
            let g = fit_text(&p, &format!("{}  {}", tr(&name), tr(&group)), FontId::proportional(11.5), th().text, r.width() - 24.0);
            p.galley(pos2(r.left() + 20.0, r.center().y - g.size().y / 2.0), g, th().text);
            if resp.clicked() {
                let add = ui.input(|i| i.modifiers.command || i.modifiers.shift);
                let k = &mut app.keyframes;
                if on && (add || k.chosen.len() == 1) {
                    k.chosen.retain(|r| *r != row);
                } else if add {
                    k.chosen.push(row);
                } else {
                    k.chosen = vec![row];
                }
            }
            if resp.double_clicked() {
                // All keys of the row.
                let keys = s.get(c).map(|a| a.keys).unwrap_or_default();
                app.keyframes.picked = keys.iter().map(|k| (row, k.frame)).collect();
            }
        }
    }
}

/// Round steps for a scale, at least `min` pixels apart.
fn round_step(per_unit: f64, min: f64) -> f64 {
    let raw = min / per_unit.max(1e-9);
    let ten = 10f64.powf(raw.log10().floor());
    [1.0, 2.0, 5.0, 10.0].iter().map(|k| k * ten).find(|s| *s >= raw).unwrap_or(raw)
}

fn graph(app: &mut App, ui: &mut Ui, list: &[(Arc<Clip>, Vec<Slot>)], area: Rect) {
    let resp = ui.interact(area, ui.scope_id().with("key graph"), Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, "Keyframe graph"));
    let p = ui.painter().with_clip_rect(area);
    p.rect_filled(area, 0.0, th().back);
    // Wheel: along the time; with Ctrl nearer and farther.
    if let Some(q) = ui.input(|i| i.pointer.hover_pos()).filter(|q| area.contains(*q)) {
        let (d, zoom) = ui.input(|i| (i.smooth_scroll_delta(), i.zoom_delta()));
        let k = &mut app.keyframes;
        if zoom != 1.0 {
            let at = k.from + (q.x - area.left()) as f64 / k.scale;
            k.scale = (k.scale * zoom as f64).clamp(0.02, 80.0);
            k.from = at - (q.x - area.left()) as f64 / k.scale;
        }
        k.from -= (d.x + d.y) as f64 / k.scale;
    }
    let (from, scale, curves) = (app.keyframes.from, app.keyframes.scale, app.keyframes.curves);
    let x = |f: f64| area.left() + ((f - from) * scale) as f32;
    let frame_at = |px: f32| from + (px - area.left()) as f64 / scale;
    let plot = Rect::from_min_max(area.min + vec2(0.0, RULER), area.max);

    // The clips' extents, frames and the ruler.
    for (c, _) in list {
        let r = Rect::from_x_y_ranges(x(c.start as f64)..=x(c.end() as f64), plot.y_range());
        p.rect_filled(r, 0.0, th().gray(if th().light { 236 } else { 24 }));
    }
    let tick = round_step(scale, 60.0).max(1.0);
    let mut f = (from / tick).floor() * tick;
    while x(f) < area.right() {
        p.vline(x(f), plot.y_range(), Stroke::new(1.0, th().gray(if th().light { 214 } else { 36 })));
        let t = time::timecode(app.t().start_timecode + f as i64, app.t().fps);
        p.text(pos2(x(f) + 3.0, area.top() + 4.0), Align2::LEFT_TOP, t.trim_start_matches("00:"), FontId::proportional(9.5), th().dim);
        f += tick;
    }
    p.hline(area.x_range(), area.top() + RULER - 0.5, Stroke::new(1.0, th().line));

    // Which rows show, their colours and numbers.
    let mut shown: Vec<(Row, usize, Anim, i64, f32)> = Vec::new();
    let mut i = 0;
    for (c, slots) in list {
        for s in slots {
            let row = (c.id, *s);
            if let Some(a) = s.get(c) {
                let visible = !curves || app.keyframes.chosen.is_empty() || app.keyframes.chosen.contains(&row);
                if visible {
                    shown.push((row, i, a, c.start, area.top() + RULER + (i as f32 + 0.5) * ROW));
                }
            }
            i += 1;
        }
    }
    if curves && !matches!(app.keyframes.drag, Some(Drag::Keys { .. } | Drag::Handle { .. })) {
        let mut r = (f64::MAX, f64::MIN);
        for (_, _, a, start, _) in &shown {
            for n in 0..=80 {
                let v = a.at_f(from + n as f64 / 80.0 * area.width() as f64 / scale - *start as f64);
                r = (r.0.min(v), r.1.max(v));
            }
            for k in &a.keys {
                r = (r.0.min(k.value), r.1.max(k.value));
            }
        }
        let room = ((r.1 - r.0) * 0.12).max(r.0.abs().max(1e-3) * 1e-3).max(1e-4);
        app.keyframes.range = (r.0 - room, r.1 + room);
    }
    let (low, high) = app.keyframes.range;
    let tall = plot.height() as f64 / (high - low).max(1e-9);
    let y = |v: f64| plot.bottom() - ((v - low) * tall) as f32;
    if curves {
        let step = round_step(tall, 34.0);
        let mut v = (low / step).ceil() * step;
        while v < high {
            p.hline(plot.x_range(), y(v), Stroke::new(1.0, th().gray(if th().light { 222 } else { 32 })));
            let digits = (-step.log10().floor()).clamp(0.0, 4.0) as usize;
            p.text(pos2(plot.left() + 4.0, y(v) - 1.0), Align2::LEFT_BOTTOM, format!("{v:.digits$}"), FontId::proportional(9.5), th().dim);
            v += step;
        }
    } else {
        for n in 0..i {
            p.hline(plot.x_range(), plot.top() + (n as f32 + 1.0) * ROW, Stroke::new(1.0, th().gray(if th().light { 226 } else { 30 })));
        }
    }

    // Lines and keys.
    let mut keys: Vec<(Row, i64, Pos2)> = Vec::new();
    for (row, color, a, start, mid) in &shown {
        let c = row_color(*color);
        if curves {
            let n = (area.width() / 2.0) as usize;
            let pts: Vec<Pos2> = (0..=n)
                .map(|i| area.left() + i as f32 * area.width() / n.max(1) as f32)
                .map(|px| pos2(px, y(a.at_f(frame_at(px) - *start as f64))))
                .collect();
            p.add(Shape::line(pts, Stroke::new(1.6, c)));
        } else if let (Some(f), Some(l)) = (a.keys.first(), a.keys.last()) {
            p.hline(x((f.frame + start) as f64)..=x((l.frame + start) as f64), *mid, Stroke::new(2.0, c.gamma_multiply(0.5)));
        }
        for k in &a.keys {
            let at = pos2(x((k.frame + start) as f64), if curves { y(k.value) } else { *mid });
            keys.push((*row, k.frame, at));
            if area.expand(8.0).contains(at) {
                let on = app.keyframes.picked.contains(&(*row, k.frame));
                diamond(&p, at, if on { 6.0 } else { 5.0 }, if on { th().selected } else { c }, if on { th().bright } else { th().back });
            }
        }
    }

    // The handles of the picked keys.
    let mut handles: Vec<(Row, i64, bool, Pos2)> = Vec::new();
    if curves {
        for (row, _, a, start, _) in &shown {
            for w in a.keys.windows(2) {
                let (k, n) = (w[0], w[1]);
                let on = |f: i64| app.keyframes.picked.contains(&(*row, f));
                let Some(h) = k.interp.handles().filter(|_| on(k.frame) || on(n.frame)) else { continue };
                let (len, change) = ((n.frame - k.frame) as f64, n.value - k.value);
                let place = |a: f64, b: f64| pos2(x((k.frame + start) as f64 + a * len), y(k.value + b * change));
                for (second, end, tip, show) in [(false, place(0.0, 0.0), place(h[0], h[1]), on(k.frame)), (true, place(1.0, 1.0), place(h[2], h[3]), on(n.frame))] {
                    if show {
                        p.line_segment([end, tip], Stroke::new(1.0, th().selected));
                        p.circle(tip, 3.5, th().back, Stroke::new(1.5, th().selected));
                        handles.push((*row, k.frame, second, tip));
                    }
                }
            }
        }
    }
    let head = x(app.playhead() as f64);
    p.vline(head, area.y_range(), Stroke::new(1.2, th().playhead));

    pointer(app, ui, &resp, area, &keys, &handles, &shown, &frame_at, tall);
    menu(app, &resp, &keys);
    if let (Some(Drag::Box(a)), Some(b)) = (&app.keyframes.drag, ui.input(|i| i.pointer.latest_pos())) {
        p.rect(Rect::from_two_pos(*a, b), 0.0, th().accent.gamma_multiply(0.15), Stroke::new(1.0, th().accent), StrokeKind::Inside);
    }
}

type Shown = (Row, usize, Anim, i64, f32);

#[allow(clippy::too_many_arguments)]
fn pointer(app: &mut App, ui: &Ui, resp: &egui::Response, area: Rect, keys: &[(Row, i64, Pos2)], handles: &[(Row, i64, bool, Pos2)], shown: &[Shown], frame_at: &dyn Fn(f32) -> f64, tall: f64) {
    let Some(q) = ui.input(|i| i.pointer.latest_pos()) else { return };
    let near = |p: &Pos2| p.distance(q) < 8.0;
    let key = keys.iter().rev().filter(|k| near(&k.2)).min_by(|a, b| a.2.distance(q).total_cmp(&b.2.distance(q)));
    let handle = handles.iter().find(|h| near(&h.3));
    if resp.hovered() && app.keyframes.drag.is_none() {
        if key.is_some() || handle.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::Grab);
        } else if q.y < area.top() + RULER {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
    }
    let add = ui.input(|i| i.modifiers.command || i.modifiers.shift);
    let pressed = ui.input(|i| i.pointer.primary_pressed()) && resp.contains_pointer();
    if pressed && app.dialog.is_none() {
        app.keyframes.drag = if q.y < area.top() + RULER {
            Some(Drag::Seek)
        } else if let Some((row, frame, second, _)) = handle {
            Some(Drag::Handle { row: *row, frame: *frame, second: *second })
        } else if let Some((row, frame, _)) = key {
            let one = (*row, *frame);
            let on = app.keyframes.picked.contains(&one);
            if add {
                if on { app.keyframes.picked.retain(|k| *k != one) } else { app.keyframes.picked.push(one) }
            } else if !on {
                app.keyframes.picked = vec![one];
            }
            Some(Drag::Keys { from: q, before: touched(app), picked: app.keyframes.picked.clone(), moved: false })
        } else {
            if !add {
                app.keyframes.picked.clear();
            }
            Some(Drag::Box(q))
        };
    }
    if resp.double_clicked() && key.is_none() {
        // A new key where the curve is, or on the row.
        let hit = shown.iter().find(|s| if app.keyframes.curves { true } else { (s.4 - q.y).abs() < ROW / 2.0 });
        if let Some((row, _, a, start, _)) = hit {
            let f = frame_at(q.x).round() as i64 - start;
            let len = app.t().clip(row.0).map_or(0, |c| c.duration);
            if a.key_at(f).is_none() && (0..len).contains(&f) {
                let mut b = a.clone();
                b.insert_key(f);
                set_rows(app, "Keyframe", false, &[(*row, b)]);
                app.keyframes.picked = vec![(*row, f)];
                app.keyframes.drag = None;
            }
        }
        return;
    }
    let over = !ui.input(|i| i.pointer.button_down(PointerButton::Primary));
    let Some(drag) = app.keyframes.drag.clone() else { return };
    match drag {
        Drag::Seek => {
            app.viewer = Viewer::Timeline;
            app.go((frame_at(q.x).floor() as i64).max(0));
        }
        Drag::Box(a) if over => {
            let r = Rect::from_two_pos(a, q);
            for (row, f, _) in keys.iter().filter(|k| r.contains(k.2)) {
                if !app.keyframes.picked.contains(&(*row, *f)) {
                    app.keyframes.picked.push((*row, *f));
                }
            }
        }
        Drag::Box(_) => {}
        Drag::Keys { from, before, picked, moved } => {
            let d: Vec2 = q - from;
            if !moved && d.length() < 4.0 {
                if over {
                    app.keyframes.drag = None;
                }
                return;
            }
            app.keyframes.drag = Some(Drag::Keys { from, before: before.clone(), picked: picked.clone(), moved: true });
            let scale = app.keyframes.scale;
            let mut by = (d.x as f64 / scale).round() as i64;
            // Onto the playhead when it is near.
            let head = app.playhead();
            let snap = picked.iter().filter_map(|(r, f)| app.t().clip(r.0).map(|c| head - c.start - f)).find(|b| ((b - by) as f64 * scale).abs() < 7.0);
            if app.snapping {
                by = snap.unwrap_or(by);
            }
            // With Shift only along one axis.
            let shift = ui.input(|i| i.modifiers.shift);
            let mut lift = if app.keyframes.curves { -d.y as f64 / tall } else { 0.0 };
            if shift {
                if d.x.abs() > d.y.abs() { lift = 0.0 } else { by = 0 }
            }
            let t = app.doc.project().clone();
            let new = shifted(&before, &picked, by, &|v| v + lift, &|r| t.timeline().clip(r.0).and_then(|c| r.1.bounds(c)));
            set_rows(app, "Move Keyframes", true, &new);
            app.keyframes.picked = picked.iter().map(|(r, f)| (*r, f + by)).collect();
        }
        Drag::Handle { row, frame, second } => {
            if let Some((mut a, start)) = number(app, row).zip(app.t().clip(row.0).map(|c| c.start)) {
                if let Some(i) = a.key_at(frame).filter(|i| i + 1 < a.keys.len()) {
                    let (k, n) = (a.keys[i], a.keys[i + 1]);
                    let mut h = k.interp.handles().unwrap_or([1.0 / 3.0, 1.0 / 3.0, 2.0 / 3.0, 2.0 / 3.0]);
                    let (low, _) = app.keyframes.range;
                    let bottom = area.bottom();
                    let value = low + (bottom - q.y) as f64 / tall;
                    let t = ((frame_at(q.x) - (k.frame + start) as f64) / (n.frame - k.frame) as f64).clamp(0.0, 1.0);
                    let change = n.value - k.value;
                    let v = if change.abs() < 1e-9 { if second { 1.0 } else { 0.0 } } else { (value - k.value) / change };
                    let o = if second { 2 } else { 0 };
                    (h[o], h[o + 1]) = (t, v);
                    a.keys[i].interp = Interp::with_handles(h);
                    // The other side of the key goes along unless Alt is held, so it stays smooth.
                    if !ui.input(|i| i.modifiers.alt) {
                        smooth_other(&mut a, i, second, h);
                    }
                    set_rows(app, "Shape Curve", true, &[(row, a)]);
                }
            }
        }
    }
    if over {
        app.keyframes.drag = None;
        app.doc.commit();
    }
}

/// Turns the handle on the other side of a key into line with the one that was moved.
fn smooth_other(a: &mut Anim, i: usize, second: bool, h: [f64; 4]) {
    let (k, n) = (a.keys[i], a.keys[i + 1]);
    let (len, change) = ((n.frame - k.frame) as f64, n.value - k.value);
    // How steep the moved handle is, in value per frame.
    let steep = if second { (1.0 - h[3]) * change / ((1.0 - h[2]) * len).max(1e-6) } else { h[1] * change / (h[0] * len).max(1e-6) };
    let j = if second { i + 1 } else { i.wrapping_sub(1) };
    let (Some(p), Some(q)) = (a.keys.get(j).copied(), a.keys.get(j.wrapping_add(1)).copied()) else { return };
    let Some(mut o) = p.interp.handles() else { return };
    let (len, change) = ((q.frame - p.frame) as f64, q.value - p.value);
    if change.abs() < 1e-9 {
        return;
    }
    if second {
        o[1] = steep * o[0] * len / change;
    } else {
        o[3] = 1.0 - steep * (1.0 - o[2]) * len / change;
    }
    a.keys[j].interp = Interp::with_handles(o);
}

fn menu(app: &mut App, resp: &egui::Response, keys: &[(Row, i64, Pos2)]) {
    if resp.secondary_clicked() {
        if let Some((r, f, _)) = resp.interact_pointer_pos().and_then(|q| keys.iter().find(|k| k.2.distance(q) < 9.0)) {
            if !app.keyframes.picked.contains(&(*r, *f)) {
                app.keyframes.picked = vec![(*r, *f)];
            }
        }
    }
    resp.context_menu(|ui| {
        let some = !app.keyframes.picked.is_empty();
        ui.add_enabled_ui(some, |ui| {
            for i in Interp::ALL {
                if ui.button(tr(i.label())).clicked() {
                    move_as(app, i);
                    ui.close();
                }
            }
            ui.separator();
            if ui.button(tr("Copy")).clicked() {
                copy(app, false);
                ui.close();
            }
        });
        if ui.add_enabled(!app.keyframes.copied.is_empty(), egui::Button::new(tr("Paste at Playhead"))).clicked() {
            paste(app);
            ui.close();
        }
        if ui.add_enabled(some, egui::Button::new(tr("Delete"))).clicked() {
            delete(app);
            ui.close();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_move_over_others_and_stay_in_range() {
        let k = |f: i64, v: f64| Key { frame: f, value: v, interp: Interp::Linear };
        let row = (1, Slot::Param(ParamId::Opacity));
        let a = Anim { base: 0.0, keys: vec![k(0, 10.0), k(10, 20.0), k(20, 30.0)] };
        let top = Bounds { min: 0.0, max: 25.0, default: 0.0, step: 1.0, unit: "" };
        let new = shifted(&[(row, a)], &[(row, 0)], 10, &|v| v + 100.0, &|_| Some(top));
        assert_eq!(new[0].1.keys, [k(10, 25.0), k(20, 30.0)]);
    }

    #[test]
    fn a_key_stays_smooth_while_one_handle_is_pulled() {
        let k = |f: i64, v: f64| Key { frame: f, value: v, interp: Interp::Linear };
        let mut a = Anim { base: 0.0, keys: vec![k(0, 0.0), k(10, 10.0), k(30, 50.0)] };
        // The first handle of the second segment is laid flat, so the first one arrives flat.
        let h = [0.5, 0.0, 2.0 / 3.0, 2.0 / 3.0];
        a.keys[1].interp = Interp::with_handles(h);
        smooth_other(&mut a, 1, false, h);
        let left = a.keys[0].interp.handles().unwrap();
        assert!((left[3] - 1.0).abs() < 1e-3, "{left:?}");
        assert!((round_step(3.0, 60.0) - 20.0).abs() < 1e-9);
    }
}
