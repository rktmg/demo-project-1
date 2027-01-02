// SPDX-License-Identifier: GPL-3.0-or-later
//! Power windows: their settings, the handles on the viewer, and the tracker.

use super::color::{edit_node, target, Target};
use super::inspector::number_row;
use super::widgets::*;
use crate::app::*;
use crate::lang::tr;
use crate::theme::*;
use eframe::egui::{self, pos2, vec2, Color32, CursorIcon, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui, Vec2};
use std::sync::Arc;
use yc_core::*;
use yc_render::flow::{Follow, Gray, Tracker};

/// Between the viewer and a clip's own picture, whose places are given in picture heights from
/// its middle.
#[derive(Clone, Copy)]
pub struct Map {
    middle: Pos2,
    /// Viewer pixels per timeline pixel.
    k: f32,
    /// Size of the picture on the timeline.
    full: Vec2,
    zoom: Vec2,
    pos: Vec2,
    anchor: Vec2,
    turn: f32,
    flip: Vec2,
}

impl Map {
    /// For the whole canvas shown in `r`.
    pub fn canvas(app: &App, r: Rect) -> Self {
        let t = app.t();
        let k = r.height() / t.height.max(1) as f32;
        let full = vec2(t.width as f32, t.height as f32);
        Self { middle: r.center(), k, full, zoom: Vec2::splat(1.0), pos: Vec2::ZERO, anchor: Vec2::ZERO, turn: 0.0, flip: Vec2::splat(1.0) }
    }

    /// For a clip at a local frame.
    pub fn clip(app: &App, c: &Clip, local: i64, r: Rect) -> Self {
        use ParamId::*;
        let t = app.t();
        let v = |p| c.params.at(p, local) as f32;
        let mut m = Self::canvas(app, r);
        let own = c.media_id().and_then(|i| app.doc.project().media_item(i)).map(|i| (i.width, i.height));
        let own = own.or_else(|| c.nested_id().and_then(|n| app.doc.project().timeline_by_id(n)).map(|n| (n.width, n.height)));
        if let Some((w, h)) = own {
            let fit = (t.width as f32 / w.max(1) as f32).min(t.height as f32 / h.max(1) as f32);
            m.full = vec2(w as f32, h as f32) * fit;
        }
        m.zoom = vec2(v(ZoomX), v(ZoomY));
        m.pos = vec2(v(PosX), v(PosY));
        m.anchor = vec2(v(AnchorX), v(AnchorY));
        m.turn = v(Rotation).to_radians();
        let sign = |f: bool| if f { -1.0 } else { 1.0 };
        m.flip = vec2(sign(c.flip_h), sign(c.flip_v));
        m
    }

    pub fn aspect(&self) -> f32 {
        self.full.x / self.full.y.max(1.0)
    }

    pub fn to(&self, p: (f32, f32)) -> Pos2 {
        let q = vec2(p.0, p.1) * self.full.y * self.flip - self.anchor;
        let q = vec2(q.x * self.zoom.x, q.y * self.zoom.y);
        let (s, c) = self.turn.sin_cos();
        let q = vec2(q.x * c - q.y * s, q.x * s + q.y * c) + self.anchor + self.pos;
        self.middle + q * self.k
    }

    pub fn from(&self, p: Pos2) -> (f32, f32) {
        let q = (p - self.middle) / self.k - self.pos - self.anchor;
        let (s, c) = self.turn.sin_cos();
        let q = vec2(q.x * c + q.y * s, -q.x * s + q.y * c);
        let q = vec2(q.x / self.zoom.x.max(1e-4), q.y / self.zoom.y.max(1e-4)) + self.anchor;
        (q.x * self.flip.x / self.full.y, q.y * self.flip.y / self.full.y)
    }

    /// Outline of the picture.
    pub fn frame(&self) -> [Pos2; 4] {
        let a = self.aspect() / 2.0;
        [(-a, -0.5), (a, -0.5), (a, 0.5), (-a, 0.5)].map(|p| self.to(p))
    }
}

/// Where a window's own coordinates lie on the picture at a frame.
struct Place<'a> {
    w: &'a Window,
    centre: (f32, f32),
    size: (f32, f32),
    turn: f32,
    frame: i64,
}

