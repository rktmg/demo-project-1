// SPDX-License-Identifier: GPL-3.0-or-later
//! The Color page: wheels, curves, qualifier, windows, tracker, node settings, scopes and a
//! strip of the timeline's clips. The node graph, the gallery and what lies on the viewer are
//! in modules of their own.

use super::inspector::{change, change_timeline, number_row, settle, Span};
use super::widgets::*;
use crate::app::*;
use crate::lang::tr;
use crate::theme::*;
use eframe::egui::{self, pos2, vec2, Align2, Color32, Rect, RichText, Sense, Shape, Stroke, StrokeKind, Ui};
use std::sync::Arc;
use yc_core::ParamId::*;
use yc_core::*;
use yc_render::ScopeKind;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Palette {
    Curves,
    Hue,
    Qualifier,
    Window,
    Tracker,
    Detail,
    Node,
}

pub const PALETTES: [(Palette, Icon, &str); 7] = [
    (Palette::Curves, Icon::Curve, "Curves"),
    (Palette::Hue, Icon::Drop, "Hue Curves"),
    (Palette::Qualifier, Icon::Eyedropper, "Qualifier"),
    (Palette::Window, Icon::Circle, "Power Windows"),
    (Palette::Tracker, Icon::Target, "Tracker"),
    (Palette::Detail, Icon::Star, "Blur and Detail"),
    (Palette::Node, Icon::Node, "Node and LUT"),
];

/// A picture laid over the viewer for comparison.
pub struct Wipe {
    pub picture: Arc<yc_render::Picture>,
    pub at: f32,
    pub upright: bool,
}

pub struct ColorState {
    pub node: usize,
    pub window: usize,
    /// Grade the whole timeline instead of a clip.
    pub timeline: bool,
    pub log: bool,
    pub palette: Palette,
    pub curve: usize,
    pub hue: usize,
    /// The next click in the viewer takes a colour.
    pub picking: bool,
    pub show: Option<Show>,
    pub bypass: bool,
    pub wipe: Option<Wipe>,
    pub luts: bool,
    pub copied: Option<Grade>,
    pub zoom: bool,
    pub rotation: bool,
    pub keyframes: bool,
}

impl Default for ColorState {
    fn default() -> Self {
        Self {
            node: 0,
            window: 0,
            timeline: false,
            log: false,
            palette: Palette::Curves,
            curve: 0,
            hue: 0,
            picking: false,
            show: None,
            bypass: false,
            wipe: None,
            luts: false,
            copied: None,
            zoom: true,
            rotation: true,
            keyframes: false,
        }
    }
}

/// What is graded.
#[derive(Clone)]
pub enum Target {
    Clip(Arc<Clip>),
    Timeline(Arc<Grade>, i64),
}

impl Target {
    pub fn grade(&self) -> &Grade {
        match self {
            Target::Clip(c) => &c.grade,
            Target::Timeline(g, _) => g,
        }
    }

    pub fn span(&self) -> Span {
        match self {
            Target::Clip(c) => Span { start: c.start, length: c.duration },
            Target::Timeline(_, length) => Span { start: 0, length: *length },
        }
    }

    /// The playhead's place in it.
    pub fn local(&self, app: &App) -> i64 {
        let s = self.span();
        (app.playhead() - s.start).clamp(0, (s.length - 1).max(0))
    }

    pub fn clip(&self) -> Option<&Arc<Clip>> {
        match self {
            Target::Clip(c) => Some(c),
            Target::Timeline(..) => None,
        }
    }
}

/// The clip that is graded: the selected one, else the top one under the playhead.
pub fn clip_of(app: &App) -> Option<Arc<Clip>> {
    if let Some((r, c)) = app.primary() {
        if r.kind == TrackKind::Video {
            return Some(c);
        }
    }
    let f = app.playhead();
    app.t().video.iter().rev().filter(|t| t.enabled).find_map(|t| t.clip_at(f)).cloned()
}

pub fn target(app: &App) -> Option<Target> {
    if app.color.timeline {
        let t = app.t();
        return Some(Target::Timeline(Arc::new(t.grade.clone()), t.duration().max(1)));
    }
    clip_of(app).map(Target::Clip)
}

pub fn edit_grade(app: &mut App, t: &Target, name: &str, live: bool, f: impl Fn(&mut Grade)) {
    match t {
        Target::Clip(c) => change(app, name, &[c.id], live, |c| f(&mut c.grade)),
        Target::Timeline(..) => change_timeline(app, name, live, |t| f(&mut t.grade)),
    }
}

pub fn edit_node(app: &mut App, t: &Target, name: &str, live: bool, f: impl Fn(&mut GradeNode)) {
    let n = app.color.node;
    edit_grade(app, t, name, live, |g| f(g.node_mut(n)));
}

/// The chosen node, or an empty one while there is none.
fn node_of(app: &mut App, t: &Target) -> GradeNode {
    let nodes = &t.grade().nodes;
    app.color.node = app.color.node.min(nodes.len().saturating_sub(1));
    nodes.get(app.color.node).cloned().unwrap_or_else(|| GradeNode::new(1))
}

