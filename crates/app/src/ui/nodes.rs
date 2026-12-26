// SPDX-License-Identifier: GPL-3.0-or-later
//! The node graph of a grade. The order of the nodes is the layout: groups stand side by side,
//! the nodes of a group one below the other.

use super::color::{edit_grade, target, Target};
use super::widgets::*;
use crate::app::*;
use crate::lang::tr;
use crate::theme::*;
use eframe::egui::{self, pos2, vec2, Color32, FontId, Pos2, Rect, Sense, Shape, Stroke, StrokeKind, Ui};
use std::hash::{Hash, Hasher};
use yc_core::*;

const BOX: egui::Vec2 = vec2(100.0, 74.0);
const GAP: egui::Vec2 = vec2(38.0, 18.0);

pub fn add_node(app: &mut App, join: Join) {
    let Some(t) = target(app) else { return };
    let at = app.color.node;
    let mut g = t.grade().clone();
    let new = g.add(at, join);
    edit_grade(app, &t, &format!("Add {} Node", join.label()), false, |x| *x = g.clone());
    app.color.node = new;
}

pub fn remove_node(app: &mut App, i: usize) {
    let Some(t) = target(app) else { return };
    edit_grade(app, &t, "Remove Node", false, |g| g.remove(i));
    app.color.node = app.color.node.min(t.grade().nodes.len().saturating_sub(2));
}

pub fn toggle_node(app: &mut App) {
    let Some(t) = target(app) else { return };
    let i = app.color.node;
    edit_grade(app, &t, "Switch Node", false, |g| {
        let n = g.node_mut(i);
        n.enabled = !n.enabled;
    });
}

/// A small picture after every node, for clips whose thumbnail is there.
fn thumbs(app: &mut App, t: &Target, nodes: usize) -> Vec<Option<egui::TextureId>> {
    let none = vec![None; nodes];
    let Some(c) = t.clip().cloned() else { return none };
    let Some(m) = c.media_id().and_then(|m| app.doc.project().media_item(m)).cloned() else { return none };
    let local = t.local(app);
    let us = c.source_us(local, app.t().fps).div_euclid(200_000) * 200_000;
    let Some(f) = app.thumbs.get(&m, us) else { return none };
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (us, m.id, serde_json::to_string(&c.grade).unwrap_or_default()).hash(&mut h);
    if c.grade.is_animated() {
        local.hash(&mut h);
    }
    let version = h.finish();
    let known = |app: &App, i: usize| app.textures.get(&format!("node{i}")).filter(|t| t.0 == version).map(|t| t.1.id());
    if (0..nodes).all(|i| known(app, i).is_some()) {
        return (0..nodes).map(|i| known(app, i)).collect();
    }
    let start = yc_render::Image::from_frame(&f);
    (0..nodes)
        .map(|i| {
            let mut g = c.grade.clone();
            g.nodes.truncate(i + 1);
            let mut img = start.clone();
            if let Some(p) = yc_render::Program::of(&g, local, img.w, img.h) {
                p.apply(&mut img);
            }
            Some(texture(app, &format!("node{i}"), version, [img.w, img.h], || img.to_picture().data))
        })
        .collect()
}

