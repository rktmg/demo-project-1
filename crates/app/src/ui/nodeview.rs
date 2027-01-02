// SPDX-License-Identifier: GPL-3.0-or-later
//! The viewer of the Compositing page. It shows what one node gives, with handles for the
//! places and shapes of the chosen node, a brush for painting, and a camera of its own to walk
//! around scenes with.

use super::composite::{comp_of, edit_node, local, shown, subject};
use super::widgets::*;
use crate::app::*;
use crate::lang::tr;
use crate::player::EngineCell;
use crate::theme::*;
use eframe::egui::{self, pos2, vec2, Align2, Color32, CursorIcon, FontId, PointerButton, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2};
use parking_lot::{Condvar, Mutex};
use std::sync::Arc;
use yc_core::comp::StrokeKind;
use yc_core::*;
use yc_render::compose::{place_of, Looking};
use yc_render::space::{self, Frame3, Orbit};
use yc_render::{Picture, Renderer};

/// A picture that is wanted.
#[derive(Clone)]
struct Want {
    project: Arc<Project>,
    clip: Arc<Clip>,
    local: i64,
    node: Id,
    h: usize,
    looking: Looking,
}

impl PartialEq for Want {
    fn eq(&self, o: &Self) -> bool {
        // Projects are never changed in place, so the same one has the same content.
        Arc::ptr_eq(&self.project, &o.project) && (self.clip.id, self.local, self.node, self.h, self.looking) == (o.clip.id, o.local, o.node, o.h, o.looking)
    }
}

#[derive(Default)]
struct Inner {
    /// The newest wish, and whether to stop.
    want: Mutex<(Option<Want>, bool)>,
    wake: Condvar,
    done: Mutex<Option<(Want, Option<Arc<Picture>>, u64)>>,
}

/// Makes the viewer's pictures beside the window. Only the newest wish counts.
pub struct Maker {
    inner: Arc<Inner>,
}

impl Maker {
    fn new(engines: Arc<EngineCell>, ctx: egui::Context) -> Self {
        let inner = Arc::new(Inner::default());
        let i = inner.clone();
        std::thread::Builder::new()
            .name("nodes".into())
            .spawn(move || {
                let mut r = Renderer::new(160 << 20, engines.get());
                let mut serial = 0;
                loop {
                    let want = {
                        let mut s = i.want.lock();
                        loop {
                            if s.1 {
                                return;
                            }
                            if let Some(w) = s.0.take() {
                                break w;
                            }
                            i.wake.wait(&mut s);
                        }
                    };
                    let mut clip = (*want.clip).clone();
                    clip.comp = Some(comp_of(&clip));
                    let p = r.node_view(&want.project, want.project.timeline(), &clip, want.local, want.node, want.h, &want.looking);
                    serial += 1;
                    *i.done.lock() = Some((want, p.map(Arc::new), serial));
                    ctx.request_repaint();
                }
            })
            .unwrap();
        Self { inner }
    }

    /// The node, frame and picture that are ready.
    #[cfg(test)]
    pub fn ready(&self) -> Option<(Id, i64, Option<Arc<Picture>>)> {
        self.inner.done.lock().as_ref().map(|d| (d.0.node, d.0.local, d.1.clone()))
    }

    fn ask(&self, w: Want) {
        let known = self.inner.done.lock().as_ref().is_some_and(|d| d.0 == w);
        let mut s = self.inner.want.lock();
        if known {
            s.0 = None;
        } else if s.0.as_ref() != Some(&w) {
            s.0 = Some(w);
            self.inner.wake.notify_all();
        }
    }
}

impl Drop for Maker {
    fn drop(&mut self) {
        self.inner.want.lock().1 = true;
        self.inner.wake.notify_all();
    }
}

/// The node viewer and the timeline's viewer side by side.
pub fn pair(app: &mut App, ui: &mut Ui) {
    let r = ui.available_rect_before_wrap();
    if app.comp.single || r.width() < 560.0 {
        return show(app, ui);
    }
    let mid = r.center().x.round();
    ui.scope_builder(egui::UiBuilder::new().max_rect(Rect::from_min_max(r.min, pos2(mid - 1.0, r.max.y))), |ui| show(app, ui));
    ui.scope_builder(egui::UiBuilder::new().max_rect(Rect::from_min_max(pos2(mid + 1.0, r.min.y), r.max)), |ui| super::viewer::timeline(app, ui));
    ui.painter().vline(mid, r.y_range(), Stroke::new(2.0, th().line));
}