impl<'a> Place<'a> {
    fn new(w: &'a Window, frame: i64, aspect: f32) -> Self {
        let v = |i| w.at(i, frame) as f32;
        let half = if w.shape == WindowShape::Path { 1.0 } else { 0.5 };
        Self {
            w,
            centre: ((v(WindowValue::X) - 0.5) * aspect, v(WindowValue::Y) - 0.5),
            size: (v(WindowValue::Width) * half, v(WindowValue::Height) * half),
            turn: v(WindowValue::Angle).to_radians(),
            frame,
        }
    }

    fn to(&self, q: (f32, f32)) -> (f32, f32) {
        let (s, c) = self.turn.sin_cos();
        let (x, y) = (q.0 * self.size.0, q.1 * self.size.1);
        let p = (self.centre.0 + x * c - y * s, self.centre.1 + x * s + y * c);
        self.w.track.as_ref().map_or(p, |t| t.carry(p, self.frame))
    }

    /// Back, before the size is taken out: distances along the window's axes.
    fn along(&self, p: (f32, f32)) -> (f32, f32) {
        let p = self.w.track.as_ref().map_or(p, |t| t.uncarry(p, self.frame));
        let (s, c) = self.turn.sin_cos();
        let (x, y) = (p.0 - self.centre.0, p.1 - self.centre.1);
        (x * c + y * s, -x * s + y * c)
    }

    fn from(&self, p: (f32, f32)) -> (f32, f32) {
        let q = self.along(p);
        (q.0 / self.size.0.max(1e-4), q.1 / self.size.1.max(1e-4))
    }
}

fn window_mut<'a>(n: &'a mut GradeNode, i: usize) -> Option<&'a mut Window> {
    n.windows.get_mut(i)
}

pub fn add_window(app: &mut App, shape: WindowShape) {
    let Some(t) = target(app) else { return };
    let count = t.grade().nodes.get(app.color.node).map_or(0, |n| n.windows.len());
    edit_node(app, &t, "Add Window", false, |n| _ = n.new_window(shape));
    app.color.window = count;
}