/// Directions of red, green and blue on a wheel, as on a vectorscope.
const ANGLES: [f32; 3] = [105.0, 225.0, 345.0];

/// Channel offsets for a wheel position; they add up to nothing, so the balance keeps the level.
fn balance(at: (f32, f32), scale: f32) -> [f32; 3] {
    ANGLES.map(|a| (at.0 * a.to_radians().cos() - at.1 * a.to_radians().sin()) * scale)
}

fn position(c: [f32; 3], scale: f32) -> (f32, f32) {
    let sum = |f: fn(f32) -> f32| ANGLES.iter().zip(c).map(|(a, v)| f(a.to_radians()) * v).sum::<f32>() * 2.0 / 3.0 / scale;
    (sum(f32::cos), -sum(f32::sin))
}

/// A row for one grade parameter of the chosen node.
fn row(app: &mut App, ui: &mut Ui, t: &Target, node: &GradeNode, p: ParamId, label: &str) {
    let i = p.info();
    let b = Bounds { min: i.min, max: i.max, default: i.default, step: i.step, unit: i.unit };
    let local = t.local(app);
    number_row(app, ui, p, label, b, &node.params.get(p), t.span(), &|app, name, live, f| {
        edit_node(app, t, name, live, |n| n.params.modify(p, |a| f(a, local)));
    });
}

pub fn palettes(app: &mut App, ui: &mut Ui) {
    let Some(t) = target(app) else {
        ui.add_space(60.0);
        ui.vertical_centered(|ui| ui.label(RichText::new(tr("No clip under the playhead")).color(th().dim)));
        return;
    };
    let node = node_of(app, &t);
    let full = ui.available_rect_before_wrap();
    let left_w = 590f32.min(full.width());
    let left = Rect::from_min_size(full.min, vec2(left_w, full.height()));
    let right = Rect::from_min_max(pos2(left.right() + 1.0, full.top()), full.max);
    ui.scope_builder(egui::UiBuilder::new().max_rect(left), |ui| {
        panel_title(ui, if app.color.log { "Log Wheels" } else { "Primary Wheels" }, |ui| {
            if ui.selectable_label(app.color.log, tr("Log")).clicked() {
                app.color.log = true;
            }
            if ui.selectable_label(!app.color.log, tr("Primary")).clicked() {
                app.color.log = false;
            }
        });
        egui::ScrollArea::both().id_salt("wheels").auto_shrink([false, false]).show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| wheels(app, ui, &t, &node));
        });
    });
    ui.painter().vline(left.right(), full.y_range(), Stroke::new(2.0, th().line));
    if right.width() < 120.0 {
        return;
    }
    ui.scope_builder(egui::UiBuilder::new().max_rect(right), |ui| {
        let now = PALETTES.iter().find(|p| p.0 == app.color.palette).unwrap();
        panel_title(ui, now.2, |ui| {
            for (p, icon, tip) in PALETTES.iter().rev() {
                if icon_button(ui, *icon, app.color.palette == *p, tip).clicked() {
                    app.color.palette = *p;
                }
            }
        });
        egui::ScrollArea::both().id_salt("palette").auto_shrink([false, false]).show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| match app.color.palette {
                Palette::Curves => curves(app, ui, &t, &node),
                Palette::Hue => hue_curves(app, ui, &t, &node),
                Palette::Qualifier => qualifier(app, ui, &t, &node),
                Palette::Window => super::windows::panel(app, ui, &t, &node),
                Palette::Tracker => super::windows::tracker(app, ui, &t, &node),
                Palette::Detail => {
                    ui.set_max_width(340.0);
                    for (p, l) in [(Soften, "Blur"), (Crisp, "Sharpen"), (MidDetail, "Midtone Detail"), (KeyGain, "Key Output")] {
                        row(app, ui, &t, &node, p, l);
                    }
                }
                Palette::Node => node_settings(app, ui, &t, &node),
            });
        });
    });
    settle(app, ui);
}

/// A small field for one parameter; keyframes and reset are behind a right click.
fn field(app: &mut App, ui: &mut Ui, t: &Target, node: &GradeNode, p: ParamId, label: &str) {
    let (i, local) = (p.info(), t.local(app));
    let a = node.params.get(p);
    let mut v = a.at(local);
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        ui.set_width(66.0);
        let c = if a.is_animated() { th().selected } else if node.params.anim(p).is_some() { th().text } else { th().dim };
        let (r, _) = ui.allocate_exact_size(vec2(66.0, 13.0), Sense::hover());
        let g = fit_text(ui.painter(), tr(label), egui::FontId::proportional(10.5), c, 66.0);
        ui.painter().galley(r.min, g, c);
        let d = egui::DragValue::new(&mut v).speed(i.step).range(i.min..=i.max).fixed_decimals(if i.step >= 0.1 { 1 } else { 3 });
        let r = ui.add_sized([62.0, 18.0], d).named(label);
        if r.changed() {
            let live = ui.input(|i| i.pointer.any_down());
            edit_node(app, t, &format!("Change {label}"), live, |n| n.params.set(p, local, v));
        }
        if r.drag_stopped() {
            app.doc.commit();
        }
        r.context_menu(|ui| {
            if ui.button(tr("Add or Remove Keyframe")).clicked() {
                edit_node(app, t, "Keyframe", false, |n| n.params.modify(p, |a| a.toggle_key(local)));
                ui.close();
            }
            if ui.button(tr("Reset")).clicked() {
                edit_node(app, t, &format!("Reset {label}"), false, |n| n.params.reset(p));
                ui.close();
            }
        });
    });
}