fn show(app: &mut App, ui: &mut Ui) {
    let clip = subject(app);
    let comp = clip.as_ref().map(|c| comp_of(c));
    let node = comp.as_ref().and_then(|c| shown(app, c));
    let n = comp.as_ref().zip(node).and_then(|(c, n)| c.node(n)).cloned();
    head(app, ui, n.as_ref());
    let all = ui.available_rect_before_wrap();
    let area = Rect::from_min_max(all.min, pos2(all.max.x, all.max.y - 30.0)).shrink(6.0);
    let (Some(clip), Some(comp), Some(n)) = (clip, comp, n) else {
        label_at(ui.painter(), all.center(), Align2::CENTER_CENTER, tr("No clip under the playhead"), 13.0, th().dim);
        return;
    };
    if area.width() < 20.0 || area.height() < 20.0 {
        return;
    }
    let frame = local(app, &clip);
    let scene = n.kind.output() == Port::Scene;
    let t = app.t();
    let shape = vec2(t.width as f32, t.height as f32);
    let k = (area.width() / shape.x).min(area.height() / shape.y);
    let h = (shape.y * (k * ui.ctx().pixels_per_point()).min(1.0) / app.proxy as f32).max(16.0) as usize;
    let want = Want { project: app.doc.project().clone(), clip: clip.clone(), local: frame, node: n.id, h, looking: app.comp.looking };
    if app.comp.maker.is_none() {
        app.comp.maker = Some(Maker::new(app.engines.clone(), ui.ctx().clone()));
    }
    let maker = app.comp.maker.as_ref().unwrap();
    // While the window is being resized the old size stays, stretched.
    maker.ask(want);
    let got = maker.inner.done.lock().clone();
    let shape = got.as_ref().and_then(|g| g.1.as_ref()).filter(|_| !scene).map_or(shape, |p| vec2(p.w as f32, p.h as f32));
    let k = (area.width() / shape.x).min(area.height() / shape.y);
    let r = Rect::from_center_size(area.center(), shape * k);
    ui.painter().rect_filled(r, 0.0, Color32::BLACK);
    if let Some((_, Some(p), serial)) = &got {
        let id = texture(app, "node view", *serial, [p.w, p.h], || p.data.clone());
        ui.painter().image(id, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    }
    let resp = ui.interact(r, ui.scope_id().with("node picture"), Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, "Node viewer"));
    if resp.contains_pointer() && ui.input(|i| i.pointer.any_pressed()) {
        app.viewer = Viewer::Timeline;
    }
    let chosen = match app.comp.picked.as_slice() {
        [one] => comp.node(*one).cloned(),
        _ => None,
    };
    if app.player.is_playing() {
        // Nothing to take hold of while it moves.
    } else if scene {
        walk_around(app, ui, r, &resp);
        gizmo(app, ui, r, &comp, n.id, chosen.as_ref(), frame);
    } else if let Some(c) = &chosen {
        if c.kind == NodeKind::Paint {
            brush(app, ui, r, c.id, frame, &resp);
        } else {
            handles(app, ui, r, c, frame);
        }
    }
    let bar = Rect::from_min_max(pos2(all.min.x + 10.0, all.max.y - 24.0), pos2(all.max.x - 70.0, all.max.y - 6.0));
    scrub(app, ui, bar, &clip, chosen.as_ref(), frame);
}

fn head(app: &mut App, ui: &mut Ui, n: Option<&CompNode>) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::BAR), Sense::hover());
    ui.painter().rect_filled(r, 0.0, th().header);
    let title = n.map_or(tr("Nodes").to_string(), |n| if n.kind == NodeKind::MediaOut { tr("Result").into() } else { tr(&n.name).into() });
    label_at(ui.painter(), r.center(), Align2::CENTER_CENTER, &title, 13.0, th().bright);
    ui.scope_builder(egui::UiBuilder::new().max_rect(r.shrink2(vec2(6.0, 3.0))), |ui| {
        ui.horizontal(|ui| {
            let held = app.comp.shown.is_some();
            if sized_icon(ui, if held { Icon::Lock } else { Icon::Unlock }, held, "Keep this node in the viewer (1)", 22.0).clicked() {
                app.comp.shown = if held { None } else { n.map(|n| n.id) };
            }
            let scene = n.is_some_and(|n| n.kind.output() == Port::Scene);
            if scene {
                if sized_icon(ui, Icon::Reset, false, "Reset the view (double-click)", 22.0).clicked() {
                    app.comp.looking.orbit = Orbit::default();
                }
            } else if sized_icon(ui, Icon::Drop, app.comp.looking.alpha, "Show the alpha", 22.0).clicked() {
                app.comp.looking.alpha = !app.comp.looking.alpha;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if sized_icon(ui, Icon::Full, app.comp.single, "One viewer or two", 22.0).clicked() {
                    app.comp.single = !app.comp.single;
                }
            });
        });
    });
}

