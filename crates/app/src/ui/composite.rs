// SPDX-License-Identifier: GPL-3.0-or-later
//! The Compositing page: a clip's picture built from nodes. This module has what the parts of
//! the page share, the list of nodes, the toolbar and the inspector; the node editor and the
//! viewer are in modules of their own.

use super::extras::{choice, number, switch, title_fields};
use super::inspector::{change, settle, slots};
use super::widgets::*;
use super::windows::{say_lost, walk, Walk};
use crate::app::*;
use crate::lang::tr;
use crate::theme::*;
use eframe::egui::{self, pos2, vec2, Align2, Color32, Key, Pos2, Rect, RichText, Sense, Ui, Vec2};
use std::sync::Arc;
use yc_core::comp::{NodeGroup, StrokeKind};
use yc_core::*;
use yc_render::compose::{formulas, Looking};
use yc_render::flow::{Follow, Gray};

/// The Paint node's brush.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Brush {
    pub kind: StrokeKind,
    /// Picture heights.
    pub size: f32,
    pub soft: f32,
    pub color: [f32; 4],
    /// Where the clone brush takes from; set with Alt+click.
    pub source: Option<(f32, f32)>,
    /// Strokes show only on the frame they are drawn on.
    pub one_frame: bool,
}

/// The list to choose a node from.
pub struct Finder {
    pub at: Pos2,
    pub text: String,
    /// Place in the graph, if it was opened there.
    place: Option<(f32, f32)>,
    /// A wire to go into the new node.
    from: Option<Id>,
    chosen: usize,
    fresh: bool,
}

pub struct CompState {
    pub picked: Vec<Id>,
    /// The clip they belong to.
    pub of: Id,
    /// The node held in the viewer; without one it shows the chosen node.
    pub shown: Option<Id>,
    pub looking: Looking,
    pub pan: Vec2,
    pub zoom: f32,
    pub fit: bool,
    pub by_wheel: bool,
    pub drag: Option<super::graph::Drag>,
    pub naming: Option<(Id, String)>,
    pub finder: Option<Finder>,
    pub search: String,
    pub brush: Brush,
    pub copied: Vec<CompNode>,
    /// The points of the stroke being drawn.
    pub stroke: Vec<(f32, f32)>,
    /// One viewer instead of two.
    pub single: bool,
    pub maker: Option<super::nodeview::Maker>,
}

impl Default for CompState {
    fn default() -> Self {
        Self {
            picked: Vec::new(),
            of: 0,
            shown: None,
            looking: Looking::default(),
            pan: Vec2::ZERO,
            zoom: 1.0,
            fit: true,
            by_wheel: false,
            drag: None,
            naming: None,
            finder: None,
            search: String::new(),
            brush: Brush { kind: StrokeKind::Paint, size: 0.05, soft: 0.3, color: [1.0, 1.0, 1.0, 1.0], source: None, one_frame: false },
            copied: Vec::new(),
            stroke: Vec::new(),
            single: false,
            maker: None,
        }
    }
}

/// The clip that is worked on.
pub fn subject(app: &App) -> Option<Arc<Clip>> {
    super::color::clip_of(app).filter(|c| !matches!(c.kind, ClipKind::Caption(_)))
}

/// A clip's graph, or the one it would begin with.
pub fn comp_of(c: &Clip) -> Arc<Comp> {
    c.comp.clone().unwrap_or_else(|| Arc::new(Comp::for_clip(c.kind != ClipKind::Composition)))
}

/// Changes the graph of the clip.
pub fn edit(app: &mut App, name: &str, live: bool, f: impl Fn(&mut Comp)) {
    let Some(c) = subject(app) else { return };
    change(app, name, &[c.id], live, |c| {
        let mut g = comp_of(c);
        f(Arc::make_mut(&mut g));
        c.comp = Some(g);
    });
}

pub fn edit_node(app: &mut App, id: Id, name: &str, live: bool, f: impl Fn(&mut CompNode)) {
    edit(app, name, live, |c| {
        if let Some(n) = c.node_mut(id) {
            f(n);
        }
    });
}

/// The local frame of the playhead.
pub fn local(app: &App, c: &Clip) -> i64 {
    (app.playhead() - c.start).clamp(0, (c.duration - 1).max(0))
}