pub fn show(app: &mut App, ui: &mut Ui) {
    panel_title(ui, "Nodes", |ui| {
        ui.menu_button("+", |ui| {
            for (j, key) in [(Join::Serial, "Alt+S"), (Join::Parallel, "Alt+P"), (Join::Layer, "Alt+L")] {
                if ui.add(egui::Button::new(format!("{} {}", tr("Add"), tr(j.label()))).shortcut_text(key)).clicked() {
                    add_node(app, j);
                    ui.close();
                }
            }
        }).response.on_hover_text(tr("Add a node behind the chosen one"));
        if icon_button(ui, Icon::EyeOff, app.color.bypass, "Switch all grades off (Shift+D)").clicked() {
            app.color.bypass = !app.color.bypass;
        }
        if ui.selectable_label(app.color.timeline, tr("Timeline")).on_hover_text(tr("Grade everything at once")).clicked() {
            app.color.timeline = true;
            app.color.node = 0;
        }
        if ui.selectable_label(!app.color.timeline, tr("Clip")).clicked() {
            app.color.timeline = false;
            app.color.node = 0;
        }
    });
    let Some(t) = target(app) else { return };
    // An untouched grade shows the node it would begin with.
    let grade = if t.grade().nodes.is_empty() { Grade { nodes: vec![GradeNode::new(1)] } } else { t.grade().clone() };
    let pics = thumbs(app, &t, grade.nodes.len());
    app.color.node = app.color.node.min(grade.nodes.len() - 1);
    let stages = grade.stages();
    let tall = stages.iter().map(Vec::len).max().unwrap_or(1) as f32;
    let need = vec2(stages.len() as f32 * (BOX.x + GAP.x) + 70.0, tall * (BOX.y + GAP.y) + 24.0);
    egui::ScrollArea::both().id_salt("node-graph").auto_shrink([false, false]).show(ui, |ui| {
        let size = need.max(ui.available_size() - vec2(2.0, 2.0));
        let (area, back) = ui.allocate_exact_size(size, Sense::click());
        let p = ui.painter().clone();
        p.rect_filled(area, 0.0, th().back);
        let mid = area.center().y;
        let end = |x: f32, c: Color32| {
            p.circle_filled(pos2(x, mid), 5.0, c);
        };
        let (first, last) = (area.left() + 16.0, area.left() + 38.0 + stages.len() as f32 * (BOX.x + GAP.x));
        end(first, th().good);
        end(last, th().good);
        let wire = |a: Pos2, b: Pos2| {
            let d = vec2((b.x - a.x).max(24.0) / 2.0, 0.0);
            p.add(egui::epaint::CubicBezierShape::from_points_stroke([a, a + d, b - d, b], false, Color32::TRANSPARENT, Stroke::new(1.5, th().dim)));
        };
        let mut from = vec![pos2(first, mid)];
        let mut act: Option<Box<dyn FnOnce(&mut App)>> = None;
        for (s, group) in stages.iter().enumerate() {
            let x = area.left() + 32.0 + s as f32 * (BOX.x + GAP.x);
            let top = mid - (group.len() as f32 * (BOX.y + GAP.y) - GAP.y) / 2.0;
            let mut outs = Vec::new();
            for (k, i) in group.iter().enumerate() {
                let n = &grade.nodes[*i];
                let r = Rect::from_min_size(pos2(x, top + k as f32 * (BOX.y + GAP.y)), BOX);
                from.iter().for_each(|f| wire(*f, r.left_center()));
                outs.push(r.right_center());
                let resp = ui.interact(r, back.id.with(n.id), Sense::click());
                let title = if n.label.is_empty() { format!("{:02}", i + 1) } else { format!("{:02} {}", i + 1, n.label) };
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, app.color.node == *i, format!("Node {}", i + 1)));
                p.rect_filled(r, 4.0, th().header);
                let pic = Rect::from_min_size(r.min + vec2(4.0, 4.0), vec2(BOX.x - 8.0, 50.0));
                p.rect_filled(pic, 2.0, Color32::BLACK);
                if let Some(id) = pics.get(*i).copied().flatten() {
                    let tint = if n.enabled { Color32::WHITE } else { th().gray(70) };
                    let size = app.textures.get(&format!("node{i}")).map_or(vec2(16.0, 9.0), |t| t.1.resolution_vec2());
                    let k = (pic.width() / size.x).min(pic.height() / size.y);
                    p.image(id, Rect::from_center_size(pic.center(), size * k), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), tint);
                }
                let g = fit_text(&p, &title, FontId::proportional(10.5), if n.enabled { th().text } else { th().dim }, 52.0);
                p.galley(pos2(r.left() + 5.0, r.bottom() - 16.0), g, th().text);
                // What the node uses.
                let mut mark = r.right() - 13.0;
                let marks = [
                    (n.lut.is_some(), Icon::Cube),
                    (!n.windows.is_empty(), Icon::Circle),
                    (n.qualifier.as_ref().is_some_and(|q| q.enabled), Icon::Eyedropper),
                    (n.curves.iter().any(|c| !c.is_identity()) || n.hue.iter().any(|c| !c.is_flat()), Icon::Curve),
                    (!n.params.is_empty(), Icon::Wheel),
                ];
                for (_, icon) in marks.iter().filter(|m| m.0) {
                    draw_icon(&p, Rect::from_center_size(pos2(mark, r.bottom() - 10.0), vec2(11.0, 11.0)), *icon, th().dim);
                    mark -= 12.0;
                }
                if n.join != Join::Serial {
                    let c = if n.join == Join::Layer { th().selected } else { th().accent };
                    p.circle_filled(r.left_top() + vec2(6.0, 6.0), 3.0, c);
                }
                let on = app.color.node == *i;
                p.rect_stroke(r, 4.0, Stroke::new(if on { 2.0 } else { 1.0 }, if on { th().selected } else if resp.hovered() { th().dim } else { th().line }), StrokeKind::Inside);
                if !n.enabled {
                    p.line_segment([r.left_bottom(), r.right_top()], Stroke::new(1.5, th().danger));
                }
                if resp.clicked() || resp.secondary_clicked() {
                    app.color.node = *i;
                }
                let i = *i;
                if resp.double_clicked() {
                    app.color.palette = super::color::Palette::Node;
                }
                resp.context_menu(|ui| {
                    let mut item = |ui: &mut Ui, text: &str, on: bool, f: Box<dyn FnOnce(&mut App)>| {
                        if ui.add_enabled(on, egui::Button::new(tr(text))).clicked() {
                            act = Some(f);
                            ui.close();
                        }
                    };
                    item(ui, if n.enabled { "Disable Node" } else { "Enable Node" }, true, Box::new(toggle_node));
                    for (j, l) in [(Join::Serial, "Add Serial Node"), (Join::Parallel, "Add Parallel Node"), (Join::Layer, "Add Layer Node")] {
                        item(ui, l, true, Box::new(move |a| add_node(a, j)));
                    }
                    let whole = |name: &'static str, f: fn(&mut Grade, usize)| -> Box<dyn FnOnce(&mut App)> {
                        Box::new(move |a: &mut App| {
                            if let Some(t) = target(a) {
                                edit_grade(a, &t, name, false, |g| f(g, i));
                            }
                        })
                    };
                    item(ui, "Duplicate Node", true, whole("Duplicate Node", |g, i| drop(g.duplicate(i))));
                    item(ui, "Move Earlier", i > 0, whole("Move Node", |g, i| g.swap(i, i - 1)));
                    item(ui, "Move Later", i + 1 < grade.nodes.len(), whole("Move Node", |g, i| g.swap(i, i + 1)));
                    item(ui, "Reset Node", true, whole("Reset Node", |g, i| {
                        let old = g.node_mut(i);
                        *old = GradeNode { id: old.id, label: old.label.clone(), join: old.join, ..GradeNode::new(old.id) };
                    }));
                    item(ui, "Remove Node", !t.grade().nodes.is_empty(), Box::new(move |a| remove_node(a, i)));
                    ui.separator();
                    item(ui, "Copy Grade", true, Box::new(|a| {
                        if let Some(t) = target(a) {
                            a.color.copied = Some(t.grade().clone());
                        }
                    }));
                    let copied = app.color.copied.clone();
                    item(ui, "Paste Grade", copied.is_some(), Box::new(move |a| {
                        if let (Some(t), Some(c)) = (target(a), copied) {
                            edit_grade(a, &t, "Paste Grade", false, |g| *g = c.clone());
                        }
                    }));
                    item(ui, "Reset All Nodes", true, whole("Reset Grade", |g, _| *g = Grade::default()));
                });
            }
            from = outs;
        }
        from.iter().for_each(|f| wire(*f, pos2(last, mid)));
        // The arrow at the end.
        p.add(Shape::convex_polygon(vec![pos2(last - 11.0, mid - 4.0), pos2(last - 4.0, mid), pos2(last - 11.0, mid + 4.0)], th().dim, Stroke::NONE));
        if let Some(f) = act {
            f(app);
        }
    });
}