/// The clip's own time, with the keyframes of the chosen node.
fn scrub(app: &mut App, ui: &mut Ui, r: Rect, clip: &Clip, n: Option<&CompNode>, frame: i64) {
    let resp = ui.interact(r, ui.scope_id().with("node scrub"), Sense::click_and_drag());
    let p = ui.painter();
    let x = |f: i64| r.left() + r.width() * (f as f32 / (clip.duration - 1).max(1) as f32).clamp(0.0, 1.0);
    p.hline(r.x_range(), r.center().y, Stroke::new(3.0, th().gray(52)));
    if let Some(n) = n {
        let keys = n.values.iter().flat_map(|v| v.keys.iter().map(|k| k.frame)).chain(n.path.iter().flat_map(|p| p.keys.iter().map(|k| k.0)));
        for f in keys.filter(|f| (0..clip.duration).contains(f)) {
            let c = pos2(x(f), r.center().y);
            p.add(Shape::convex_polygon(vec![c - vec2(4.0, 0.0), c - vec2(0.0, 4.0), c + vec2(4.0, 0.0), c + vec2(0.0, 4.0)], th().selected, Stroke::NONE));
        }
    }
    p.vline(x(frame), r.y_range(), Stroke::new(1.5, th().playhead));
    p.circle_filled(pos2(x(frame), r.center().y), 5.0, th().playhead);
    label_at(p, pos2(r.right() + 62.0, r.center().y), Align2::RIGHT_CENTER, &format!("{frame} / {}", clip.duration - 1), 10.5, th().dim);
    if resp.is_pointer_button_down_on() || resp.clicked() {
        if let Some(q) = resp.interact_pointer_pos() {
            let f = ((q.x - r.left()) / r.width() * (clip.duration - 1).max(0) as f32).round() as i64;
            app.go(clip.start + f.clamp(0, clip.duration - 1));
        }
    }
}

// ---- handles on the picture ---------------------------------------------------------------

/// Something to take hold of. Returns where the pointer is while it is dragged.
fn grip(ui: &mut Ui, key: usize, at: Pos2, round: bool, cursor: CursorIcon) -> (Option<Pos2>, Response) {
    let resp = ui.interact(Rect::from_center_size(at, vec2(15.0, 15.0)), ui.scope_id().with(("grip", key)), Sense::click_and_drag()).on_hover_cursor(cursor);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Node handle {key}")));
    let hot = resp.hovered() || resp.dragged();
    let c = if hot { th().bright } else { th().selected };
    let p = ui.painter();
    if round {
        p.circle(at, 4.5, Color32::from_black_alpha(120), Stroke::new(1.6, c));
    } else {
        p.rect(Rect::from_center_size(at, vec2(8.0, 8.0)), 1.0, Color32::from_black_alpha(120), Stroke::new(1.6, c), egui::StrokeKind::Middle);
    }
    // Where it was taken, so it does not jump to the pointer.
    let off = resp.id.with("off");
    if resp.drag_started() {
        let press = ui.input(|i| i.pointer.press_origin()).unwrap_or(at);
        ui.data_mut(|d| d.insert_temp(off, at - press));
    }
    let to = resp.dragged_by(PointerButton::Primary).then(|| resp.interact_pointer_pos()).flatten();
    (to.map(|q| q + ui.data(|d| d.get_temp::<Vec2>(off)).unwrap_or_default()), resp)
}

fn put(n: &mut CompNode, frame: i64, i: usize, v: f64) {
    let p = &n.kind.params()[i];
    let v = v.clamp(p.min, p.max);
    if let Some(a) = n.values.get_mut(i) {
        a.set_value(frame, v);
    }
}