/// The node the viewer shows.
pub fn shown(app: &App, c: &Comp) -> Option<Id> {
    let there = |i: &Id| c.node(*i).is_some_and(|n| n.kind != NodeKind::Note);
    app.comp.shown.filter(there).or_else(|| match app.comp.picked.as_slice() {
        [one] => Some(*one).filter(there),
        _ => None,
    }).or_else(|| c.output().map(|o| o.id))
}

pub fn group_color(k: NodeKind) -> Color32 {
    let c = match k.group() {
        Some(NodeGroup::Source) => [94, 176, 120],
        Some(NodeGroup::Composite) => [222, 160, 80],
        Some(NodeGroup::Transform) => [92, 158, 214],
        Some(NodeGroup::Color) => [212, 108, 128],
        Some(NodeGroup::Mask) => [120, 140, 230],
        Some(NodeGroup::Scene) => [176, 124, 214],
        Some(NodeGroup::Tools) => [150, 156, 168],
        None => [108, 186, 196],
    };
    Color32::from_rgb(c[0], c[1], c[2])
}

pub fn group_icon(k: NodeKind) -> Icon {
    match k {
        NodeKind::Text | NodeKind::Text3D => Icon::Text,
        NodeKind::Ellipse => Icon::Circle,
        NodeKind::Rectangle => Icon::Square,
        NodeKind::Polygon | NodeKind::Paint => Icon::Pen,
        NodeKind::MatchMove => Icon::Target,
        NodeKind::Camera3D => Icon::Camera,
        NodeKind::Shape3D | NodeKind::Picture3D | NodeKind::Merge3D | NodeKind::Repeat3D | NodeKind::Render3D => Icon::Cube,
        NodeKind::PointLight | NodeKind::SunLight | NodeKind::AmbientLight | NodeKind::Particles => Icon::Star,
        NodeKind::Curves => Icon::Curve,
        NodeKind::Wand => Icon::Eyedropper,
        NodeKind::MediaIn => Icon::Play,
        NodeKind::MediaOut => Icon::Last,
        NodeKind::Clip => Icon::Folder,
        NodeKind::TimeShift | NodeKind::TimeStretch => Icon::Sync,
        NodeKind::Crop => Icon::Square,
        _ => match k.group() {
            Some(NodeGroup::Source) => Icon::Gradient,
            Some(NodeGroup::Composite) => Icon::OnTop,
            Some(NodeGroup::Transform) => Icon::Full,
            Some(NodeGroup::Color) => Icon::Wheel,
            Some(NodeGroup::Tools) => Icon::Gear,
            _ => Icon::Star,
        },
    }
}

/// Everything that can be added, with the heading it stands under.
pub fn kinds() -> Vec<(&'static str, NodeKind)> {
    let own = NodeKind::OWN.iter().filter(|k| **k != NodeKind::MediaOut).filter_map(|k| Some((k.group()?.label(), *k)));
    let mut all: Vec<_> = NodeGroup::ALL.iter().flat_map(|g| own.clone().filter(move |k| k.0 == g.label())).collect();
    for g in EffectGroup::ALL {
        all.extend(EffectKind::ALL.iter().filter(|e| e.group() == g).map(|e| (g.label(), NodeKind::Fx(*e))));
    }
    all
}

/// The one a new node goes behind.
fn anchor(app: &App, c: &Comp) -> Option<Id> {
    app.comp.picked.last().copied().filter(|i| c.node(*i).is_some_and(|n| n.kind != NodeKind::Note)).or_else(|| c.last()).or_else(|| c.output().map(|o| o.id))
}

/// Adds a node behind the chosen one.
pub fn add(app: &mut App, kind: NodeKind) {
    let Some(c) = subject(app) else { return };
    let mut g = (*comp_of(&c)).clone();
    let id = match (kind, anchor(app, &g)) {
        (NodeKind::Note, a) => {
            let (x, y) = a.and_then(|a| g.node(a)).map_or((0.0, 0.0), |n| (n.x, n.y));
            g.add(kind, x, y - 70.0)
        }
        (_, Some(a)) => g.add_after(a, kind),
        _ => g.add(kind, 0.0, 0.0),
    };
    put(app, g, id);
}

/// Adds a node at a place in the graph, without wires.
pub fn add_at(app: &mut App, kind: NodeKind, at: (f32, f32)) {
    let Some(c) = subject(app) else { return };
    let mut g = (*comp_of(&c)).clone();
    let id = g.add(kind, (at.0 - 50.0).round(), (at.1 - 17.0).round());
    put(app, g, id);
}