pub fn panel(app: &mut App, ui: &mut Ui, t: &Target, node: &GradeNode) {
    ui.horizontal(|ui| {
        for (s, icon, tip) in [
            (WindowShape::Ellipse, Icon::Circle, "Add a circle"),
            (WindowShape::Rectangle, Icon::Square, "Add a rectangle"),
            (WindowShape::Gradient, Icon::Gradient, "Add a gradient"),
            (WindowShape::Path, Icon::Pen, "Add a drawn shape"),
        ] {
            if icon_button(ui, icon, false, tip).clicked() {
                add_window(app, s);
            }
        }
    });
    if node.windows.is_empty() {
        ui.label(RichText::new(tr("A window limits the node to a part of the picture. Add one, then shape it in the viewer.")).color(th().dim).small());
        return;
    }
    app.color.window = app.color.window.min(node.windows.len() - 1);
    let mut remove = None;
    for (i, w) in node.windows.iter().enumerate() {
        ui.push_id(w.id, |ui| {
            ui.horizontal(|ui| {
                if sized_icon(ui, Icon::Power, w.enabled, "Switch the window on or off", 18.0).clicked() {
                    edit_node(app, t, "Switch Window", false, |n| n.windows[i].enabled = !n.windows[i].enabled);
                }
                if ui.selectable_label(app.color.window == i, format!("{} {}", i + 1, tr(w.shape.label()))).clicked() {
                    app.color.window = i;
                }
                if ui.selectable_label(w.invert, tr("Invert")).clicked() {
                    edit_node(app, t, "Invert Window", false, |n| n.windows[i].invert = !n.windows[i].invert);
                }
                if i > 0 || w.combine != Combine::Add {
                    for (c, l) in [(Combine::Add, "Add"), (Combine::Subtract, "Subtract"), (Combine::Intersect, "Intersect")] {
                        if ui.selectable_label(w.combine == c, RichText::new(tr(l)).small()).clicked() {
                            edit_node(app, t, "Combine Windows", false, |n| n.windows[i].combine = c);
                        }
                    }
                }
                if w.track.is_some() {
                    let (at, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    draw_icon(ui.painter(), at, Icon::Target, th().good);
                }
                if sized_icon(ui, Icon::Trash, false, "Remove the window", 18.0).clicked() {
                    remove = Some(i);
                }
            });
        });
    }
    if let Some(i) = remove {
        return edit_node(app, t, "Remove Window", false, |n| drop(n.windows.remove(i)));
    }
    ui.separator();
    let i = app.color.window;
    let w = &node.windows[i];
    let local = t.local(app);
    ui.set_max_width(360.0);
    for (k, v) in WindowValue::ALL.iter().enumerate() {
        let skip = match v.0 {
            WindowValue::Round => w.shape != WindowShape::Rectangle,
            WindowValue::Width => w.shape == WindowShape::Gradient,
            WindowValue::Softness => w.shape == WindowShape::Gradient,
            _ => false,
        };
        if skip {
            continue;
        }
        let angle = v.0 == WindowValue::Angle;
        let b = Bounds { min: v.2, max: v.3, default: v.4, step: if angle { 0.5 } else { 0.002 }, unit: if angle { "°" } else { "" } };
        number_row(app, ui, ("win", i, k), v.1, b, &w.values[k], t.span(), &|app, name, live, f| {
            edit_node(app, t, name, live, |n| {
                if let Some(w) = window_mut(n, i) {
                    f(&mut w.values[k], local);
                }
            });
        });
    }
    if w.shape == WindowShape::Path {
        ui.horizontal(|ui| {
            let on = w.path.keys.iter().any(|k| k.0 == local);
            if sized_icon(ui, Icon::Key, on, "Keyframe the shape", 20.0).clicked() {
                edit_node(app, t, "Shape Keyframe", false, |n| n.windows[i].path.toggle_key(local));
            }
            ui.label(RichText::new(tr("Drag points in the viewer. Alt+click on the line adds one, right-click removes it, double-click rounds it.")).color(th().dim).small());
        });
    }
}

pub fn tracker(app: &mut App, ui: &mut Ui, t: &Target, node: &GradeNode) {
    let Some(w) = node.windows.get(app.color.window) else {
        ui.label(RichText::new(tr("Add a window around what should be followed, then track it.")).color(th().dim));
        return;
    };
    let busy = app.jobs.iter().any(|j| j.lane == Lane::Analysis && j.is_running() && j.name.starts_with("Track"));
    ui.horizontal(|ui| {
        ui.add_enabled_ui(!busy && t.clip().is_some(), |ui| {
            if icon_button(ui, Icon::PlayBack, false, "Track backward").clicked() {
                track(app, t, node, -1);
            }
            if icon_button(ui, Icon::Target, false, "Track in both directions").clicked() {
                track(app, t, node, 0);
            }
            if icon_button(ui, Icon::Play, false, "Track forward").clicked() {
                track(app, t, node, 1);
            }
        });
        if busy && ui.button(tr("Stop")).clicked() {
            app.jobs.iter().filter(|j| j.name.starts_with("Track")).for_each(|j| j.cancel.store(true, std::sync::atomic::Ordering::Relaxed));
        }
        ui.checkbox(&mut app.color.zoom, tr("Zoom"));
        ui.checkbox(&mut app.color.rotation, tr("Rotation"));
        if w.track.is_some() && ui.button(tr("Clear Track")).clicked() {
            let i = app.color.window;
            edit_node(app, t, "Clear Track", false, |n| n.windows[i].track = None);
        }
    });
    let size = vec2(ui.available_width().clamp(200.0, 700.0), (ui.available_height() - 20.0).clamp(90.0, 260.0));
    let (r, _) = ui.allocate_exact_size(size, Sense::hover());
    let p = ui.painter().with_clip_rect(r);
    p.rect_filled(r, 3.0, th().field);
    p.hline(r.x_range(), r.center().y, Stroke::new(1.0, th().gray(48)));
    let span = t.span();
    let x = |f: i64| r.left() + r.width() * f as f32 / span.length.max(1) as f32;
    p.vline(x(t.local(app)), r.y_range(), Stroke::new(1.0, th().playhead));
    if let Some(m) = &w.track {
        let most = m.steps.iter().flat_map(|s| [s.x.abs(), s.y.abs()]).fold(0.02, f32::max);
        for (get, c) in [(0, th().danger), (1, th().good), (2, th().selected), (3, th().accent)] {
            let v = |s: &Step| [s.x / most, s.y / most, (s.scale - 1.0) * 2.0, s.angle / 45.0][get];
            let every = (m.steps.len() / r.width().max(1.0) as usize).max(1);
            let pts = m.steps.iter().enumerate().step_by(every).map(|(i, s)| pos2(x(m.first + i as i64), r.center().y - v(s) * r.height() * 0.45)).collect();
            p.add(Shape::line(pts, Stroke::new(1.3, c)));
        }
        let end = m.first + m.steps.len() as i64 - 1;
        ui.label(RichText::new(format!("{} {}–{}   ■ X  ■ Y  ■ {}  ■ {}", tr("Frames"), m.first, end, tr("Zoom"), tr("Rotation"))).color(th().dim).small());
    } else {
        ui.label(RichText::new(tr("The track of the window will show here.")).color(th().dim).small());
    }
}

/// Whether a point, in pixels, belongs to what is followed.
type Area = Arc<dyn Fn(f32, f32) -> bool + Send + Sync>;

/// A track to be made.
pub struct Walk {
    /// Frames there are, and the one it begins at.
    pub length: i64,
    pub start: i64,
    /// 1 onwards, -1 backwards, 0 both ways.
    pub direction: i64,
    pub what: Follow,
    /// An earlier track to go on with.
    pub old: Option<Arc<Motion>>,
    /// Middle of the area without a track, in picture heights from the picture's middle.
    pub centre: (f32, f32),
    /// Makes the area for a picture's size, as it is at the start.
    pub area: Box<dyn FnOnce(usize, usize) -> Area + Send>,
}

/// Follows a part of the picture through its frames. Also tells where it was lost.
pub fn walk(c: &crate::jobs::Control, w: Walk, get: &mut dyn FnMut(i64) -> Result<Gray, String>) -> Result<(Motion, Option<i64>), String> {
    let first = get(w.start)?;
    let (pw, ph) = first.size();
    let px = |q: (f32, f32)| (q.0 * ph as f32 + pw as f32 / 2.0, q.1 * ph as f32 + ph as f32 / 2.0);
    let start = w.start;
    let old = w.old.filter(|m| w.direction != 0 && (m.first..m.first + m.steps.len() as i64).contains(&start));
    let origin = old.as_ref().map_or(w.centre, |m| m.origin);
    let before = old.as_ref().map(|m| m.at(start)).unwrap_or_default();
    let mut motion = match &old {
        Some(m) => (**m).clone(),
        None => Motion { first: start, steps: vec![Step::default()], origin },
    };
    if w.direction > 0 {
        motion.steps.truncate((start - motion.first + 1) as usize);
    } else if w.direction < 0 {
        motion.steps.drain(..(start - motion.first) as usize);
        motion.first = start;
    }
    // The area where it is now, with what the old track did to it.
    let whole = (w.area)(pw, ph);
    let back = old.clone();
    let area: Area = Arc::new(move |x: f32, y: f32| match &back {
        Some(m) => {
            let q = m.uncarry(((x - pw as f32 / 2.0) / ph as f32, (y - ph as f32 / 2.0) / ph as f32), start);
            whole(q.0 * ph as f32 + pw as f32 / 2.0, q.1 * ph as f32 + ph as f32 / 2.0)
        }
        None => whole(x, y),
    });
    let mut first = Some(first);
    let (ahead, behind) = (w.length - 1 - start, start);
    let total = if w.direction == 0 { ahead + behind } else if w.direction > 0 { ahead } else { behind };
    let (mut done, mut lost) = (0, None);
    for dir in [1, -1].into_iter().filter(|d| w.direction == 0 || *d == w.direction) {
        let from = match first.take() {
            Some(f) => f,
            None => get(start)?,
        };
        let a = area.clone();
        let mid = px(old.as_ref().map_or(w.centre, |m| m.carry(w.centre, start)));
        let mut tracker = Tracker::new(from, mid, w.what, 70, Box::new(move |x, y| a(x, y)));
        if tracker.found() < 3 {
            return Err("There is too little detail in the area to follow".into());
        }
        let mut f = start + dir;
        while (0..w.length).contains(&f) && !c.stopped() {
            if tracker.step(get(f)?).is_none() {
                lost = Some(f);
                break;
            }
            let s = tracker.moved_after(before, px(origin));
            if dir > 0 {
                motion.steps.push(s);
            } else {
                motion.steps.insert(0, s);
                motion.first -= 1;
            }
            f += dir;
            done += 1;
            c.progress(done, total.max(1));
        }
    }
    Ok((motion, lost))
}

pub fn say_lost(app: &mut App, lost: Option<i64>) {
    if let Some(f) = lost {
        app.complain(format!("{} {f}. {}", tr("The tracker lost the picture at frame"), tr("Go there, correct the area and track on.")));
    }
}

/// Follows the picture under the chosen window. 0 = both ways.
fn track(app: &mut App, t: &Target, node: &GradeNode, direction: i64) {
    let (Some(clip), Some(w)) = (t.clip().cloned(), node.windows.get(app.color.window).cloned()) else { return };
    let (p, start, what) = (app.doc.project().clone(), t.local(app), Follow { zoom: app.color.zoom, rotation: app.color.rotation });
    let (id, node_id, window_id) = (clip.id, node.id, w.id);
    app.pause_all();
    app.run_job("Track Window", Default::default(), Lane::Analysis, move |c| {
        // The look of the clip must not matter, only its picture.
        let mut plain = (*clip).clone();
        plain.effects.clear();
        plain.grade = Grade::default();
        let mut r = yc_render::Renderer::new(64 << 20, Arc::new(yc_render::Engine::processor()));
        let mut get = |f: i64| r.ungraded(&p, p.timeline(), &plain, f, 540).map(|i| Gray::new(&i)).ok_or("The picture cannot be read".to_string());
        // The middle needs the picture's shape, which its first frame tells.
        let (pw, ph) = get(start)?.size();
        let walked = walk(
            c,
            Walk {
                length: clip.duration,
                start,
                direction,
                what,
                old: w.track.clone(),
                centre: Place::new(&w, start, pw as f32 / ph as f32).centre,
                area: Box::new(move |pw, ph| Arc::from(yc_render::window_area(&w, start, pw, ph))),
            },
            &mut get,
        );
        let (motion, lost) = walked?;
        Ok(Box::new(move |app| {
            app.edit("Track Window", |t| {
                let n = t.clip_mut(id).ok_or(EditError::NoSuchClip)?.grade.nodes.iter_mut().find(|n| n.id == node_id);
                let w = n.and_then(|n| n.windows.iter_mut().find(|w| w.id == window_id)).ok_or(EditError::NoSuchClip)?;
                w.track = Some(Arc::new(motion.clone()));
                Ok(())
            });
            say_lost(app, lost);
        }))
    });
}

/// The windows of the chosen node on the viewer, with handles. Returns true when a handle has
/// the pointer.
pub fn overlay(app: &mut App, ui: &mut Ui, r: Rect) -> bool {
    let Some(t) = target(app) else { return false };
    let local = t.local(app);
    let map = match &t {
        Target::Clip(c) => Map::clip(app, c, local, r),
        Target::Timeline(..) => Map::canvas(app, r),
    };
    let Some(node) = t.grade().nodes.get(app.color.node).cloned() else { return false };
    let p = ui.painter().with_clip_rect(r.expand(40.0));
    let mut busy = false;
    for (i, w) in node.windows.iter().enumerate().filter(|w| w.1.enabled) {
        let on = i == app.color.window;
        let place = Place::new(w, local, map.aspect());
        let color = if on { th().selected } else { Color32::from_white_alpha(120) };
        let line = Stroke::new(if on { 1.6 } else { 1.0 }, color);
        let outline: Vec<(f32, f32)> = match w.shape {
            WindowShape::Ellipse => (0..72).map(|k| (k as f32 / 72.0 * std::f32::consts::TAU).sin_cos()).map(|(s, c)| (c, s)).collect(),
            WindowShape::Rectangle => vec![(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)],
            WindowShape::Gradient => vec![],
            WindowShape::Path => AnimPath::outline(&w.path.at(local), 540.0),
        };
        if !outline.is_empty() {
            p.add(Shape::closed_line(outline.iter().map(|q| map.to(place.to(*q))).collect(), line));
        }
        if !on {
            continue;
        }
        let mut handle = |ui: &mut Ui, app: &mut App, key: usize, at: Pos2, round: bool, cursor: CursorIcon, f: &dyn Fn(&mut Window, (f32, f32), bool)| -> egui::Response {
            let resp = ui.interact(Rect::from_center_size(at, vec2(16.0, 16.0)), ui.scope_id().with(("window", w.id, key)), Sense::click_and_drag());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Window handle {key}")));
            let fill = if resp.hovered() || resp.dragged() { th().bright } else { th().selected };
            if round {
                p.circle(at, 5.0, fill, Stroke::new(1.0, th().line));
            } else {
                p.rect(Rect::from_center_size(at, vec2(8.0, 8.0)), 1.0, fill, Stroke::new(1.0, th().line), egui::StrokeKind::Outside);
            }
            busy |= resp.hovered() || resp.dragged();
            if let (true, Some(m)) = (resp.dragged(), resp.interact_pointer_pos()) {
                let q = map.from(m);
                let shift = ui.input(|i| i.modifiers.shift);
                edit_node(app, &t, "Shape Window", true, |n| {
                    if let Some(w) = window_mut(n, i) {
                        f(w, q, shift);
                    }
                });
            }
            if resp.drag_stopped() {
                app.doc.commit();
            }
            resp.on_hover_cursor(cursor)
        };
        let set = |w: &mut Window, v: WindowValue, x: f32| w.values[v as usize].set_value(local, x as f64);
        // The middle moves it.
        let aspect = map.aspect();
        handle(ui, app, 0, map.to(place.to((0.0, 0.0))), true, CursorIcon::Move, &|w, q, _| {
            let q = w.track.as_ref().map_or(q, |t| t.uncarry(q, local));
            set(w, WindowValue::X, q.0 / aspect + 0.5);
            set(w, WindowValue::Y, q.1 + 0.5);
        });
        match w.shape {
            WindowShape::Ellipse | WindowShape::Rectangle => {
                for (key, dir) in [(1, (1.0, 0.0)), (2, (-1.0, 0.0))] {
                    handle(ui, app, key, map.to(place.to(dir)), false, CursorIcon::ResizeHorizontal, &|w, q, _| {
                        let x = Place::new(w, local, aspect).along(q).0.abs() * 2.0;
                        set(w, WindowValue::Width, x);
                    });
                }
                for (key, dir) in [(3, (0.0, 1.0)), (4, (0.0, -1.0))] {
                    handle(ui, app, key, map.to(place.to(dir)), false, CursorIcon::ResizeVertical, &|w, q, _| {
                        let y = Place::new(w, local, aspect).along(q).1.abs() * 2.0;
                        set(w, WindowValue::Height, y);
                    });
                }
                // A corner sizes both, keeping the form.
                let corner = if w.shape == WindowShape::Ellipse { (std::f32::consts::FRAC_1_SQRT_2, std::f32::consts::FRAC_1_SQRT_2) } else { (1.0, 1.0) };
                handle(ui, app, 5, map.to(place.to(corner)), false, CursorIcon::ResizeNwSe, &|w, q, free| {
                    let now = Place::new(w, local, aspect);
                    let k = now.from(q);
                    let (kx, ky) = ((k.0 / corner.0).abs().max(0.01), (k.1 / corner.1).abs().max(0.01));
                    let (kx, ky) = if free { (kx, ky) } else { (kx.max(ky), kx.max(ky)) };
                    let (a, b) = (w.at(WindowValue::Width, local) as f32, w.at(WindowValue::Height, local) as f32);
                    set(w, WindowValue::Width, a * kx);
                    set(w, WindowValue::Height, b * ky);
                });
                // How soft the edge is, on a line beside the right handle.
                let soft = w.at(WindowValue::Softness, local) as f32;
                let out = (1.0 + soft / 2.0 / place.size.0.max(1e-3), 0.0);
                let inner = if w.shape == WindowShape::Ellipse { 72 } else { 0 };
                if soft > 0.0 && inner > 0 {
                    for grow in [1.0, -1.0] {
                        let k = (1.0 + grow * soft / 2.0 / place.size.0.max(1e-3), 1.0 + grow * soft / 2.0 / place.size.1.max(1e-3));
                        if k.0 > 0.0 && k.1 > 0.0 {
                            let ring = outline.iter().map(|q| map.to(place.to((q.0 * k.0, q.1 * k.1)))).collect();
                            p.add(Shape::closed_line(ring, Stroke::new(1.0, th().selected.gamma_multiply(0.45))));
                        }
                    }
                }
                handle(ui, app, 6, map.to(place.to(out)) + vec2(10.0, 0.0), true, CursorIcon::ResizeHorizontal, &|w, q, _| {
                    let x = Place::new(w, local, aspect).along(q).0 - w.at(WindowValue::Width, local) as f32 / 2.0;
                    set(w, WindowValue::Softness, (x * 2.0).max(0.0));
                });
            }
            WindowShape::Gradient => {
                // A line across, and how far the change reaches on both sides.
                let far = 3.0 / place.size.0.max(1e-3);
                for (y, k) in [(0.0, 1.0), (1.0, 0.4), (-1.0, 0.4)] {
                    p.line_segment([map.to(place.to((-far, y))), map.to(place.to((far, y)))], Stroke::new(1.4, th().selected.gamma_multiply(k)));
                }
                handle(ui, app, 3, map.to(place.to((0.0, 1.0))), false, CursorIcon::ResizeVertical, &|w, q, _| {
                    let y = Place::new(w, local, aspect).along(q).1.abs() * 2.0;
                    set(w, WindowValue::Height, y.max(0.002));
                });
            }
            WindowShape::Path => {}
        }
        // The handle above turns it.
        if w.shape != WindowShape::Path {
            let lift = if w.shape == WindowShape::Gradient { 0.12 } else { 0.07 };
            let up = (0.0, -1.0 - lift / place.size.1.max(1e-3));
            let from = if w.shape == WindowShape::Gradient { (0.25 / place.size.0.max(1e-3), 0.0) } else { up };
            handle(ui, app, 7, map.to(place.to(from)), true, CursorIcon::Alias, &|w, q, snap| {
                let q = w.track.as_ref().map_or(q, |t| t.uncarry(q, local));
                let c = Place::new(w, local, aspect).centre;
                let base = if w.shape == WindowShape::Gradient { 0.0 } else { 90.0 };
                let mut a = (q.1 - c.1).atan2(q.0 - c.0).to_degrees() + base;
                if snap {
                    a = (a / 15.0).round() * 15.0;
                }
                set(w, WindowValue::Angle, if a > 180.0 { a - 360.0 } else { a });
            });
            continue;
        }
        let points = w.path.at(local);
        let mut change: Option<Vec<PathPoint>> = None;
        for (k, q) in points.iter().enumerate() {
            for (which, d) in [(1, q.before), (2, q.after)] {
                if d == (0.0, 0.0) {
                    continue;
                }
                let (a, b) = (map.to(place.to((q.x, q.y))), map.to(place.to((q.x + d.0, q.y + d.1))));
                p.line_segment([a, b], Stroke::new(1.0, th().selected.gamma_multiply(0.6)));
                handle(ui, app, 1000 * which + k, b, true, CursorIcon::Crosshair, &|w, m, free| {
                    let at = Place::new(w, local, aspect).from(m);
                    let mut v = w.path.at(local);
                    let d = (at.0 - v[k].x, at.1 - v[k].y);
                    // The other handle keeps the line smooth unless Shift is held.
                    if which == 1 { v[k].before = d } else { v[k].after = d }
                    if !free {
                        if which == 1 { v[k].after = (-d.0, -d.1) } else { v[k].before = (-d.0, -d.1) }
                    }
                    w.path.set(local, v);
                });
            }
            let resp = handle(ui, app, 10_000 + k, map.to(place.to((q.x, q.y))), false, CursorIcon::Move, &|w, m, _| {
                let at = Place::new(w, local, aspect).from(m);
                let mut v = w.path.at(local);
                (v[k].x, v[k].y) = at;
                w.path.set(local, v);
            });
            if resp.secondary_clicked() && points.len() > 3 {
                let mut v = points.clone();
                v.remove(k);
                change = Some(v);
            }
            if resp.double_clicked() {
                let mut v = points.clone();
                if v[k].is_smooth() {
                    v[k] = PathPoint::corner(v[k].x, v[k].y);
                } else {
                    let (a, b) = (v[(k + v.len() - 1) % v.len()], v[(k + 1) % v.len()]);
                    let d = ((b.x - a.x) / 6.0, (b.y - a.y) / 6.0);
                    (v[k].before, v[k].after) = ((-d.0, -d.1), d);
                }
                change = Some(v);
            }
        }
        // Alt+click on the line puts a point there.
        let click = ui.input(|i| (i.pointer.primary_clicked() && i.modifiers.alt).then(|| i.pointer.interact_pos()).flatten());
        if let Some(m) = click.filter(|m| r.contains(*m)) {
            let mut best: Option<(f32, usize)> = None;
            for k in 0..points.len() {
                let two = [points[k], points[(k + 1) % points.len()]];
                let seg = AnimPath::outline(&two, 200.0);
                let half = &seg[..seg.len().div_ceil(2).max(1)];
                for q in half.iter().chain([&(two[1].x, two[1].y)]) {
                    let d = map.to(place.to(*q)).distance(m);
                    if best.is_none_or(|b| d < b.0) {
                        best = Some((d, k));
                    }
                }
            }
            if let Some((_, k)) = best {
                let q = place.from(map.from(m));
                let mut v = points.clone();
                v.insert(k + 1, PathPoint::corner(q.0, q.1));
                change = Some(v);
            }
        }
        if let Some(v) = change {
            edit_node(app, &t, "Shape Window", false, |n| n.windows[i].path.set(local, v.clone()));
        }
    }
    busy
}

/// Takes the colour under a click as the qualifier's range; Shift widens it, Alt narrows it.
pub fn pick_colour(app: &mut App, r: Rect, at: Pos2, m: egui::Modifiers) {
    let Some(t) = target(app) else { return };
    let (local, node) = (t.local(app), app.color.node);
    let map = match &t {
        Target::Clip(c) => Map::clip(app, c, local, r),
        Target::Timeline(..) => Map::canvas(app, r),
    };
    let q = map.from(at);
    let (p, clip) = (app.doc.project().clone(), t.clip().cloned());
    let shown = app.player.with_shown(|s| s.image.clone());
    app.run_job("Pick Color", Default::default(), Lane::Analysis, move |_| {
        let img = match &clip {
            Some(c) => {
                let mut r = yc_render::Renderer::new(32 << 20, Arc::new(yc_render::Engine::processor()));
                let i = r.ungraded(&p, p.timeline(), c, local, 540).ok_or("The picture cannot be read")?;
                // As the chosen node gets it.
                let mut g = c.grade.clone();
                let first = g.stages().into_iter().find(|s| s.contains(&node)).map_or(0, |s| s[0]);
                g.nodes.truncate(first);
                let mut i = (*i).clone();
                if let Some(x) = yc_render::Program::of(&g, local, i.w, i.h) {
                    x.apply(&mut i);
                }
                i
            }
            None => yc_render::Image::from_picture(&*shown.ok_or("There is no picture")?),
        };
        let (x, y) = (q.0 * img.h as f32 + img.w as f32 / 2.0, (q.1 + 0.5) * img.h as f32);
        let mut sum = [0.0f32; 3];
        for dy in -2..=2 {
            for dx in -2..=2 {
                let v = img.near(x as i64 + dx, y as i64 + dy);
                (0..3).for_each(|c| sum[c] += v[c] / 25.0);
            }
        }
        let (h, s, l) = yc_render::key_parts(sum);
        Ok(Box::new(move |app| {
            let Some(t) = target(app) else { return };
            edit_node(app, &t, "Pick Color", false, |n| {
                let new = Qualifier::around(h, s, l);
                n.qualifier = Some(match n.qualifier.clone().filter(|q| q.enabled && (m.shift || m.alt)) {
                    Some(q) if m.shift => widen(q, h, s, l),
                    Some(q) => narrow(q, h),
                    None => new,
                });
            });
        }))
    });
}

fn widen(mut q: Qualifier, h: f32, s: f32, l: f32) -> Qualifier {
    let d = (h - q.hue + 1.5).rem_euclid(1.0) - 0.5;
    if q.hue_width < 1.0 && d.abs() > q.hue_width / 2.0 {
        // Grows on the side the colour lies on.
        let new = q.hue_width / 2.0 + d.abs() + 0.02;
        q.hue = (q.hue + d.signum() * (new - q.hue_width) / 2.0).rem_euclid(1.0);
        q.hue_width = new.min(1.0);
    }
    q.sat_low = q.sat_low.min(s - 0.05).max(0.0);
    q.sat_high = q.sat_high.max(s + 0.05).min(1.0);
    q.lum_low = q.lum_low.min(l - 0.05).max(0.0);
    q.lum_high = q.lum_high.max(l + 0.05).min(1.0);
    q
}

fn narrow(mut q: Qualifier, h: f32) -> Qualifier {
    let d = (h - q.hue + 1.5).rem_euclid(1.0) - 0.5;
    let half = q.hue_width.min(1.0) / 2.0;
    if d.abs() < half {
        // The side the colour lies on gives way.
        let new = (half + d.abs() - 0.015).max(0.01);
        q.hue = (q.hue - d.signum() * (2.0 * half - new) / 2.0).rem_euclid(1.0);
        q.hue_width = new;
    }
    q
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_grow_and_shrink_towards_a_colour() {
        let q = Qualifier::around(0.3, 0.5, 0.5);
        let w = widen(q.clone(), 0.42, 0.9, 0.1);
        assert_eq!(q.key(0.42, 0.9, 0.1), 0.0);
        assert!(w.key(0.42, 0.9, 0.1) > 0.99 && w.key(0.3, 0.5, 0.5) > 0.99);
        let n = narrow(w, 0.42);
        assert!(n.key(0.42, 0.6, 0.5) < 0.7 && n.key(0.29, 0.5, 0.5) > 0.99, "{n:?}");
    }
}