fn wheels(app: &mut App, ui: &mut Ui, t: &Target, node: &GradeNode) {
    let local = t.local(app);
    let sets: [(&str, [ParamId; 3], ParamId, f32, f32); 4] = if app.color.log {
        [
            ("Shadow", [ShadowR, ShadowG, ShadowB], ShadowY, 0.0, 0.25),
            ("Midtone", [MidR, MidG, MidB], MidY, 0.0, 0.25),
            ("Highlight", [HighR, HighG, HighB], HighY, 0.0, 0.25),
            ("Offset", [OffsetR, OffsetG, OffsetB], OffsetY, 0.0, 0.25),
        ]
    } else {
        [
            ("Lift", [LiftR, LiftG, LiftB], LiftY, 0.0, 0.25),
            ("Gamma", [GammaR, GammaG, GammaB], GammaY, 0.0, 0.3),
            ("Gain", [GainR, GainG, GainB], GainY, 1.0, 0.6),
            ("Offset", [OffsetR, OffsetG, OffsetB], OffsetY, 0.0, 0.25),
        ]
    };
    let (above, below): (&[(ParamId, &str)], &[(ParamId, &str)]) = if app.color.log {
        (&[(Contrast, "Contrast"), (Pivot, "Pivot"), (LowRange, "Low Range"), (HighRange, "High Range")], &[(Saturation, "Saturation"), (Hue, "Hue"), (Boost, "Color Boost"), (KeyGain, "Key Output")])
    } else {
        (
            &[(Temperature, "Temp"), (Tint, "Tint"), (Contrast, "Contrast"), (Pivot, "Pivot"), (MidDetail, "Mid Detail")],
            &[(Boost, "Color Boost"), (Shadows, "Shadows"), (Highlights, "Highlights"), (Saturation, "Saturation"), (Hue, "Hue")],
        )
    };
    let fields = |app: &mut App, ui: &mut Ui, list: &[(ParamId, &str)]| {
        ui.horizontal(|ui| {
            // Spread over the width of the wheels.
            ui.spacing_mut().item_spacing.x = ((4.0 * 138.0 - list.len() as f32 * 66.0) / (list.len() - 1) as f32).max(4.0);
            list.iter().for_each(|(p, l)| field(app, ui, t, node, *p, l));
        });
    };
    fields(app, ui, above);
    ui.add_space(4.0);
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        for (title, ch, y, middle, scale) in sets {
            ui.vertical(|ui| {
                ui.set_width(126.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(tr(title)).strong());
                    let changed = ch.iter().chain([&y]).any(|p| node.params.anim(*p).is_some());
                    if changed && sized_icon(ui, Icon::Reset, false, "Reset", 16.0).clicked() {
                        edit_node(app, t, &format!("Reset {title}"), false, |n| ch.iter().chain([&y]).for_each(|p| n.params.reset(*p)));
                    }
                });
                let now = ch.map(|p| node.params.at(p, local) as f32 - middle);
                let (new, r) = wheel(ui, 120.0, position(now, scale), &format!("{title} wheel"));
                if let Some(at) = new {
                    let b = balance(at, scale);
                    edit_node(app, t, title, true, |n| {
                        ch.iter().zip(b).for_each(|(p, v)| n.params.set(*p, local, (v + middle) as f64));
                    });
                }
                if r.drag_stopped() || r.double_clicked() {
                    app.doc.commit();
                }
                // The master level under the wheel, and the numbers of each channel.
                let i = y.info();
                let mut v = node.params.at(y, local);
                ui.spacing_mut().slider_width = 120.0;
                let (lo, hi) = if title == "Gain" { (0.0, 2.0) } else { (-0.5, 0.5) };
                let s = ui.add(egui::Slider::new(&mut v, lo..=hi).show_value(false).trailing_fill(false)).named(title);
                if s.changed() {
                    edit_node(app, t, title, true, |n| n.params.set(y, local, v));
                }
                if s.double_clicked() {
                    app.doc.commit();
                    edit_node(app, t, title, false, |n| n.params.reset(y));
                }
                if s.drag_stopped() {
                    app.doc.commit();
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    ui.spacing_mut().interact_size.x = 28.0;
                    ui.spacing_mut().button_padding.x = 1.0;
                    for (p, c) in [y].iter().chain(&ch).zip([th().text, th().danger, th().good, th().accent]) {
                        let mut v = node.params.at(*p, local);
                        ui.visuals_mut().override_text_color = Some(c);
                        let d = egui::DragValue::new(&mut v).speed(i.step).range(i.min..=i.max).fixed_decimals(2);
                        let r = ui.add_sized([28.5, 18.0], d).named(p.info().label);
                        if r.changed() {
                            let live = ui.input(|i| i.pointer.any_down());
                            edit_node(app, t, title, live, |n| n.params.set(*p, local, v));
                        }
                        if r.drag_stopped() {
                            app.doc.commit();
                        }
                    }
                });
            });
        }
    });
    ui.add_space(4.0);
    fields(app, ui, below);
}