pub fn add_scene(app: &mut App) {
    let Some(c) = subject(app) else { return };
    let mut g = (*comp_of(&c)).clone();
    let from = anchor(app, &g).filter(|a| g.node(*a).is_some_and(|n| n.kind.output() == Port::Image)).or_else(|| g.last());
    let id = g.add_scene(from);
    put(app, g, id);
}

fn put(app: &mut App, g: Comp, id: Id) {
    let name = g.node(id).map_or(String::new(), |n| format!("Add {}", n.kind.label()));
    edit(app, &name, false, |c| *c = g.clone());
    app.comp.picked = vec![id];
}

pub fn delete(app: &mut App) {
    let ids = app.comp.picked.clone();
    if !ids.is_empty() {
        edit(app, "Delete Nodes", false, |c| c.remove(&ids));
        app.comp.picked.clear();
    }
}

pub fn toggle(app: &mut App) {
    let ids = app.comp.picked.clone();
    edit(app, "Switch Nodes", false, |c| {
        let on = ids.iter().filter_map(|i| c.node(*i)).all(|n| n.enabled);
        ids.iter().for_each(|i| {
            if let Some(n) = c.node_mut(*i) {
                n.enabled = !on;
            }
        });
    });
}

pub fn rename(app: &mut App) {
    let Some(c) = subject(app) else { return };
    let g = comp_of(&c);
    if let Some(n) = app.comp.picked.last().and_then(|i| g.node(*i)) {
        app.comp.naming = Some((n.id, n.name.clone()));
    }
}

pub fn reset(app: &mut App) {
    let ids = app.comp.picked.clone();
    edit(app, "Reset Node", false, |c| {
        for i in &ids {
            if let Some(n) = c.node_mut(*i) {
                let fresh = CompNode::new(n.id, n.kind, n.x, n.y);
                *n = CompNode { name: n.name.clone(), inputs: n.inputs.clone(), enabled: n.enabled, ..fresh };
            }
        }
    });
}

/// Shows the chosen node in the viewer, or lets go of it.
pub fn view(app: &mut App) {
    let one = app.comp.picked.last().copied();
    app.comp.shown = if app.comp.shown == one { None } else { one };
}

pub fn copy(app: &mut App, cut: bool) {
    let Some(c) = subject(app) else { return };
    let g = comp_of(&c);
    app.comp.copied = app.comp.picked.iter().filter_map(|i| g.node(*i)).cloned().collect();
    if cut {
        delete(app);
    }
}

pub fn paste(app: &mut App) {
    let nodes = app.comp.copied.clone();
    let Some(c) = subject(app).filter(|_| !nodes.is_empty()) else { return };
    let mut g = (*comp_of(&c)).clone();
    let new = g.duplicate(&nodes, 30.0, 60.0);
    edit(app, "Paste Nodes", false, |c| *c = g.clone());
    // The next copy goes a step further.
    app.comp.copied = new.iter().filter_map(|i| g.node(*i)).cloned().collect();
    app.comp.picked = new;
}

pub fn duplicate(app: &mut App) {
    let old = std::mem::take(&mut app.comp.copied);
    copy(app, false);
    paste(app);
    app.comp.copied = old;
}

pub fn open_finder(app: &mut App, at: Pos2, place: Option<(f32, f32)>, from: Option<Id>) {
    app.comp.finder = Some(Finder { at, text: String::new(), place, from, chosen: 0, fresh: true });
}