fn put_by(n: &mut CompNode, frame: i64, label: &str, v: f64) {
    if let Some(i) = n.index_of(label) {
        put(n, frame, i, v);
    }
}

fn turned(v: Vec2, (s, c): (f32, f32)) -> Vec2 {
    vec2(v.x * c - v.y * s, v.x * s + v.y * c)
}

fn handles(app: &mut App, ui: &mut Ui, r: Rect, n: &CompNode, frame: i64) {
    let p = ui.painter().with_clip_rect(r.expand(60.0));
    let line = Stroke::new(1.4, th().selected);
    let v = |l: &str| n.get(l, frame) as f32;
    let mut change: Vec<(String, f64)> = Vec::new();
    let mut set = |l: &str, v: f32| change.push((l.into(), v as f64));
    match n.kind {
        NodeKind::Merge | NodeKind::Transform => {
            let i = n.index_of("Center").unwrap();
            let centre = r.min + vec2(n.at(i, frame) as f32 * r.width(), n.at(i + 1, frame) as f32 * r.height());
            let pivot = n.index_of("Pivot").map_or(Vec2::ZERO, |i| vec2((n.at(i, frame) as f32 - 0.5) * r.width(), (n.at(i + 1, frame) as f32 - 0.5) * r.height()));
            let about = centre + pivot;
            let size = v("Size");
            let zoom = vec2(size * if n.kind == NodeKind::Transform { v("Aspect") } else { 1.0 }, size);
            let turn = v("Angle").to_radians().sin_cos();
            let at = |x: f32, y: f32| {
                let q = vec2(x * r.width() / 2.0, y * r.height() / 2.0) - pivot;
                about + turned(vec2(q.x * zoom.x, q.y * zoom.y), turn)
            };
            let corners = [at(-1.0, -1.0), at(1.0, -1.0), at(1.0, 1.0), at(-1.0, 1.0)];
            p.add(Shape::closed_line(corners.to_vec(), line));
            for (k, (x, y)) in [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].into_iter().enumerate() {
                let q = vec2(x * r.width() / 2.0, y * r.height() / 2.0) - pivot;
                let full = vec2(q.x * zoom.x / size.max(1e-4), q.y).length();
                if let (Some(m), _) = grip(ui, k, corners[k], false, CursorIcon::ResizeNwSe) {
                    if full > 1.0 {
                        set("Size", (m - about).length() / full);
                    }
                }
            }
            let up = (at(0.0, -1.0) - at(0.0, 1.0)).normalized();
            let top = at(0.0, -1.0) + up * 26.0;
            p.line_segment([at(0.0, -1.0), top], line);
            if let (Some(m), _) = grip(ui, 4, top, true, CursorIcon::Alias) {
                let mut a = (m - about).angle().to_degrees() + 90.0;
                if ui.input(|i| i.modifiers.shift) {
                    a = (a / 15.0).round() * 15.0;
                }
                set("Angle", if a > 180.0 { a - 360.0 } else { a });
            }
        }
        NodeKind::Ellipse | NodeKind::Rectangle => {
            let centre = r.min + vec2(v("Center") * r.width(), n.at(1, frame) as f32 * r.height());
            let half = vec2(v("Width"), v("Height")) * r.height() / 2.0;
            let turn = v("Angle").to_radians().sin_cos();
            let at = |x: f32, y: f32| centre + turned(vec2(x, y), turn);
            let ring = |grow: f32| -> Vec<Pos2> {
                let h = (half + Vec2::splat(grow)).max(Vec2::ZERO);
                if n.kind == NodeKind::Ellipse {
                    (0..72).map(|i| (i as f32 / 72.0 * std::f32::consts::TAU).sin_cos()).map(|(s, c)| at(c * h.x, s * h.y)).collect()
                } else {
                    [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y)| at(x * h.x, y * h.y)).to_vec()
                }
            };
            p.add(Shape::closed_line(ring(0.0), line));
            let soft = v("Soft Edge") * r.height();
            if soft > 1.0 {
                for g in [soft / 2.0, -soft / 2.0] {
                    p.add(Shape::closed_line(ring(g), Stroke::new(1.0, th().selected.gamma_multiply(0.45))));
                }
            }
            let along = |m: Pos2| turned(m - centre, (-turn.0, turn.1));
            let to_size = 2.0 / r.height();
            if let (Some(m), _) = grip(ui, 0, at(half.x, 0.0), false, CursorIcon::ResizeHorizontal) {
                set("Width", along(m).x.abs() * to_size);
            }
            if let (Some(m), _) = grip(ui, 1, at(0.0, half.y), false, CursorIcon::ResizeVertical) {
                set("Height", along(m).y.abs() * to_size);
            }
            if let (Some(m), _) = grip(ui, 2, at(half.x, half.y) + vec2(4.0, 4.0), false, CursorIcon::ResizeNwSe) {
                let q = along(m - vec2(4.0, 4.0));
                let k = (q.length() / half.length().max(1.0)).max(0.01);
                set("Width", v("Width") * k);
                set("Height", v("Height") * k);
            }
            if let (Some(m), _) = grip(ui, 3, at(half.x + soft / 2.0 + 13.0, 0.0), true, CursorIcon::ResizeHorizontal) {
                set("Soft Edge", ((along(m).x - half.x - 13.0) * 2.0 / r.height()).max(0.0));
            }
            let top = at(0.0, -half.y - 24.0);
            p.line_segment([at(0.0, -half.y), top], line);
            if let (Some(m), _) = grip(ui, 4, top, true, CursorIcon::Alias) {
                let mut a = (m - centre).angle().to_degrees() + 90.0;
                if ui.input(|i| i.modifiers.shift) {
                    a = (a / 15.0).round() * 15.0;
                }
                set("Angle", if a > 180.0 { a - 360.0 } else { a });
            }
        }
        NodeKind::MatchMove => {
            // The box around what is followed, where the track has taken it.
            let i = n.index_of("Pattern").unwrap();
            let q = ((n.at(i, frame) as f32 - 0.5) * r.width() / r.height(), n.at(i + 1, frame) as f32 - 0.5);
            let half = v("Pattern Size") / 2.0;
            let carry = |q: (f32, f32)| n.track.as_ref().map_or(q, |t| t.carry(q, frame));
            let to = |q: (f32, f32)| r.center() + vec2(q.0, q.1) * r.height();
            let pts = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)].map(|(x, y)| to(carry((q.0 + x * half, q.1 + y * half))));
            p.add(Shape::closed_line(pts.to_vec(), line));
            if let (Some(m), _) = grip(ui, 0, pts[2], false, CursorIcon::ResizeNwSe) {
                let d = (m - to(carry(q))).abs();
                set("Pattern Size", d.x.max(d.y) * 2.0 / r.height());
            }
            if let Some(t) = &n.track {
                let path: Vec<Pos2> = (0..t.steps.len() as i64).map(|k| to(t.carry(q, t.first + k))).collect();
                p.add(Shape::line(path, Stroke::new(1.0, th().selected.gamma_multiply(0.6))));
            }
        }
        NodeKind::Polygon => polygon(app, ui, r, n, frame),
        _ => {}
    }
    if !change.is_empty() {
        edit_node(app, n.id, "Shape Node", true, |n| change.iter().for_each(|(l, v)| put_by(n, frame, l, *v)));
        return;
    }
    // Every place among the values.
    let points: Vec<usize> = (0..n.kind.params().len()).filter(|i| n.kind.params()[*i].control == Control::Point).collect();
    for (k, i) in points.iter().enumerate() {
        let q = (n.at(*i, frame) as f32, n.at(i + 1, frame) as f32);
        let at = r.min + vec2(q.0 * r.width(), q.1 * r.height());
        for d in [vec2(9.0, 0.0), vec2(0.0, 9.0)] {
            p.line_segment([at - d, at + d], Stroke::new(1.0, th().selected));
        }
        let (to, resp) = grip(ui, 100 + k, at, true, CursorIcon::Move);
        if points.len() > 1 && resp.hovered() {
            label_at(&p, at + vec2(12.0, -12.0), Align2::LEFT_CENTER, tr(n.kind.params()[*i].label), 11.0, th().bright);
        }
        if let Some(m) = to {
            let v = (m - r.min) / r.size();
            let i = *i;
            edit_node(app, n.id, "Move Point", true, |n| {
                put(n, frame, i, v.x as f64);
                put(n, frame, i + 1, v.y as f64);
            });
        }
    }
}