/// What lies behind a curve.
#[derive(Clone, Copy, PartialEq)]
pub enum Behind {
    Grid,
    Hue,
    Luma,
    Sat,
}

/// A curve to pull at. Returns the new curve while it changes, and whether it is finished.
#[allow(clippy::too_many_arguments)]
pub fn curve_editor(ui: &mut Ui, label: &str, size: egui::Vec2, curve: &Curve, color: Color32, round: bool, behind: Behind, histogram: Option<&[f32]>) -> (Option<Curve>, bool) {
    let (r, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, label));
    let p = ui.painter().with_clip_rect(r.expand(1.0));
    p.rect(r, 3.0, th().field, Stroke::new(1.0, th().gray(56)), StrokeKind::Inside);
    if let Some(h) = histogram {
        let w = r.width() / h.len() as f32;
        for (i, v) in h.iter().enumerate() {
            let b = Rect::from_min_max(pos2(r.left() + i as f32 * w, r.bottom() - v.min(1.0) * r.height()), pos2(r.left() + (i + 1) as f32 * w, r.bottom()));
            p.rect_filled(b, 0.0, Color32::from_white_alpha(14));
        }
    }
    if behind != Behind::Grid {
        // A band that says what the horizontal axis is.
        let n = 60;
        for i in 0..n {
            let x = i as f32 / n as f32;
            let c = match behind {
                Behind::Hue => Color32::from(egui::ecolor::Hsva::new(x, 0.8, 0.75, 1.0)),
                Behind::Luma => th().gray((x * 230.0) as u8),
                _ => Color32::from(egui::ecolor::Hsva::new(0.02, x, 0.75, 1.0)),
            };
            let w = r.width() / n as f32;
            let b = Rect::from_min_size(pos2(r.left() + i as f32 * w, r.bottom() - 7.0), vec2(w + 0.5, 6.0));
            p.rect_filled(b, 0.0, c);
        }
    }
    let grid = Stroke::new(1.0, th().gray(40));
    for i in 1..4 {
        p.vline(r.left() + r.width() * i as f32 / 4.0, r.y_range(), grid);
        p.hline(r.x_range(), r.top() + r.height() * i as f32 / 4.0, grid);
    }
    let to = |q: (f32, f32)| pos2(r.left() + q.0 * r.width(), r.bottom() - q.1 * r.height());
    let from = |q: egui::Pos2| ((q.x - r.left()) / r.width(), (r.bottom() - q.y) / r.height());
    let value = |x: f32| if round { curve.eval_round(x) } else { curve.eval(x) };
    let pts = (0..=120).map(|x| to((x as f32 / 120.0, value(x as f32 / 120.0)))).collect();
    p.add(Shape::line(pts, Stroke::new(1.8, color)));
    let mouse = resp.interact_pointer_pos().or(resp.hover_pos());
    let near = mouse.and_then(|m| {
        let d = curve.points.iter().map(|q| to(*q).distance(m)).enumerate().min_by(|a, b| a.1.total_cmp(&b.1))?;
        (d.1 < 9.0).then_some(d.0)
    });
    for (i, q) in curve.points.iter().enumerate() {
        p.circle(to(*q), 4.0, if near == Some(i) { color } else { th().field }, Stroke::new(1.5, color));
    }
    let held = resp.id.with("held");
    let mut new = None;
    let move_to = |c: &mut Curve, i: usize, x: f32, y: f32| {
        c.move_point(i, x, y);
        // Both ends of a round curve are the same place.
        let last = c.points.len() - 1;
        if round && (i == 0 || i == last) {
            let y = c.points[i].1;
            c.points[0].1 = y;
            c.points[last].1 = y;
        }
    };
    if resp.drag_started() {
        // A press on the line makes a point there.
        let m = ui.input(|i| i.pointer.press_origin()).unwrap_or_default();
        let near = curve.points.iter().position(|q| to(*q).distance(m) < 9.0);
        let (x, y) = from(m);
        let mut c = curve.clone();
        let index = near.unwrap_or_else(|| c.insert(x, y));
        ui.data_mut(|d| d.insert_temp(held, index));
        new = Some(c);
    } else if resp.dragged() {
        if let (Some(m), Some(i)) = (resp.interact_pointer_pos(), ui.data(|d| d.get_temp::<usize>(held))) {
            let mut c = curve.clone();
            if i < c.points.len() {
                let (x, y) = from(m);
                move_to(&mut c, i, x, y);
                new = Some(c);
            }
        }
    }
    let mut done = resp.drag_stopped();
    if let (true, Some(i)) = (resp.secondary_clicked() || resp.double_clicked(), near) {
        let mut c = curve.clone();
        c.remove(i);
        (new, done) = (Some(c), true);
    }
    if let Some(m) = mouse {
        let (x, y) = from(m);
        label_at(&p, r.right_top() + vec2(-4.0, 4.0), Align2::RIGHT_TOP, &format!("{:.0} → {:.0}", x.clamp(0.0, 1.0) * 100.0, y.clamp(0.0, 1.0) * 100.0), 9.5, th().dim);
    }
    (new, done)
}