/// The list of all nodes at the pointer; typing narrows it.
pub fn finder(app: &mut App, ctx: &egui::Context) {
    let Some(f) = &mut app.comp.finder else { return };
    let need = f.text.to_lowercase();
    let mut list: Vec<(&str, NodeKind)> =
        kinds().into_iter().filter(|k| need.split_whitespace().all(|w| k.1.label().to_lowercase().contains(w) || tr(k.1.label()).to_lowercase().contains(w) || k.0.to_lowercase().starts_with(w))).collect();
    // What begins like the text comes first.
    list.sort_by_key(|k| !k.1.label().to_lowercase().starts_with(&need));
    f.chosen = f.chosen.min(list.len().saturating_sub(1));
    let (up, down, enter, esc) = ctx.input(|i| (i.key_pressed(Key::ArrowUp), i.key_pressed(Key::ArrowDown), i.key_pressed(Key::Enter), i.key_pressed(Key::Escape)));
    if up {
        f.chosen = f.chosen.saturating_sub(1);
    }
    if down {
        f.chosen = (f.chosen + 1).min(list.len().saturating_sub(1));
    }
    let mut take = (enter && !list.is_empty()).then(|| list[f.chosen].1);
    let screen = ctx.content_rect();
    let at = pos2(f.at.x.min(screen.right() - 270.0), f.at.y.min(screen.bottom() - 340.0)).max(screen.min);
    let r = egui::Area::new(egui::Id::unique("node finder")).order(egui::Order::Foreground).fixed_pos(at).show(ctx, |ui| {
        egui::Frame::popup(ui.style()).show(ui, |ui| {
            ui.set_width(250.0);
            let field = ui.add(egui::TextEdit::singleline(&mut f.text).hint_text(tr("Search nodes")).desired_width(f32::INFINITY)).named("Search nodes");
            if std::mem::take(&mut f.fresh) {
                field.request_focus();
            }
            egui::ScrollArea::vertical().max_height(290.0).auto_shrink([false, true]).show(ui, |ui| {
                for (i, (group, k)) in list.iter().enumerate() {
                    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 21.0), Sense::click());
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, k.label()));
                    if i == f.chosen || resp.hovered() {
                        ui.painter().rect_filled(r, 3.0, if i == f.chosen { th().accent_dark } else { th().hover });
                    }
                    draw_icon(ui.painter(), Rect::from_center_size(pos2(r.left() + 13.0, r.center().y), vec2(13.0, 13.0)), group_icon(*k), group_color(*k));
                    label_at(ui.painter(), pos2(r.left() + 28.0, r.center().y), Align2::LEFT_CENTER, tr(k.label()), 12.5, th().text);
                    label_at(ui.painter(), pos2(r.right() - 6.0, r.center().y), Align2::RIGHT_CENTER, tr(group), 10.0, th().dim);
                    if (up || down) && i == f.chosen {
                        resp.scroll_to_me(None);
                    }
                    if resp.clicked() {
                        take = Some(*k);
                    }
                }
            });
        });
    });
    let outside = ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !r.response.rect.contains(p)));
    if let Some(k) = take {
        let f = app.comp.finder.take().unwrap();
        match (f.place, f.from) {
            (Some(at), Some(from)) => {
                let Some(c) = subject(app) else { return };
                let mut g = (*comp_of(&c)).clone();
                let id = g.add(k, at.0.round(), (at.1 - 17.0).round());
                let out = g.node(from).map_or(Port::None, |n| n.kind.output());
                let ins = k.inputs();
                let exact = ins.iter().position(|i| i.1 == out).or_else(|| ins.iter().position(|i| i.1.accepts(out)));
                if let Some(i) = exact {
                    let _ = g.connect(from, id, i);
                }
                put(app, g, id);
            }
            // Opened on the canvas while something is chosen, it still goes behind that.
            (Some(at), None) if app.comp.picked.is_empty() => add_at(app, k, at),
            _ => add(app, k),
        }
    } else if esc || (outside && !ctx.input(|i| i.pointer.secondary_pressed())) {
        app.comp.finder = None;
    }
}