/// The points of a drawn mask.
fn polygon(app: &mut App, ui: &mut Ui, r: Rect, n: &CompNode, frame: i64) {
    let Some(path) = &n.path else { return };
    let v = |l: &str| n.get(l, frame) as f32;
    let centre = r.min + vec2(v("Center") * r.width(), n.at(1, frame) as f32 * r.height());
    let k = v("Size").max(1e-3) * r.height();
    let turn = v("Angle").to_radians().sin_cos();
    let to = |x: f32, y: f32| centre + turned(vec2(x, y) * k, turn);
    let from = |m: Pos2| {
        let q = turned(m - centre, (-turn.0, turn.1)) / k;
        (q.x, q.y)
    };
    let points = path.at(frame);
    let p = ui.painter().with_clip_rect(r.expand(60.0));
    let line: Vec<Pos2> = AnimPath::outline(&points, r.height()).into_iter().map(|q| to(q.0, q.1)).collect();
    p.add(Shape::closed_line(line, Stroke::new(1.5, th().selected)));
    let mut new: Option<(Vec<PathPoint>, bool)> = None;
    let free = ui.input(|i| i.modifiers.shift);
    for (i, q) in points.iter().enumerate() {
        for (which, d) in [(1, q.before), (2, q.after)] {
            if d == (0.0, 0.0) {
                continue;
            }
            let (a, b) = (to(q.x, q.y), to(q.x + d.0, q.y + d.1));
            p.line_segment([a, b], Stroke::new(1.0, th().selected.gamma_multiply(0.6)));
            if let (Some(m), _) = grip(ui, 1000 * which + i, b, true, CursorIcon::Crosshair) {
                let at = from(m);
                let mut v = points.clone();
                let d = (at.0 - q.x, at.1 - q.y);
                // The other handle keeps the line smooth unless Shift is held.
                if which == 1 { v[i].before = d } else { v[i].after = d }
                if !free {
                    if which == 1 { v[i].after = (-d.0, -d.1) } else { v[i].before = (-d.0, -d.1) }
                }
                new = Some((v, true));
            }
        }
        let (m, resp) = grip(ui, 10_000 + i, to(q.x, q.y), false, CursorIcon::Move);
        if let Some(m) = m {
            let mut v = points.clone();
            (v[i].x, v[i].y) = from(m);
            new = Some((v, true));
        }
        if resp.secondary_clicked() && points.len() > 3 {
            let mut v = points.clone();
            v.remove(i);
            new = Some((v, false));
        }
        if resp.double_clicked() {
            let mut v = points.clone();
            v[i] = if q.is_smooth() {
                PathPoint::corner(q.x, q.y)
            } else {
                let (a, b) = (points[(i + points.len() - 1) % points.len()], points[(i + 1) % points.len()]);
                let d = ((b.x - a.x) / 6.0, (b.y - a.y) / 6.0);
                PathPoint { before: (-d.0, -d.1), after: d, ..*q }
            };
            new = Some((v, false));
        }
    }
    let click = ui.input(|i| (i.pointer.primary_clicked() && i.modifiers.alt).then(|| i.pointer.interact_pos()).flatten());
    if let Some(m) = click.filter(|m| r.contains(*m)) {
        let mut best = (f32::MAX, 0);
        for i in 0..points.len() {
            let two = [points[i], points[(i + 1) % points.len()]];
            let seg = AnimPath::outline(&two, 200.0);
            let half = &seg[..seg.len().div_ceil(2).max(1)];
            for q in half.iter().chain([&(two[1].x, two[1].y)]) {
                let d = to(q.0, q.1).distance(m);
                if d < best.0 {
                    best = (d, i);
                }
            }
        }
        let q = from(m);
        let mut v = points.clone();
        v.insert(best.1 + 1, PathPoint::corner(q.0, q.1));
        new = Some((v, false));
    }
    if let Some((v, live)) = new {
        edit_node(app, n.id, "Shape Mask", live, |n| {
            if let Some(p) = &mut n.path {
                p.set(frame, v.clone());
            }
        });
    }
}