fn histogram(app: &App) -> Vec<f32> {
    app.player
        .with_shown(|s| {
            let mut bins = vec![0.0f32; 96];
            for p in s.image.data.chunks_exact(4).step_by(7) {
                let y = (54 * p[0] as u32 + 183 * p[1] as u32 + 19 * p[2] as u32) >> 8;
                bins[(y as usize * 96 / 256).min(95)] += 1.0;
            }
            let top = bins[1..95].iter().copied().fold(1.0, f32::max);
            bins.iter().map(|b| (b / top).sqrt()).collect()
        })
        .unwrap_or_default()
}

fn curves(app: &mut App, ui: &mut Ui, t: &Target, node: &GradeNode) {
    let colors = [th().bright, th().danger, th().good, th().accent];
    ui.horizontal(|ui| {
        for (i, n) in ["Luma", "Red", "Green", "Blue"].iter().enumerate() {
            let text = RichText::new(tr(n)).size(11.5).color(if app.color.curve == i { colors[i] } else { th().dim });
            if ui.selectable_label(app.color.curve == i, text).clicked() {
                app.color.curve = i;
            }
        }
        if !node.curves[app.color.curve].is_identity() && sized_icon(ui, Icon::Reset, false, "Reset the curve", 16.0).clicked() {
            let k = app.color.curve;
            edit_node(app, t, "Reset Curve", false, |n| n.curves[k] = Default::default());
        }
        ui.label(RichText::new(tr("Drag the line to bend it, right-click a point to remove it")).color(th().dim).small());
    });
    let k = app.color.curve;
    let size = vec2(ui.available_width().clamp(240.0, 640.0), (ui.available_height() - 6.0).clamp(150.0, 420.0));
    let h = histogram(app);
    let (new, done) = curve_editor(ui, "Curve", size, &node.curves[k], colors[k], false, Behind::Grid, Some(&h));
    if let Some(c) = new {
        edit_node(app, t, "Edit Curve", true, |n| n.curves[k] = c.clone());
    }
    if done {
        app.doc.commit();
    }
}

fn hue_curves(app: &mut App, ui: &mut Ui, t: &Target, node: &GradeNode) {
    ui.horizontal(|ui| {
        for (i, c) in HueCurve::ALL.iter().enumerate() {
            let text = RichText::new(tr(c.label())).size(11.5);
            if ui.selectable_label(app.color.hue == i, text).clicked() {
                app.color.hue = i;
            }
        }
        let k = app.color.hue;
        if !node.hue[k].is_flat() && sized_icon(ui, Icon::Reset, false, "Reset the curve", 16.0).clicked() {
            edit_node(app, t, "Reset Curve", false, |n| n.hue[k] = Curve::flat());
        }
    });
    let k = app.color.hue;
    let behind = match HueCurve::ALL[k] {
        HueCurve::LumVsSat => Behind::Luma,
        HueCurve::SatVsSat => Behind::Sat,
        _ => Behind::Hue,
    };
    let size = vec2(ui.available_width().clamp(240.0, 760.0), (ui.available_height() - 6.0).clamp(140.0, 360.0));
    let (new, done) = curve_editor(ui, HueCurve::ALL[k].label(), size, &node.hue[k], th().selected, HueCurve::ALL[k].is_round(), behind, None);
    if let Some(c) = new {
        edit_node(app, t, "Edit Curve", true, |n| n.hue[k] = c.clone());
    }
    if done {
        app.doc.commit();
    }
}

/// A strip with a movable range on it. Returns a new low and high end.
fn range_strip(ui: &mut Ui, label: &str, lo: f32, hi: f32, color: impl Fn(f32) -> Color32) -> Option<(f32, f32)> {
    let mut out = None;
    ui.horizontal(|ui| {
        name(ui, label);
        let (r, resp) = ui.allocate_exact_size(vec2(230.0, 18.0), Sense::click_and_drag());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, label));
        let p = ui.painter();
        for i in 0..58 {
            let b = Rect::from_min_size(pos2(r.left() + i as f32 * r.width() / 58.0, r.top() + 3.0), vec2(r.width() / 58.0 + 0.5, 12.0));
            p.rect_filled(b, 0.0, color(i as f32 / 57.0));
        }
        let x = |v: f32| r.left() + v.clamp(0.0, 1.0) * r.width();
        // A hue range may reach around the end.
        let shade = Color32::from_black_alpha(170);
        let parts = if lo <= hi { vec![(0.0, lo), (hi, 1.0)] } else { vec![(hi, lo)] };
        for (a, b) in parts {
            p.rect_filled(Rect::from_x_y_ranges(x(a)..=x(b), r.top() + 3.0..=r.top() + 15.0), 0.0, shade);
        }
        for v in [lo, hi] {
            p.rect_filled(Rect::from_center_size(pos2(x(v), r.center().y), vec2(3.0, 18.0)), 1.0, th().bright);
        }
        let held = resp.id.with("end");
        if resp.drag_started() {
            let m = ui.input(|i| i.pointer.press_origin()).unwrap_or_default().x;
            ui.data_mut(|d| d.insert_temp(held, (m - x(lo)).abs() <= (m - x(hi)).abs()));
        }
        if let (true, Some(m)) = (resp.dragged(), resp.interact_pointer_pos()) {
            let v = ((m.x - r.left()) / r.width()).clamp(0.0, 1.0);
            let low = ui.data(|d| d.get_temp::<bool>(held)).unwrap_or(true);
            out = Some(if low { (v, hi) } else { (lo, v) });
        }
    });
    out
}