/// The bar above the node editor: what is used most.
pub fn toolbar(app: &mut App, ui: &mut Ui) {
    let bar = egui::Frame::new().fill(th().header).inner_margin(egui::Margin::symmetric(6, 2));
    bar.show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.x = 3.0;
            if icon_button(ui, Icon::Plus, false, "All nodes (Shift+Space)").clicked() {
                let at = ui.input(|i| i.pointer.interact_pos()).unwrap_or(ui.max_rect().min);
                open_finder(app, at, None, None);
            }
            ui.separator();
            use NodeKind::*;
            let list = [
                Background, Text, Merge, Transform, Ellipse, Rectangle, Polygon, Fx(EffectKind::GaussianBlur), Corrector, Fx(EffectKind::ChromaKey), Particles, Paint, MatchMove,
            ];
            for k in list {
                let short = match k {
                    Fx(EffectKind::GaussianBlur) => "Blur",
                    Corrector => "Color",
                    Fx(EffectKind::ChromaKey) => "Key",
                    k => k.label(),
                };
                if ui.available_width() < 170.0 {
                    break;
                }
                let r = ui.add(egui::Button::new(RichText::new(tr(short)).size(12.0)).fill(Color32::TRANSPARENT)).named(&format!("New {}", k.label())).on_hover_text(tr(k.label()));
                let mark = Rect::from_min_size(r.rect.left_bottom() + vec2(4.0, -2.0), vec2(r.rect.width() - 8.0, 2.0));
                ui.painter().rect_filled(mark, 1.0, group_color(k));
                if r.clicked() {
                    add(app, k);
                }
            }
            if ui.add(egui::Button::new(RichText::new(tr("3D Scene")).size(12.0)).fill(Color32::TRANSPARENT)).on_hover_text(tr("The picture on a plane in space, with a camera and a light")).clicked() {
                add_scene(app);
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if icon_button(ui, Icon::Fit, false, "Show the whole graph (F)").clicked() {
                    super::graph::fit(app);
                }
                let has = subject(app).is_some_and(|c| c.comp.is_some());
                ui.add_enabled_ui(has, |ui| {
                    if icon_button(ui, Icon::Reset, false, "Remove the graph from the clip").clicked() {
                        if let Some(c) = subject(app) {
                            change(app, "Reset Composition", &[c.id], false, |c| c.comp = None);
                            app.comp.picked.clear();
                            app.comp.fit = true;
                        }
                    }
                });
            });
        });
    });
}

/// The list of all nodes at the left.
pub fn library(app: &mut App, ui: &mut Ui) {
    panel_title(ui, "Nodes", |_| {});
    egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
        ui.add(egui::TextEdit::singleline(&mut app.comp.search).hint_text(tr("Search")).desired_width(f32::INFINITY)).named("Search nodes");
        let need = app.comp.search.to_lowercase();
        let all: Vec<_> = kinds().into_iter().filter(|k| k.1.label().to_lowercase().contains(&need) || tr(k.1.label()).to_lowercase().contains(&need)).collect();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let mut i = 0;
            while i < all.len() {
                let group = all[i].0;
                let end = i + all[i..].iter().take_while(|k| k.0 == group).count();
                section(ui, group, |ui| {
                    for (_, k) in &all[i..end] {
                        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 21.0), Sense::click_and_drag());
                        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Add {}", k.label())));
                        if resp.hovered() || resp.dragged() {
                            ui.painter().rect_filled(r, 4.0, th().hover);
                        }
                        draw_icon(ui.painter(), Rect::from_center_size(pos2(r.left() + 13.0, r.center().y), vec2(13.0, 13.0)), group_icon(*k), group_color(*k));
                        label_at(ui.painter(), pos2(r.left() + 28.0, r.center().y), Align2::LEFT_CENTER, tr(k.label()), 12.5, th().text);
                        let resp = resp.on_hover_text(tr("Double-click to add it behind the chosen node, or drag it into the graph"));
                        if resp.double_clicked() {
                            add(app, *k);
                        }
                        resp.dnd_set_drag_payload(*k);
                    }
                });
                i = end;
            }
        });
    });
}

/// The settings of the chosen node.
pub fn inspector(app: &mut App, ui: &mut Ui) {
    panel_title(ui, "Inspector", |_| {});
    let Some(clip) = subject(app) else { return };
    let comp = comp_of(&clip);
    let hint = |ui: &mut Ui, text: &str| {
        ui.add_space(40.0);
        ui.vertical_centered(|ui| ui.label(RichText::new(tr(text)).color(th().dim)));
    };
    let node = match app.comp.picked.as_slice() {
        [] => return hint(ui, "Select a node to see its settings"),
        [one] => comp.node(*one).cloned(),
        more => return hint(ui, &format!("{} {}", more.len(), tr("nodes selected"))),
    };
    let Some(n) = node else { return };
    egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
        ui.horizontal(|ui| {
            if n.kind != NodeKind::MediaOut && n.kind != NodeKind::Note && sized_icon(ui, Icon::Power, n.enabled, "Switch the node on or off (Ctrl+P)", 20.0).clicked() {
                toggle(app);
            }
            ui.add(egui::Label::new(RichText::new(tr(&n.name)).strong().color(th().bright)).truncate());
        });
        let kind = tr(n.kind.label());
        if kind != n.name {
            ui.label(RichText::new(kind).color(th().dim).small());
        }
        ui.add_space(4.0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.push_id(n.id, |ui| settings(app, ui, &clip, &n));
            settle(app, ui);
        });
    });
}

