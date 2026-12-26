// SPDX-License-Identifier: GPL-3.0-or-later
//! The node editor of the Compositing page: tiles with ports, wires, moving, connecting.

use super::composite::{comp_of, edit, group_color, group_icon, subject};
use super::widgets::*;
use crate::app::*;
use crate::lang::tr;
use crate::theme::*;
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Key, PointerButton, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui, Vec2};
use yc_core::*;

/// Width of a tile, and its height without many inputs.
const TILE: Vec2 = vec2(122.0, 34.0);
/// Between inputs that lie below each other.
const PORT: f32 = 13.0;

#[derive(Clone, Debug)]
pub enum Drag {
    /// The canvas follows the pointer.
    Pan,
    Box(Pos2),
    Nodes { from: Pos2, start: Vec<(Id, f32, f32)> },
    /// A wire that hangs on the pointer. `taken` is the input it was pulled off.
    Wire { from: Id, taken: Option<(Id, usize)> },
}

/// Where the graph lies in the panel.
#[derive(Clone, Copy)]
struct View {
    origin: Pos2,
    zoom: f32,
}

impl View {
    fn to(&self, x: f32, y: f32) -> Pos2 {
        self.origin + vec2(x, y) * self.zoom
    }
    fn from(&self, p: Pos2) -> (f32, f32) {
        let v = (p - self.origin) / self.zoom;
        (v.x, v.y)
    }
    fn tile(&self, n: &CompNode) -> Rect {
        Rect::from_min_size(self.to(n.x, n.y), size(n) * self.zoom)
    }
    fn input(&self, n: &CompNode, i: usize) -> Pos2 {
        let count = n.kind.inputs().len() as f32;
        let y = size(n).y / 2.0 + (i as f32 - (count - 1.0) / 2.0) * PORT;
        self.to(n.x, n.y + y)
    }
    fn output(&self, n: &CompNode) -> Pos2 {
        self.to(n.x + size(n).x, n.y + size(n).y / 2.0)
    }
}

fn size(n: &CompNode) -> Vec2 {
    if n.kind == NodeKind::Note {
        let lines = n.title.as_ref().map_or(1, |t| t.text.lines().count().max(1)) as f32;
        return vec2(170.0, 14.0 + lines * 15.0);
    }
    vec2(TILE.x, TILE.y.max(n.kind.inputs().len() as f32 * PORT + 8.0))
}

/// The colour of an input, and of the wire that ends there.
fn port_color(kind: NodeKind, i: usize) -> Color32 {
    match kind.inputs().get(i).map(|p| p.1) {
        Some(Port::Mask) => Color32::from_rgb(98, 150, 232),
        Some(Port::Scene) => Color32::from_rgb(176, 124, 214),
        _ if i == 0 => Color32::from_rgb(226, 160, 74),
        _ => Color32::from_rgb(98, 186, 110),
    }
}

fn wire(p: &egui::Painter, a: Pos2, b: Pos2, c: Color32, w: f32) {
    let d = vec2(((b.x - a.x).abs() / 2.0).clamp(20.0, 120.0), 0.0);
    p.add(egui::epaint::CubicBezierShape::from_points_stroke([a, a + d, b - d, b], false, Color32::TRANSPARENT, Stroke::new(w, c)));
}

/// How far a point is from a wire.
fn off_wire(a: Pos2, b: Pos2, p: Pos2) -> f32 {
    let d = vec2(((b.x - a.x).abs() / 2.0).clamp(20.0, 120.0), 0.0);
    let q = egui::epaint::CubicBezierShape::from_points_stroke([a, a + d, b - d, b], false, Color32::TRANSPARENT, Stroke::NONE);
    (0..=24).map(|i| q.sample(i as f32 / 24.0).distance(p)).fold(f32::MAX, f32::min)
}

/// Shows the whole graph.
pub fn fit(app: &mut App) {
    app.comp.fit = true;
}