// ---- painting -----------------------------------------------------------------------------

fn brush(app: &mut App, ui: &mut Ui, r: Rect, node: Id, frame: i64, resp: &Response) {
    let b = app.comp.brush;
    let from = |q: Pos2| ((q.x - r.center().x) / r.height(), (q.y - r.center().y) / r.height());
    let to = |q: (f32, f32)| r.center() + vec2(q.0, q.1) * r.height();
    let p = ui.painter().with_clip_rect(r);
    let alt = ui.input(|i| i.modifiers.alt);
    if let Some(q) = resp.hover_pos().or(resp.interact_pointer_pos()) {
        ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
        p.circle_stroke(q, b.size * r.height() / 2.0, Stroke::new(1.0, Color32::from_white_alpha(200)));
        p.circle_stroke(q, b.size * r.height() / 2.0 + 1.0, Stroke::new(1.0, Color32::from_black_alpha(140)));
        if alt && b.kind == StrokeKind::Clone && resp.clicked() {
            app.comp.brush.source = Some(from(q));
            return;
        }
    }
    if let (StrokeKind::Clone, Some(s)) = (b.kind, b.source) {
        let c = to(s);
        for d in [vec2(7.0, 0.0), vec2(0.0, 7.0)] {
            p.line_segment([c - d, c + d], Stroke::new(1.5, th().selected));
        }
    }
    if (resp.dragged_by(PointerButton::Primary) || resp.clicked()) && !alt {
        if b.kind == StrokeKind::Clone && b.source.is_none() {
            if resp.drag_started() || resp.clicked() {
                app.complain(tr("Alt+click first to say where the picture is taken from"));
            }
            return;
        }
        if let Some(q) = resp.interact_pointer_pos().map(from) {
            let far = app.comp.stroke.last().is_none_or(|l| (l.0 - q.0).hypot(l.1 - q.1) > (b.size * 0.08).max(0.001));
            if far {
                app.comp.stroke.push(q);
            }
        }
    }
    if !app.comp.stroke.is_empty() {
        let pts: Vec<Pos2> = app.comp.stroke.iter().map(|q| to(*q)).collect();
        let c = match b.kind {
            StrokeKind::Paint => Color32::from(egui::Rgba::from_rgba_unmultiplied(b.color[0], b.color[1], b.color[2], b.color[3])),
            _ => Color32::from_white_alpha(90),
        };
        p.add(Shape::line(pts, Stroke::new(b.size * r.height(), c)));
        if !ui.input(|i| i.pointer.any_down()) {
            let points = std::mem::take(&mut app.comp.stroke);
            let offset = b.source.filter(|_| b.kind == StrokeKind::Clone).map_or((0.0, 0.0), |s| (s.0 - points[0].0, s.1 - points[0].1));
            let stroke = comp::Stroke { points, size: b.size, soft: b.soft, color: b.color, kind: b.kind, offset, frames: b.one_frame.then_some((frame, frame)) };
            edit_node(app, node, "Paint", false, |n| n.strokes.push(stroke.clone()));
        }
    }
}