fn settings(app: &mut App, ui: &mut Ui, clip: &Arc<Clip>, n: &CompNode) {
    let frame = local(app, clip);
    let ids = [clip.id];
    match n.kind {
        NodeKind::Clip => source(app, ui, n),
        NodeKind::Note | NodeKind::Expression => {
            let mut t = n.title.clone().unwrap_or_default();
            if n.kind == NodeKind::Note {
                ui.add(egui::TextEdit::multiline(&mut t.text).desired_rows(4).desired_width(f32::INFINITY)).named("Note text");
            } else {
                formula(ui, &mut t);
            }
            if Some(&t) != n.title.as_ref() {
                edit_node(app, n.id, "Edit Text", true, |n| n.title = Some(t.clone()));
            }
        }
        NodeKind::Text | NodeKind::Text3D => {
            let mut t = n.title.clone().unwrap_or_default();
            section(ui, "Text", |ui| {
                ui.add(egui::TextEdit::multiline(&mut t.text).desired_rows(3).desired_width(f32::INFINITY)).named("Node text");
                if n.kind == NodeKind::Text {
                    title_fields(app, ui, &mut t, true);
                } else {
                    super::extras::font_fields(app, ui, &mut t);
                }
            });
            if Some(&t) != n.title.as_ref() {
                edit_node(app, n.id, "Edit Text", true, |n| n.title = Some(t.clone()));
            }
        }
        NodeKind::Curves => curves(app, ui, n),
        NodeKind::Paint => paint(app, ui, n, frame),
        NodeKind::MatchMove => track_buttons(app, ui, clip, n),
        NodeKind::Polygon => {
            ui.horizontal(|ui| {
                let on = n.path.as_ref().is_some_and(|p| p.keys.iter().any(|k| k.0 == frame));
                if sized_icon(ui, Icon::Key, on, "Keyframe the shape", 20.0).clicked() {
                    edit_node(app, n.id, "Shape Keyframe", false, |n| {
                        if let Some(p) = &mut n.path {
                            p.toggle_key(frame);
                        }
                    });
                }
                ui.label(RichText::new(tr("Drag points in the viewer. Alt+click on the line adds one, right-click removes it, double-click rounds it.")).color(th().dim).small());
            });
        }
        _ => {}
    }
    if n.kind.params().is_empty() {
        if matches!(n.kind, NodeKind::MediaOut | NodeKind::Router) {
            let text = if n.kind == NodeKind::Router { "Lets a wire take another way through the graph." } else { "What arrives here is the clip's picture." };
            ui.label(RichText::new(tr(text)).color(th().dim).small());
        }
        return;
    }
    let id = n.id;
    if app.doc.project().timeline().clip(clip.id).is_some_and(|c| c.comp.is_none()) {
        // The rows work on what is saved, so an untouched graph is written down first.
        edit(app, "New Composition", false, |_| {});
    }
    let Some(now) = app.t().clip(clip.id).cloned() else { return };
    section(ui, "Settings", |ui| slots(app, ui, &ids, &now, n.kind.params(), &|k| Slot::Comp(id, k)));
}

/// The file a Clip node shows.
fn source(app: &mut App, ui: &mut Ui, n: &CompNode) {
    let p = app.doc.project().clone();
    let items: Vec<_> = p.media.iter().filter(|m| m.has_video()).collect();
    let now = n.media.and_then(|m| p.media_item(m)).map_or(tr("Choose a clip").to_string(), |m| m.name.clone());
    ui.horizontal(|ui| {
        name(ui, "Clip");
        let mut pick = n.media;
        egui::ComboBox::from_id_salt("clip source").selected_text(now).width(170.0).height(320.0).show_ui(ui, |ui| {
            for m in &items {
                ui.selectable_value(&mut pick, Some(m.id), &m.name);
            }
        }).response.named("Clip");
        if pick != n.media {
            edit_node(app, n.id, "Choose Clip", false, |n| n.media = pick);
        }
    });
    if items.is_empty() {
        ui.label(RichText::new(tr("Import a file into the Media Pool first.")).color(th().dim).small());
    }
}