fn fit_now(app: &mut App, c: &Comp, area: Rect) {
    let mut all = Rect::NOTHING;
    for n in &c.nodes {
        all = all.union(Rect::from_min_size(pos2(n.x, n.y), size(n)));
    }
    if !all.is_finite() {
        return;
    }
    let all = all.expand(40.0);
    let zoom = (area.width() / all.width()).min(area.height() / all.height()).clamp(0.2, 1.25);
    app.comp.zoom = zoom;
    app.comp.pan = area.size() / 2.0 - all.center().to_vec2() * zoom;
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let (area, back) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    back.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, "Node editor"));
    let p = ui.painter().with_clip_rect(area);
    p.rect_filled(area, 0.0, th().back);
    let Some(clip) = subject(app) else {
        label_at(&p, area.center(), Align2::CENTER_CENTER, tr("Put the playhead over a clip to build its picture from nodes"), 13.0, th().dim);
        return;
    };
    let comp = comp_of(&clip);
    if app.comp.of != clip.id {
        app.comp.of = clip.id;
        app.comp.picked.clear();
        app.comp.shown = None;
        app.comp.drag = None;
        app.comp.fit = true;
    }
    if std::mem::take(&mut app.comp.fit) {
        fit_now(app, &comp, area);
    }
    let v = View { origin: area.min + app.comp.pan, zoom: app.comp.zoom };
    // A faint net to place things by.
    let step = 40.0 * v.zoom * if v.zoom < 0.5 { 4.0 } else { 1.0 };
    let line = Stroke::new(1.0, th().gray(if th().light { 222 } else { 27 }));
    let mut x = area.left() + app.comp.pan.x.rem_euclid(step);
    while x < area.right() {
        p.vline(x, area.y_range(), line);
        x += step;
    }
    let mut y = area.top() + app.comp.pan.y.rem_euclid(step);
    while y < area.bottom() {
        p.hline(area.x_range(), y, line);
        y += step;
    }
    move_canvas(app, ui, area);

    let pointer = ui.input(|i| i.pointer.hover_pos()).filter(|q| area.contains(*q));
    let near = |a: Pos2, q: Pos2| a.distance(q) < (8.0 * v.zoom).max(7.0);
    // The port under the pointer: an input, or the output of a node.
    let port = pointer.and_then(|q| {
        comp.nodes.iter().rev().find_map(|n| {
            if n.kind.output() != Port::None && near(v.output(n), q) {
                return Some((n.id, None));
            }
            (0..n.inputs.len()).find(|i| near(v.input(n, *i), q)).map(|i| (n.id, Some(i)))
        })
    });
    let shown = super::composite::shown(app, &comp);

    // Wires lie below the tiles.
    let loose = match &app.comp.drag {
        Some(Drag::Wire { taken, .. }) => *taken,
        _ => None,
    };
    let dropped_on = |app: &App, q: Pos2| -> Option<(Id, usize)> {
        let one = match app.comp.picked.as_slice() {
            [one] => comp.node(*one)?,
            _ => return None,
        };
        // A node that nothing uses yet goes into the wire it is dropped on.
        if one.inputs.is_empty() || !comp.users(one.id).is_empty() {
            return None;
        }
        comp.nodes.iter().filter(|n| n.id != one.id).find_map(|n| {
            n.inputs.iter().enumerate().find_map(|(i, f)| {
                let f = comp.node((*f)?)?;
                (off_wire(v.output(f), v.input(n, i), q) < 12.0).then_some((n.id, i))
            })
        })
    };
    let into = match (&app.comp.drag, pointer) {
        (Some(Drag::Nodes { .. }), Some(_)) => {
            let one = app.comp.picked.first().and_then(|i| comp.node(*i));
            one.and_then(|n| dropped_on(app, v.tile(n).center()))
        }
        _ => None,
    };
    for n in &comp.nodes {
        for (i, from) in n.inputs.iter().enumerate() {
            let Some(f) = from.and_then(|f| comp.node(f)).filter(|_| loose != Some((n.id, i))) else { continue };
            let c = port_color(n.kind, i);
            let hot = into == Some((n.id, i));
            wire(&p, v.output(f), v.input(n, i), if hot { th().bright } else { c.gamma_multiply(0.85) }, if hot { 3.5 } else { (1.8 * v.zoom).max(1.2) });
        }
    }

    let mut act: Option<Box<dyn FnOnce(&mut App)>> = None;
    let mut over_tile = false;
    for n in &comp.nodes {
        let r = v.tile(n);
        if !area.intersects(r) {
            continue;
        }
        let resp = ui.interact(r.intersect(area), back.id.with(("node", n.id)), Sense::click_and_drag());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, app.comp.picked.contains(&n.id), format!("{} node", n.name)));
        over_tile |= resp.contains_pointer();
        draw_tile(app, &p, n, r, v.zoom, resp.hovered(), shown == Some(n.id));
        let add = ui.input(|i| i.modifiers.command || i.modifiers.shift);
        if (resp.drag_started() || resp.clicked() || resp.secondary_clicked()) && port.is_none() {
            let on = app.comp.picked.contains(&n.id);
            if add && !resp.secondary_clicked() {
                if !on {
                    app.comp.picked.push(n.id);
                } else if resp.clicked() {
                    app.comp.picked.retain(|i| *i != n.id);
                }
            } else if !on || resp.clicked() {
                app.comp.picked = vec![n.id];
            }
        }
        if resp.drag_started_by(PointerButton::Primary) && port.is_none() {
            let from = ui.input(|i| i.pointer.press_origin()).unwrap_or(r.center());
            let start = app.comp.picked.iter().filter_map(|i| comp.node(*i)).map(|n| (n.id, n.x, n.y)).collect();
            app.comp.drag = Some(Drag::Nodes { from, start });
        }
        if resp.double_clicked() {
            app.comp.naming = Some((n.id, n.name.clone()));
        }
        let (id, enabled) = (n.id, n.enabled);
        resp.context_menu(|ui| {
            let mut item = |ui: &mut Ui, text: &str, key: &str, f: Box<dyn FnOnce(&mut App)>| {
                if ui.add(egui::Button::new(tr(text)).shortcut_text(key)).clicked() {
                    act = Some(f);
                    ui.close();
                }
            };
            item(ui, "Show in the Viewer", "1", Box::new(move |a| a.comp.shown = Some(id)));
            item(ui, if enabled { "Disable" } else { "Enable" }, "Ctrl+P", Box::new(super::composite::toggle));
            item(ui, "Rename…", "F2", Box::new(super::composite::rename));
            item(ui, "Reset", "", Box::new(super::composite::reset));
            ui.separator();
            item(ui, "Copy", "Ctrl+C", Box::new(|a| super::composite::copy(a, false)));
            item(ui, "Duplicate", "Ctrl+D", Box::new(super::composite::duplicate));
            item(ui, "Delete", "Del", Box::new(super::composite::delete));
        });
        // What a dragged library entry would do is said by the canvas below.
    }

    // Ports take the press before the tiles do.
    if let (Some((id, input)), true) = (port, ui.input(|i| i.pointer.primary_pressed())) {
        let from = match input {
            None => Some((id, None)),
            Some(i) => comp.node(id).and_then(|n| n.inputs[i]).map(|f| (f, Some((id, i)))),
        };
        if let Some((from, taken)) = from {
            app.comp.drag = Some(Drag::Wire { from, taken });
        }
    }
    if let Some((id, input)) = port {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
        if let (Some(i), None) = (input, &app.comp.drag) {
            let n = comp.node(id).unwrap();
            let at = v.input(n, i);
            let g = p.layout_no_wrap(tr(n.kind.inputs()[i].0).into(), FontId::proportional(11.0), th().bright);
            let b = Rect::from_min_size(at - vec2(g.size().x + 20.0, g.size().y / 2.0 + 2.0), g.size() + vec2(8.0, 4.0));
            p.rect_filled(b, 3.0, th().header);
            p.galley(b.min + vec2(4.0, 2.0), g, th().bright);
        }
    }

    // Right button on nothing, or Shift+Space: the list of all nodes.
    if back.secondary_clicked() && !over_tile {
        let q = back.interact_pointer_pos().unwrap_or(area.center());
        super::composite::open_finder(app, q, Some(v.from(q)), None);
    }
    if back.drag_started() && app.comp.drag.is_none() && port.is_none() {
        let q = ui.input(|i| i.pointer.press_origin()).unwrap_or(area.center());
        let pan = back.dragged_by(PointerButton::Middle) || ui.input(|i| i.key_down(Key::Space) || i.modifiers.alt);
        app.comp.drag = Some(if pan { Drag::Pan } else { Drag::Box(q) });
    }
    if back.clicked() && port.is_none() && !over_tile {
        app.comp.picked.clear();
    }
    dragging(app, ui, &comp, &v, area, port, into, &p);
    if let Some(kind) = back.dnd_release_payload::<NodeKind>() {
        let at = pointer.map(|q| v.from(q)).unwrap_or_default();
        super::composite::add_at(app, *kind, at);
    } else if back.dnd_hover_payload::<NodeKind>().is_some() {
        p.rect_stroke(area, 0.0, Stroke::new(2.0, th().accent), StrokeKind::Inside);
    }
    name_field(app, ui, &comp, &v);
    if let Some(f) = act {
        f(app);
    }
}