fn qualifier(app: &mut App, ui: &mut Ui, t: &Target, node: &GradeNode) {
    let q = node.qualifier.clone().unwrap_or(Qualifier { enabled: false, ..Default::default() });
    let mut n = q.clone();
    ui.horizontal(|ui| {
        ui.checkbox(&mut n.enabled, tr("On"));
        if icon_button(ui, Icon::Eyedropper, app.color.picking, "Pick a color in the viewer").clicked() {
            app.color.picking = !app.color.picking;
        }
        let key = app.color.show;
        if ui.selectable_label(key == Some(Show::Selection), tr("Highlight")).on_hover_text("Shift+H").clicked() {
            app.color.show = if key == Some(Show::Selection) { None } else { Some(Show::Selection) };
        }
        if ui.selectable_label(key == Some(Show::Key), tr("Black / White")).clicked() {
            app.color.show = if key == Some(Show::Key) { None } else { Some(Show::Key) };
        }
        ui.checkbox(&mut n.invert, tr("Invert"));
        if node.qualifier.is_some() && ui.button(tr("Reset")).clicked() {
            edit_node(app, t, "Reset Qualifier", false, |n| n.qualifier = None);
        }
    });
    if app.color.picking {
        ui.label(RichText::new(tr("Click a color in the viewer. Shift adds to the range, Alt takes away.")).color(th().selected).small());
    }
    let hue = |x: f32| Color32::from(egui::ecolor::Hsva::new(x, 0.85, 0.8, 1.0));
    let (h0, h1) = if n.hue_width >= 1.0 { (0.0, 1.0) } else { ((n.hue - n.hue_width / 2.0).rem_euclid(1.0), (n.hue + n.hue_width / 2.0).rem_euclid(1.0)) };
    if let Some((a, b)) = range_strip(ui, "Hue", h0, h1, hue) {
        let w = (b - a).rem_euclid(1.0);
        (n.hue, n.hue_width) = if a <= 0.0 && b >= 1.0 { (n.hue, 1.0) } else { ((a + w / 2.0).rem_euclid(1.0), w.max(0.004)) };
        n.enabled = true;
    }
    let base = n.hue;
    if let Some((a, b)) = range_strip(ui, "Saturation", n.sat_low, n.sat_high, |x| Color32::from(egui::ecolor::Hsva::new(base, x, 0.8, 1.0))) {
        (n.sat_low, n.sat_high, n.enabled) = (a.min(b), b.max(a), true);
    }
    if let Some((a, b)) = range_strip(ui, "Luminance", n.lum_low, n.lum_high, |x| th().gray((x * 240.0) as u8)) {
        (n.lum_low, n.lum_high, n.enabled) = (a.min(b), b.max(a), true);
    }
    egui::Grid::new("soft").num_columns(4).spacing([10.0, 4.0]).show(ui, |ui| {
        let num = |ui: &mut Ui, label: &str, v: &mut f32, max: f32, speed: f64| {
            ui.label(RichText::new(tr(label)).color(th().dim));
            ui.add_sized([70.0, 18.0], egui::DragValue::new(v).speed(speed).range(0.0..=max).fixed_decimals(if max > 2.0 { 1 } else { 3 })).named(label);
        };
        num(ui, "Hue Soft", &mut n.hue_soft, 0.5, 0.001);
        num(ui, "Sat Soft", &mut n.sat_soft, 1.0, 0.002);
        ui.end_row();
        num(ui, "Lum Soft", &mut n.lum_soft, 1.0, 0.002);
        num(ui, "Blur Radius", &mut n.blur, 200.0, 0.2);
        ui.end_row();
        num(ui, "Clean Black", &mut n.clean_black, 0.9, 0.002);
        num(ui, "Clean White", &mut n.clean_white, 0.9, 0.002);
        ui.end_row();
    });
    if n != q {
        edit_node(app, t, "Qualifier", true, |x| x.qualifier = Some(n.clone()));
    }
}