/// The four lines of a Custom Tool, with what is wrong in them.
fn formula(ui: &mut Ui, t: &mut Title) {
    let mut lines: Vec<String> = t.text.lines().map(String::from).collect();
    lines.resize(4, String::new());
    let wrong = formulas(&t.text).err();
    for (i, (l, name)) in lines.iter_mut().zip(["Red", "Green", "Blue", "Alpha"]).enumerate() {
        ui.horizontal(|ui| {
            super::widgets::name(ui, name);
            let bad = wrong.as_ref().filter(|w| w.0 == i);
            let e = egui::TextEdit::singleline(l).font(egui::FontId::monospace(12.0)).desired_width(f32::INFINITY);
            let r = ui.add(if bad.is_some() { e.text_color(th().danger) } else { e }).named(&format!("{name} formula"));
            if let Some(b) = bad {
                r.on_hover_text(&b.1);
            }
        });
    }
    if let Some((_, w)) = &wrong {
        ui.label(RichText::new(w).color(th().danger).small());
    }
    ui.label(RichText::new(tr("r1 g1 b1 a1: the first picture, r2 g2 b2 a2: the second. x and y go from 0 to 1. Also w, h, n1 to n4, time and frame; sin, cos, min, max, abs, clamp, lerp, smooth, rand, if(…); r1(x, y) reads another place.")).color(th().dim).small());
    let text = lines.join("\n");
    if text != t.text {
        t.text = text;
    }
}

fn curves(app: &mut App, ui: &mut Ui, n: &CompNode) {
    let all = n.curves.clone().unwrap_or_default();
    let which = ui.data(|d| d.get_temp::<usize>(ui.scope_id())).unwrap_or(0);
    ui.horizontal(|ui| {
        for (i, l) in ["Luma", "Red", "Green", "Blue"].iter().enumerate() {
            if ui.selectable_label(which == i, tr(l)).clicked() {
                ui.data_mut(|d| d.insert_temp(ui.scope_id(), i));
            }
        }
    });
    let color = [th().text, th().danger, th().good, th().accent][which];
    let size = vec2(ui.available_width().min(300.0), 190.0);
    let (new, done) = super::color::curve_editor(ui, "Node curve", size, &all[which], color, false, super::color::Behind::Grid, None);
    if let Some(c) = new {
        edit_node(app, n.id, "Change Curve", true, |n| {
            let mut all = n.curves.clone().unwrap_or_default();
            all[which] = c.clone();
            n.curves = Some(all);
        });
    }
    if done {
        app.doc.commit();
    }
    if ui.button(tr("Reset")).clicked() {
        edit_node(app, n.id, "Reset Curve", false, |n| {
            if let Some(c) = &mut n.curves {
                c[which] = Curve::default();
            }
        });
    }
}

fn paint(app: &mut App, ui: &mut Ui, n: &CompNode, frame: i64) {
    section(ui, "Brush", |ui| {
        let b = &mut app.comp.brush;
        if let Some(k) = choice(ui, "Brush", b.kind, &[StrokeKind::Paint, StrokeKind::Erase, StrokeKind::Clone], |k| match k {
            StrokeKind::Paint => "Paint",
            StrokeKind::Erase => "Eraser",
            StrokeKind::Clone => "Clone",
        }) {
            b.kind = k;
        }
        if let Some(v) = number(ui, "Size", b.size as f64 * 1080.0, (1.0, 1080.0), 1.0, " px") {
            b.size = v as f32 / 1080.0;
        }
        if let Some(v) = number(ui, "Softness", b.soft as f64, (0.0, 1.0), 0.005, "") {
            b.soft = v as f32;
        }
        if let Some(v) = number(ui, "Strength", b.color[3] as f64, (0.0, 1.0), 0.005, "") {
            b.color[3] = v as f32;
        }
        if b.kind == StrokeKind::Paint {
            ui.horizontal(|ui| {
                name(ui, "Color");
                let mut c = [b.color[0], b.color[1], b.color[2]];
                if ui.color_edit_button_rgb(&mut c).named("Brush color").changed() {
                    b.color[..3].copy_from_slice(&c);
                }
            });
        }
        if let Some(on) = switch(ui, "This frame only", b.one_frame) {
            b.one_frame = on;
        }
        let text = if b.kind == StrokeKind::Clone { "Alt+click in the viewer sets where the picture is taken from, then paint." } else { "Draw in the viewer." };
        ui.label(RichText::new(tr(text)).color(th().dim).small());
    });
    let here = n.strokes.iter().filter(|s| s.frames.is_none_or(|f| (f.0..=f.1).contains(&frame))).count();
    ui.horizontal(|ui| {
        ui.label(format!("{} {}", here, tr("strokes")));
        ui.add_enabled_ui(!n.strokes.is_empty(), |ui| {
            if ui.button(tr("Remove Last")).clicked() {
                edit_node(app, n.id, "Remove Stroke", false, |n| drop(n.strokes.pop()));
            }
            if ui.button(tr("Remove All")).clicked() {
                edit_node(app, n.id, "Remove Strokes", false, |n| n.strokes.clear());
            }
        });
    });
}