/// Wheel and pinch: a mouse wheel zooms, two fingers move, and with Ctrl they zoom.
fn move_canvas(app: &mut App, ui: &Ui, area: Rect) {
    let Some(q) = ui.input(|i| i.pointer.hover_pos()).filter(|q| area.contains(*q)) else { return };
    if ui.ctx().layer_id_at(q) != Some(ui.layer_id()) {
        return;
    }
    let (mut zoom, mut pan) = (ui.input(|i| i.zoom_delta()), Vec2::ZERO);
    let wheel = ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::MouseWheel { unit: egui::MouseWheelUnit::Line, .. })));
    let d = ui.input(|i| i.smooth_scroll_delta());
    app.comp.by_wheel = if wheel { true } else { app.comp.by_wheel && d != Vec2::ZERO };
    if zoom == 1.0 {
        if app.comp.by_wheel {
            zoom = (d.y / 240.0).exp();
        } else {
            pan = d;
        }
    }
    if zoom != 1.0 {
        let new = (app.comp.zoom * zoom).clamp(0.15, 2.5);
        let at = q - area.min - app.comp.pan;
        app.comp.pan += at * (1.0 - new / app.comp.zoom);
        app.comp.zoom = new;
    }
    app.comp.pan += pan;
}

#[allow(clippy::too_many_arguments)]
fn dragging(app: &mut App, ui: &Ui, comp: &Comp, v: &View, area: Rect, port: Option<(Id, Option<usize>)>, into: Option<(Id, usize)>, p: &egui::Painter) {
    let Some(drag) = app.comp.drag.clone() else { return };
    let q = ui.input(|i| i.pointer.latest_pos()).unwrap_or(area.center());
    let over = !ui.input(|i| i.pointer.any_down());
    if over {
        app.comp.drag = None;
    }
    match drag {
        Drag::Pan => app.comp.pan += ui.input(|i| i.pointer.delta()),
        Drag::Box(a) => {
            let r = Rect::from_two_pos(a, q);
            p.rect(r, 0.0, th().accent.gamma_multiply(0.15), Stroke::new(1.0, th().accent), StrokeKind::Inside);
            if over {
                app.comp.picked = comp.nodes.iter().filter(|n| r.intersects(v.tile(n))).map(|n| n.id).collect();
            }
        }
        Drag::Nodes { from, start } => {
            let d = (q - from) / v.zoom;
            if d != Vec2::ZERO && ui.input(|i| i.pointer.delta()) != Vec2::ZERO {
                edit(app, "Move Nodes", true, |c| {
                    for (id, x, y) in &start {
                        if let Some(n) = c.node_mut(*id) {
                            (n.x, n.y) = ((x + d.x).round(), (y + d.y).round());
                        }
                    }
                });
            }
            if over {
                if let (Some((to, i)), Some(one)) = (into, start.first()) {
                    let node = one.0;
                    edit(app, "Move Nodes", true, |c| drop(c.insert_into(node, to, i)));
                }
                app.doc.commit();
            }
        }
        Drag::Wire { from, taken } => {
            let Some(f) = comp.node(from) else { return };
            // Onto an input, or onto a tile, which then chooses the input.
            let out = f.kind.output();
            let to = match port {
                Some((id, Some(i))) => Some((id, i)),
                _ => comp.nodes.iter().rev().find(|n| n.id != from && v.tile(n).expand(4.0).contains(q)).and_then(|n| {
                    let ins = n.kind.inputs();
                    let fits = |i: &usize| ins[*i].1.accepts(out) && (out == Port::Mask) == (ins[*i].1 == Port::Mask);
                    let free = (0..ins.len()).filter(fits).find(|i| n.inputs[*i].is_none());
                    free.or_else(|| (0..ins.len()).find(fits)).or_else(|| (0..ins.len()).find(|i| ins[*i].1.accepts(out))).map(|i| (n.id, i))
                }),
            };
            let end = to.and_then(|(id, i)| comp.node(id).map(|n| v.input(n, i))).unwrap_or(q);
            wire(p, v.output(f), end, if to.is_some() { th().bright } else { th().dim }, 2.5);
            if !over {
                return;
            }
            match to {
                Some((id, i)) if taken == Some((id, i)) => {}
                Some((id, i)) => {
                    // Say why before the edit is made, or nothing would seem to happen.
                    let mut test = comp.clone();
                    if let Some((a, b)) = taken {
                        test.node_mut(a).unwrap().inputs[b] = None;
                    }
                    match test.connect(from, id, i) {
                        Ok(()) => edit(app, "Connect Nodes", false, |c| *c = test.clone()),
                        Err(comp::WireError::Loop) => app.complain(tr("That wire would close a circle")),
                        Err(_) => app.complain(tr("These two do not fit together: pictures, masks and 3D scenes have ports of their own")),
                    }
                }
                None => match taken {
                    Some((a, b)) => edit(app, "Disconnect Nodes", false, |c| {
                        if let Some(n) = c.node_mut(a) {
                            n.inputs[b] = None;
                        }
                    }),
                    // Dropped on nothing: choose what it should go into.
                    None if area.contains(q) && v.output(f).distance(q) > 30.0 => super::composite::open_finder(app, q, Some(v.from(q)), Some(from)),
                    None => {}
                },
            }
        }
    }
}