// ---- scenes -------------------------------------------------------------------------------

/// Left drags turn the view, the other buttons move it, the wheel goes nearer.
fn walk_around(app: &mut App, ui: &mut Ui, r: Rect, resp: &Response) {
    let o = &mut app.comp.looking.orbit;
    let d = resp.drag_delta();
    if resp.dragged_by(PointerButton::Primary) && !ui.input(|i| i.modifiers.shift) {
        o.yaw -= d.x * 0.35;
        o.pitch = (o.pitch + d.y * 0.35).clamp(-89.0, 89.0);
    } else if resp.dragged() {
        let f = o.camera();
        let k = 2.0 * o.distance * (Orbit::ANGLE.to_radians() / 2.0).tan() / r.height();
        for i in 0..3 {
            o.target[i] += (-d.x * f.axes[0][i] + d.y * f.axes[1][i]) * k;
        }
    }
    if resp.double_clicked() {
        *o = Orbit::default();
    }
    if resp.contains_pointer() {
        let (s, z) = ui.input(|i| (i.smooth_scroll_delta().y, i.zoom_delta()));
        o.distance = (o.distance * (-s / 300.0).exp() / z).clamp(0.1, 400.0);
    }
}

/// The frame around a node in a scene, from the Merge 3D nodes on its way to the shown one.
fn around(c: &Comp, id: Id, view: Id, frame: i64) -> Option<Frame3> {
    if id == view {
        return Some(Frame3::default());
    }
    c.users(id).into_iter().find_map(|(u, _)| {
        let n = c.node(u).filter(|n| n.kind.output() == Port::Scene)?;
        let outer = around(c, u, view, frame)?;
        Some(if n.kind == NodeKind::Merge3D { place_of(n, frame).within(&outer) } else { outer })
    })
}