/// A track for the pattern of a Tracker node.
fn track_buttons(app: &mut App, ui: &mut Ui, clip: &Arc<Clip>, n: &CompNode) {
    let busy = app.jobs.iter().any(|j| j.lane == Lane::Analysis && j.is_running() && j.name.starts_with("Track"));
    let wired = n.inputs[0].is_some();
    ui.horizontal(|ui| {
        ui.add_enabled_ui(!busy && wired, |ui| {
            for (icon, tip, d) in [(Icon::PlayBack, "Track backward", -1), (Icon::Target, "Track in both directions", 0), (Icon::Play, "Track forward", 1)] {
                if icon_button(ui, icon, false, tip).clicked() {
                    track(app, clip, n, d);
                }
            }
        });
        if busy && ui.button(tr("Stop")).clicked() {
            app.jobs.iter().filter(|j| j.name.starts_with("Track")).for_each(|j| j.cancel.store(true, std::sync::atomic::Ordering::Relaxed));
        }
        if n.track.is_some() && ui.button(tr("Clear Track")).clicked() {
            edit_node(app, n.id, "Clear Track", false, |n| n.track = None);
        }
    });
    let text = match &n.track {
        Some(m) => format!("{} {}–{}", tr("Frames"), m.first, m.first + m.steps.len() as i64 - 1),
        None if wired => tr("Put the box in the viewer on something with detail, then track it. The foreground follows it.").into(),
        None => tr("Connect the picture to follow to the first input.").into(),
    };
    ui.label(RichText::new(text).color(th().dim).small());
}

fn track(app: &mut App, clip: &Arc<Clip>, n: &CompNode, direction: i64) {
    let (p, clip, n, start) = (app.doc.project().clone(), clip.clone(), n.clone(), local(app, clip));
    let Some(plate) = n.inputs[0] else { return };
    app.pause_all();
    app.run_job("Track Node", Default::default(), Lane::Analysis, move |c| {
        let mut r = yc_render::Renderer::new(64 << 20, Arc::new(yc_render::Engine::processor()));
        let mut get = |f: i64| r.node_image(&p, p.timeline(), &clip, f, plate, 540).map(|i| Gray::new(&i)).ok_or("The picture cannot be read".to_string());
        let (pw, ph) = get(start)?.size();
        let aspect = pw as f32 / ph as f32;
        let v = |l: &str| n.get(l, start) as f32;
        let centre = ((v("Pattern") - 0.5) * aspect, n.at(n.index_of("Pattern").unwrap() + 1, start) as f32 - 0.5);
        let half = v("Pattern Size") / 2.0;
        let (motion, lost) = walk(
            c,
            Walk {
                length: clip.duration,
                start,
                direction,
                what: Follow { zoom: v("Follow Size") > 0.5, rotation: v("Follow Angle") > 0.5 },
                old: n.track.clone(),
                centre,
                area: Box::new(move |w, h| {
                    let (w, h) = (w as f32, h as f32);
                    Arc::new(move |x, y| ((x - w / 2.0) / h - centre.0).abs() <= half && ((y - h / 2.0) / h - centre.1).abs() <= half)
                }),
            },
            &mut get,
        )?;
        let (id, node) = (clip.id, n.id);
        Ok(Box::new(move |app| {
            app.edit("Track Node", |t| {
                let g = t.clip_mut(id).ok_or(EditError::NoSuchClip)?.comp.as_mut().ok_or(EditError::NoSuchClip)?;
                Arc::make_mut(g).node_mut(node).ok_or(EditError::NoSuchClip)?.track = Some(Arc::new(motion.clone()));
                Ok(())
            });
            say_lost(app, lost);
        }))
    });
}