fn node_settings(app: &mut App, ui: &mut Ui, t: &Target, node: &GradeNode) {
    ui.horizontal(|ui| {
        name(ui, "Label");
        let mut text = node.label.clone();
        if ui.add(egui::TextEdit::singleline(&mut text).desired_width(190.0)).named("Node label").changed() {
            edit_node(app, t, "Node Label", true, |n| n.label = text.clone());
        }
    });
    let i = app.color.node;
    if i > 0 && t.grade().nodes.len() > i {
        ui.horizontal(|ui| {
            name(ui, "Wiring");
            for j in Join::ALL {
                if ui.selectable_label(node.join == j, tr(j.label())).clicked() {
                    edit_node(app, t, "Node Wiring", false, |n| n.join = j);
                }
            }
        });
    }
    if node.join == Join::Layer {
        ui.horizontal(|ui| {
            name(ui, "Mode");
            let mut m = node.blend;
            egui::ComboBox::from_id_salt("node-blend").selected_text(tr(m.label())).show_ui(ui, |ui| {
                BlendMode::ALL.iter().for_each(|b| drop(ui.selectable_value(&mut m, *b, tr(b.label()))));
            }).response.named("Layer mode");
            if m != node.blend {
                edit_node(app, t, "Layer Mode", false, |n| n.blend = m);
            }
        });
    }
    ui.horizontal(|ui| {
        name(ui, "Selection");
        let mut out = node.outside;
        if ui.checkbox(&mut out, tr("Work on what lies outside")).changed() {
            edit_node(app, t, "Outside", false, |n| n.outside = out);
        }
    });
    ui.separator();
    ui.horizontal(|ui| {
        name(ui, "LUT");
        let shown = node.lut.as_ref().map_or(tr("None").to_string(), |l| l.path.file_stem().unwrap_or_default().to_string_lossy().into_owned());
        ui.add(egui::Label::new(shown).truncate());
        if ui.button(tr("Choose…")).clicked() {
            app.lut_dialog();
        }
        if node.lut.is_some() && ui.button(tr("Remove")).clicked() {
            edit_node(app, t, "Remove LUT", false, |n| n.lut = None);
        }
    });
    if let Some(l) = &node.lut {
        if let Err(e) = yc_render::load_lut(&l.path) {
            ui.label(RichText::new(e).color(th().danger).small());
        }
        ui.horizontal(|ui| {
            name(ui, "Strength");
            let mut m = l.mix * 100.0;
            if ui.add(egui::Slider::new(&mut m, 0.0..=100.0).suffix(" %")).named("LUT strength").changed() {
                edit_node(app, t, "LUT Strength", true, |n| n.lut.as_mut().unwrap().mix = m / 100.0);
            }
        });
    }
    ui.horizontal(|ui| {
        name(ui, "");
        if ui.button(tr("Save Grade as LUT…")).on_hover_text(tr("Writes the colors of the whole grade as a .cube file. Windows, keys and blurs are left out.")).clicked() {
            app.save_lut_dialog(t.grade().clone(), t.local(app));
        }
    });
}

pub fn scopes(app: &mut App, ui: &mut Ui) {
    panel_title(ui, "Scopes", |ui| {
        for k in ScopeKind::ALL.into_iter().rev() {
            if ui.selectable_label(app.scopes == k, RichText::new(tr(k.label())).size(11.0)).clicked() {
                app.scopes = k;
            }
        }
    });
    let r = ui.available_rect_before_wrap().shrink(8.0);
    if r.width() < 40.0 || r.height() < 40.0 {
        return;
    }
    let round = app.scopes == ScopeKind::Vectorscope;
    let r = if round { Rect::from_center_size(r.center(), vec2(1.0, 1.0) * r.width().min(r.height())) } else { r };
    let kind = app.scopes;
    let (w, h) = ((r.width() as usize).clamp(32, 640), (r.height() as usize).clamp(32, 256));
    if let Some((serial, img)) = app.player.with_shown(|s| (s.serial, s.image.clone())) {
        let version = serial * 4 + kind as u64 + ((w * 1000 + h) as u64) * 1_000_000_007;
        let id = texture(app, "scope", version, [w, h], || yc_render::scope(&img, kind, w, h).data);
        ui.painter().image(id, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    }
    let p = ui.painter();
    let grid = Stroke::new(1.0, Color32::from_white_alpha(26));
    if round {
        p.circle_stroke(r.center(), r.width() / 2.0 - 1.0, grid);
        p.hline(r.x_range(), r.center().y, grid);
        p.vline(r.center().x, r.y_range(), grid);
        // The direction skin of every tone lies in.
        let a = 123f32.to_radians();
        let end = r.center() + vec2(a.cos(), -a.sin()) * r.width() * 0.48;
        p.line_segment([r.center(), end], Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 200, 150, 90)));
        // Boxes where the colours of a 75 % test picture lie.
        for (l, c) in [("R", [0.75f32, 0.0, 0.0]), ("Mg", [0.75, 0.0, 0.75]), ("B", [0.0, 0.0, 0.75]), ("Cy", [0.0, 0.75, 0.75]), ("G", [0.0, 0.75, 0.0]), ("Yl", [0.75, 0.75, 0.0])] {
            let y = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
            let (cb, cr) = ((c[2] - y) / 1.8556, (c[0] - y) / 1.5748);
            let at = r.center() + vec2(cb, -cr) * 1.9 * r.width() / 2.0;
            p.rect_stroke(Rect::from_center_size(at, vec2(11.0, 11.0)), 1.0, Stroke::new(1.0, Color32::from_white_alpha(70)), StrokeKind::Middle);
            label_at(p, at + vec2(9.0, -9.0), Align2::LEFT_CENTER, l, 9.0, th().dim);
        }
    } else if kind != ScopeKind::Histogram {
        for i in 0..=4 {
            let y = r.bottom() - r.height() * i as f32 / 4.0;
            p.hline(r.x_range(), y, grid);
            label_at(p, pos2(r.left() + 3.0, y), if i == 4 { Align2::LEFT_TOP } else { Align2::LEFT_BOTTOM }, &format!("{}", i * 25), 9.5, th().dim);
        }
    }
}