fn draw_tile(app: &App, p: &egui::Painter, n: &CompNode, r: Rect, zoom: f32, hovered: bool, shown: bool) {
    let on = app.comp.picked.contains(&n.id);
    let edge = Stroke::new(if on { 2.0 } else { 1.0 }, if on { th().selected } else if hovered { th().dim } else { th().line });
    if n.kind == NodeKind::Note {
        let back = Color32::from_rgb(242, 220, 130).gamma_multiply(if th().light { 1.0 } else { 0.82 });
        p.rect(r, 3.0, back, edge, StrokeKind::Inside);
        let text = n.title.as_ref().map_or(String::new(), |t| t.text.clone());
        let g = p.layout(text, FontId::proportional((11.5 * zoom).max(3.0)), Color32::from_rgb(45, 38, 15), r.width() - 12.0 * zoom);
        p.with_clip_rect(p.clip_rect().intersect(r)).galley(r.min + vec2(6.0, 6.0) * zoom, g, Color32::BLACK);
        return;
    }
    let round = 5.0 * zoom;
    p.rect_filled(r, round, th().header);
    let band = Rect::from_min_size(r.min, vec2(5.0 * zoom, r.height()));
    let c = group_color(n.kind);
    p.rect_filled(band, egui::CornerRadius { nw: round as u8, sw: round as u8, ne: 0, se: 0 }, if n.enabled { c } else { th().gray(80) });
    p.rect_stroke(r, round, edge, StrokeKind::Inside);
    if zoom > 0.35 {
        let icon = Rect::from_center_size(pos2(r.left() + 20.0 * zoom, r.center().y), Vec2::splat(14.0 * zoom));
        let ink = if n.enabled { th().text } else { th().dim };
        draw_icon(p, icon, group_icon(n.kind), if n.enabled { c } else { th().dim });
        let g = fit_text(p, tr(&n.name), FontId::proportional(11.5 * zoom), ink, r.width() - 42.0 * zoom);
        p.galley(pos2(r.left() + 32.0 * zoom, r.center().y - g.size().y / 2.0), g, ink);
    }
    if !n.enabled {
        p.line_segment([r.left_bottom() + vec2(6.0, -2.0), r.right_top() + vec2(-2.0, 2.0)], Stroke::new(1.5, th().danger));
    }
    if n.values.iter().any(Anim::is_animated) || n.path.as_ref().is_some_and(|p| !p.keys.is_empty()) {
        let k = r.right_bottom() - vec2(9.0, 7.0) * zoom;
        p.circle_filled(k, 2.6 * zoom, th().selected);
    }
    if shown {
        // The one in the viewer.
        let k = r.right_top() + vec2(-9.0, 8.0) * zoom;
        p.circle_filled(k, 3.0 * zoom, th().accent);
    }
    let v = View { origin: r.min - vec2(n.x, n.y) * zoom, zoom };
    for i in 0..n.inputs.len() {
        let at = v.input(n, i);
        let c = port_color(n.kind, i);
        p.circle(at, 4.2 * zoom, if n.inputs[i].is_some() { c } else { th().back }, Stroke::new(1.5, c));
    }
    match n.kind.output() {
        Port::None => {}
        o => {
            let c = match o {
                Port::Mask => Color32::from_rgb(98, 150, 232),
                Port::Scene => Color32::from_rgb(176, 124, 214),
                _ => th().text,
            };
            let at = v.output(n);
            let s = 4.6 * zoom;
            p.add(Shape::convex_polygon(vec![at + vec2(-s, -s), at + vec2(s, 0.0), at + vec2(-s, s)], c, Stroke::NONE));
        }
    }
}

/// The field a node is renamed in, over its tile.
fn name_field(app: &mut App, ui: &mut Ui, comp: &Comp, v: &View) {
    let Some((id, mut text)) = app.comp.naming.clone() else { return };
    let Some(n) = comp.node(id) else {
        app.comp.naming = None;
        return;
    };
    let r = v.tile(n);
    let at = Rect::from_center_size(r.center(), vec2(r.width().max(130.0), 22.0));
    let field = ui.put(at, egui::TextEdit::singleline(&mut text)).named("Node name");
    if !field.has_focus() && !field.lost_focus() {
        field.request_focus();
    }
    app.comp.naming = Some((id, text.clone()));
    if field.lost_focus() {
        app.comp.naming = None;
        let text = text.trim().to_string();
        if !text.is_empty() && text != n.name && !ui.input(|i| i.key_pressed(Key::Escape)) {
            edit(app, "Rename Node", false, |c| {
                if let Some(n) = c.node_mut(id) {
                    n.name = text.clone();
                }
            });
        }
    }
}