/// Marks for cameras and lights, and arrows to move the chosen thing along the axes.
fn gizmo(app: &mut App, ui: &mut Ui, r: Rect, c: &Comp, view: Id, chosen: Option<&CompNode>, frame: i64) {
    let eye = app.comp.looking.orbit.camera();
    let on = |p: space::V3| space::project(&eye, Orbit::ANGLE, (r.width(), r.height()), p).map(|q| r.min + vec2(q.0, q.1));
    let p = ui.painter().with_clip_rect(r);
    for n in c.nodes.iter().filter(|n| matches!(n.kind, NodeKind::Camera3D | NodeKind::PointLight)) {
        let Some(f) = around(c, n.id, view, frame) else { continue };
        let own = place_of(n, frame).within(&f);
        let Some(at) = on(own.at) else { continue };
        let color = if n.enabled { super::composite::group_color(n.kind) } else { th().dim };
        if n.kind == NodeKind::Camera3D {
            // The pyramid of what it sees.
            let far = 0.45;
            let y = far * (n.get("Angle of View", frame) as f32 / 2.0).to_radians().tan();
            let x = y * r.width() / r.height();
            let q: Vec<Pos2> = [(-x, y), (x, y), (x, -y), (-x, -y)].iter().filter_map(|(x, y)| on(own.point([*x, *y, -far]))).collect();
            if q.len() == 4 {
                p.add(Shape::closed_line(q.clone(), Stroke::new(1.3, color)));
                for q in &q {
                    p.line_segment([at, *q], Stroke::new(1.0, color));
                }
            }
        } else {
            p.circle_stroke(at, 5.0, Stroke::new(1.5, color));
            for i in 0..8 {
                let (s, k) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
                p.line_segment([at + vec2(k, s) * 7.0, at + vec2(k, s) * 11.0], Stroke::new(1.2, color));
            }
        }
        p.text(at + vec2(12.0, 10.0), Align2::LEFT_CENTER, tr(&n.name), FontId::proportional(10.0), color);
    }
    let Some(n) = chosen.filter(|n| n.kind.output() == Port::Scene && n.index_of("X").is_some()) else { return };
    let Some(f) = around(c, n.id, view, frame) else { return };
    let at = [n.get("X", frame) as f32, n.get("Y", frame) as f32, n.get("Z", frame) as f32];
    let world = f.point(at);
    let Some(o) = on(world) else { return };
    // As long on the screen wherever it is.
    let away: f32 = (0..3).map(|i| (world[i] - eye.at[i]).powi(2)).sum::<f32>().sqrt();
    let len = 70.0 * 2.0 * away * (Orbit::ANGLE.to_radians() / 2.0).tan() / r.height();
    let size = (0..3).map(|i| f.axes[0][i].powi(2)).sum::<f32>().sqrt().max(1e-4);
    for (i, (label, color)) in [("X", [224, 84, 84]), ("Y", [96, 196, 104]), ("Z", [92, 136, 240])].into_iter().enumerate() {
        let color = Color32::from_rgb(color[0], color[1], color[2]);
        let mut to = at;
        to[i] += len / size;
        let Some(end) = on(f.point(to)) else { continue };
        let resp = ui.interact(Rect::from_center_size(end, vec2(18.0, 18.0)), ui.scope_id().with(("axis", i)), Sense::drag()).on_hover_cursor(CursorIcon::Grab);
        let w = if resp.hovered() || resp.dragged() { 3.0 } else { 2.0 };
        p.line_segment([o, end], Stroke::new(w, color));
        p.circle_filled(end, 5.0, color);
        p.text(end + (end - o).normalized() * 12.0, Align2::CENTER_CENTER, label, FontId::proportional(11.0), color);
        let d = resp.drag_delta();
        let dir = end - o;
        if resp.dragged() && d != Vec2::ZERO && dir.length_sq() > 4.0 {
            let by = (d.x * dir.x + d.y * dir.y) / dir.length_sq() * len / size;
            edit_node(app, n.id, "Move in Space", true, |n| {
                let now = n.get(label, frame);
                put_by(n, frame, label, now + by as f64);
            });
        }
    }
}