/// Every video clip in time order; a click goes to it, a middle click takes over its grade.
pub fn clip_strip(app: &mut App, ui: &mut Ui) {
    let current = target(app).and_then(|t| t.clip().map(|c| c.id));
    let t = app.doc.project().timeline().clone();
    let mut clips: Vec<_> = t.video.iter().enumerate().flat_map(|(i, t)| t.clips.iter().map(move |c| (i, c.clone()))).collect();
    clips.sort_by_key(|c| (c.1.start, c.0));
    egui::ScrollArea::horizontal().auto_shrink([false, false]).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.0;
            ui.add_space(6.0);
            for (n, (track, c)) in clips.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(vec2(104.0, 76.0), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &c.name));
                if !ui.is_rect_visible(r) {
                    continue;
                }
                let on = current == Some(c.id);
                let pic = Rect::from_min_size(r.min + vec2(2.0, 17.0), vec2(100.0, 56.0));
                ui.painter().rect_filled(pic, 3.0, Color32::BLACK);
                let item = c.media_id().and_then(|m| app.doc.project().media_item(m)).cloned();
                match (&c.kind, item) {
                    (_, Some(m)) => {
                        let us = c.source_us(c.duration / 2, t.fps).div_euclid(200_000) * 200_000;
                        if let Some(f) = app.thumbs.get(&m, us) {
                            let id = texture(app, &format!("film{}-{us}", m.id), 1, [f.w, f.h], || f.data.clone());
                            let k = (pic.width() / f.w as f32).min(pic.height() / f.h as f32);
                            let at = Rect::from_center_size(pic.center(), vec2(f.w as f32, f.h as f32) * k);
                            ui.painter().image(id, at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                        }
                    }
                    (ClipKind::Solid(s), _) => {
                        ui.painter().rect_filled(pic, 3.0, Color32::from_rgb(s[0], s[1], s[2]));
                    }
                    _ => {
                        label_at(ui.painter(), pic.center(), Align2::CENTER_CENTER, &c.name, 11.0, th().dim);
                    }
                }
                let label = format!("{:02}  V{}", n + 1, track + 1);
                label_at(ui.painter(), r.min + vec2(4.0, 8.0), Align2::LEFT_CENTER, &label, 10.5, if on { th().bright } else { th().dim });
                if c.is_graded() {
                    ui.painter().circle_filled(pos2(r.right() - 9.0, r.top() + 8.0), 3.5, th().selected);
                }
                outline(ui.painter(), pic, if on { th().selected } else if resp.hovered() { th().dim } else { th().line }, if on { 2.0 } else { 1.0 });
                if resp.clicked() {
                    app.color.timeline = false;
                    app.pick = Pick::Clips(vec![c.id]);
                    app.color.node = 0;
                    let f = app.playhead();
                    if !c.contains(f) {
                        app.go(c.start);
                    }
                }
                if resp.middle_clicked() {
                    if let Some(to) = target(app) {
                        let g = c.grade.clone();
                        edit_grade(app, &to, "Copy Grade", false, |x| *x = g.clone());
                    }
                }
                let copied = app.color.copied.clone();
                resp.context_menu(|ui| {
                    if ui.button(tr("Copy Grade")).clicked() {
                        app.color.copied = Some(c.grade.clone());
                        ui.close();
                    }
                    if ui.add_enabled(copied.is_some(), egui::Button::new(tr("Paste Grade"))).clicked() {
                        change(app, "Paste Grade", &[c.id], false, |x| x.grade = copied.clone().unwrap());
                        ui.close();
                    }
                    if ui.button(tr("Reset Grade")).clicked() {
                        change(app, "Reset Grade", &[c.id], false, |x| x.grade = Grade::default());
                        ui.close();
                    }
                });
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wheel_positions_survive_the_trip_through_channels() {
        for at in [(0.0, 0.0), (0.5, -0.3), (-0.9, 0.1), (0.2, 0.7)] {
            let c = balance(at, 0.25);
            assert!(c.iter().sum::<f32>().abs() < 1e-5);
            let back = position(c, 0.25);
            assert!((back.0 - at.0).abs() < 1e-5 && (back.1 - at.1).abs() < 1e-5, "{at:?} {back:?}");
        }
        // Up and to the left is red.
        let c = balance((-0.2, -0.9), 1.0);
        assert!(c[0] > c[1] && c[0] > c[2]);
    }
}
