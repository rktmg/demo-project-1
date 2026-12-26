// SPDX-License-Identifier: GPL-3.0-or-later
//! Small controls shared by the panels: drawn icons, section headers, parameter rows.

use crate::lang::tr;
use crate::theme::*;
use eframe::egui::{self, pos2, vec2, Align2, Color32, CursorIcon, FontId, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui};
use yc_core::{Anim, Interp};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    Play,
    Pause,
    PlayBack,
    First,
    Last,
    Prev,
    Next,
    Loop,
    MarkIn,
    MarkOut,
    Arrow,
    Trim,
    Blade,
    Magnet,
    Link,
    Marker,
    Insert,
    Overwrite,
    OnTop,
    Lock,
    Unlock,
    Eye,
    EyeOff,
    Reset,
    Plus,
    Minus,
    Fit,
    Trash,
    Power,
    Sync,
    Eyedropper,
    Circle,
    Square,
    Gradient,
    Pen,
    Curve,
    Wheel,
    Key,
    Target,
    Drop,
    Camera,
    Grid,
    List,
    Star,
    Gear,
    Search,
    Folder,
    Full,
    Mic,
    Record,
    Text,
    Node,
    Speaker,
    Wave,
    Up,
    Down,
    Copy,
    Save,
    Cube,
    Split,
    Bars,
}

fn line(p: &egui::Painter, pts: &[Pos2], c: Color32, w: f32) {
    p.add(Shape::line(pts.to_vec(), Stroke::new(w, c)));
}

/// Draws an icon into a square. All of them are drawn here; no artwork is loaded.
pub fn draw_icon(p: &egui::Painter, r: Rect, icon: Icon, c: Color32) {
    let s = r.width().min(r.height()) / 16.0;
    let at = |x: f32, y: f32| r.center() + vec2(x - 8.0, y - 8.0) * s;
    let tri = |a: (f32, f32), b: (f32, f32), d: (f32, f32)| {
        p.add(Shape::convex_polygon(vec![at(a.0, a.1), at(b.0, b.1), at(d.0, d.1)], c, Stroke::NONE));
    };
    let bar = |x: f32, y: f32, w: f32, h: f32| {
        p.rect_filled(Rect::from_min_max(at(x, y), at(x + w, y + h)), 0.5 * s, c);
    };
    let w = 1.4 * s;
    let path = |v: &[(f32, f32)]| line(p, &v.iter().map(|q| at(q.0, q.1)).collect::<Vec<_>>(), c, w);
    let arc = |cx: f32, cy: f32, rad: f32, a0: f32, a1: f32| {
        let v: Vec<Pos2> = (0..=18)
            .map(|i| {
                let a = (a0 + (a1 - a0) * i as f32 / 18.0).to_radians();
                at(cx + rad * a.cos(), cy + rad * a.sin())
            })
            .collect();
        line(p, &v, c, w);
    };
    match icon {
        Icon::Play => tri((4.5, 2.5), (13.5, 8.0), (4.5, 13.5)),
        Icon::PlayBack => tri((11.5, 2.5), (2.5, 8.0), (11.5, 13.5)),
        Icon::Pause => {
            bar(4.0, 3.0, 2.8, 10.0);
            bar(9.2, 3.0, 2.8, 10.0);
        }
        Icon::First => {
            bar(3.0, 3.0, 1.6, 10.0);
            tri((12.5, 3.0), (5.5, 8.0), (12.5, 13.0));
        }
        Icon::Last => {
            bar(11.4, 3.0, 1.6, 10.0);
            tri((3.5, 3.0), (10.5, 8.0), (3.5, 13.0));
        }
        Icon::Prev => path(&[(10.0, 3.5), (5.5, 8.0), (10.0, 12.5)]),
        Icon::Next => path(&[(6.0, 3.5), (10.5, 8.0), (6.0, 12.5)]),
        Icon::Loop | Icon::Sync => {
            arc(8.0, 8.0, 4.8, 200.0, 340.0);
            arc(8.0, 8.0, 4.8, 20.0, 160.0);
            tri((14.6, 4.6), (14.0, 8.6), (10.8, 6.6));
            tri((1.4, 11.4), (2.0, 7.4), (5.2, 9.4));
        }
        Icon::MarkIn => path(&[(10.5, 3.0), (5.5, 3.0), (5.5, 13.0), (10.5, 13.0)]),
        Icon::MarkOut => path(&[(5.5, 3.0), (10.5, 3.0), (10.5, 13.0), (5.5, 13.0)]),
        Icon::Arrow => {
            tri((4.0, 2.0), (4.0, 12.6), (12.0, 9.4));
            path(&[(7.6, 9.6), (9.8, 14.0)]);
        }
        Icon::Trim => {
            path(&[(5.0, 3.0), (7.0, 3.0), (7.0, 13.0), (5.0, 13.0)]);
            path(&[(11.0, 3.0), (9.0, 3.0), (9.0, 13.0), (11.0, 13.0)]);
            path(&[(3.6, 6.4), (1.8, 8.0), (3.6, 9.6)]);
            path(&[(12.4, 6.4), (14.2, 8.0), (12.4, 9.6)]);
        }
        Icon::Blade => {
            let v = [(3.0, 10.4), (10.4, 3.0), (13.0, 5.6), (5.6, 13.0)];
            p.add(Shape::closed_line(v.iter().map(|q| at(q.0, q.1)).collect(), Stroke::new(w, c)));
            path(&[(6.6, 9.4), (9.4, 6.6)]);
        }
        Icon::Magnet => {
            arc(8.0, 8.4, 4.4, 0.0, 180.0);
            path(&[(3.6, 8.4), (3.6, 3.0)]);
            path(&[(12.4, 8.4), (12.4, 3.0)]);
            bar(2.6, 2.4, 2.4, 2.4);
            bar(11.2, 2.4, 2.4, 2.4);
        }
        Icon::Link => {
            arc(5.2, 8.0, 2.8, 60.0, 300.0);
            arc(10.8, 8.0, 2.8, -120.0, 120.0);
            path(&[(5.6, 8.0), (10.4, 8.0)]);
        }
        Icon::Marker => {
            let v = [(4.5, 2.5), (11.5, 2.5), (11.5, 9.5), (8.0, 13.5), (4.5, 9.5)];
            p.add(Shape::convex_polygon(v.iter().map(|q| at(q.0, q.1)).collect(), c, Stroke::NONE));
        }
        Icon::Insert => {
            tri((5.2, 7.0), (10.8, 7.0), (8.0, 10.4));
            bar(7.3, 2.0, 1.4, 5.4);
            bar(1.5, 11.5, 4.5, 2.4);
            bar(10.0, 11.5, 4.5, 2.4);
        }
        Icon::Overwrite => {
            tri((5.2, 6.4), (10.8, 6.4), (8.0, 9.8));
            bar(7.3, 2.0, 1.4, 4.8);
            bar(2.0, 11.5, 12.0, 2.4);
        }
        Icon::OnTop => {
            bar(4.5, 5.0, 7.0, 2.4);
            bar(2.0, 11.0, 12.0, 2.4);
            path(&[(8.0, 10.0), (8.0, 8.4)]);
        }
        Icon::Lock | Icon::Unlock => {
            bar(3.8, 7.4, 8.4, 6.0);
            if icon == Icon::Lock {
                arc(8.0, 6.4, 2.7, 180.0, 360.0);
                path(&[(5.3, 6.2), (5.3, 7.6)]);
                path(&[(10.7, 6.2), (10.7, 7.6)]);
            } else {
                arc(8.0, 5.2, 2.7, 180.0, 340.0);
                path(&[(5.3, 5.0), (5.3, 7.6)]);
            }
        }
        Icon::Eye | Icon::EyeOff => {
            arc(8.0, 13.0, 7.6, 218.0, 322.0);
            arc(8.0, 3.0, 7.6, 38.0, 142.0);
            p.circle_filled(at(8.0, 8.0), 2.0 * s, c);
            if icon == Icon::EyeOff {
                path(&[(3.0, 13.0), (13.0, 3.0)]);
            }
        }
        Icon::Reset => {
            arc(8.0, 8.4, 4.6, -60.0, 220.0);
            tri((6.2, 2.0), (10.8, 4.0), (6.8, 7.0));
        }
        Icon::Plus => {
            bar(7.2, 3.0, 1.6, 10.0);
            bar(3.0, 7.2, 10.0, 1.6);
        }
        Icon::Minus => bar(3.0, 7.2, 10.0, 1.6),
        Icon::Fit => {
            path(&[(2.0, 4.0), (2.0, 12.0)]);
            path(&[(14.0, 4.0), (14.0, 12.0)]);
            path(&[(4.0, 8.0), (12.0, 8.0)]);
            path(&[(6.0, 6.0), (4.0, 8.0), (6.0, 10.0)]);
            path(&[(10.0, 6.0), (12.0, 8.0), (10.0, 10.0)]);
        }
        Icon::Trash => {
            path(&[(3.0, 4.4), (13.0, 4.4)]);
            path(&[(6.4, 4.2), (6.4, 2.6), (9.6, 2.6), (9.6, 4.2)]);
            path(&[(4.2, 4.6), (5.0, 13.4), (11.0, 13.4), (11.8, 4.6)]);
        }
        Icon::Power => {
            arc(8.0, 8.6, 4.6, -55.0, 235.0);
            path(&[(8.0, 2.4), (8.0, 7.8)]);
        }
        Icon::Eyedropper => {
            path(&[(3.0, 13.0), (3.6, 10.6), (9.0, 5.2), (10.8, 7.0), (5.4, 12.4), (3.0, 13.0)]);
            p.circle_filled(at(11.6, 4.4), 2.3 * s, c);
        }
        Icon::Circle => arc(8.0, 8.0, 5.0, 0.0, 360.0),
        Icon::Square => path(&[(3.0, 4.0), (13.0, 4.0), (13.0, 12.0), (3.0, 12.0), (3.0, 3.4)]),
        Icon::Gradient => {
            path(&[(2.6, 11.0), (13.4, 5.0)]);
            path(&[(4.0, 13.4), (13.4, 8.4)]);
            bar(7.0, 2.4, 2.0, 2.0);
        }
        Icon::Pen => {
            path(&[(8.0, 2.4), (11.6, 9.0), (8.0, 13.6), (4.4, 9.0), (8.0, 2.4)]);
            path(&[(8.0, 13.4), (8.0, 8.4)]);
            p.circle_filled(at(8.0, 8.0), 1.1 * s, c);
        }
        Icon::Curve => {
            path(&[(3.0, 13.0), (5.4, 11.6), (7.0, 8.4), (9.4, 5.0), (13.0, 3.0)]);
            path(&[(3.0, 3.0), (3.0, 13.0), (13.0, 13.0)]);
        }
        Icon::Wheel => {
            arc(8.0, 8.0, 5.4, 0.0, 360.0);
            p.circle_filled(at(9.4, 6.4), 1.5 * s, c);
        }
        Icon::Key => {
            arc(5.4, 8.0, 2.6, 0.0, 360.0);
            path(&[(8.0, 8.0), (13.6, 8.0), (13.6, 10.6)]);
            path(&[(11.2, 8.0), (11.2, 10.0)]);
        }
        Icon::Target => {
            arc(8.0, 8.0, 4.2, 0.0, 360.0);
            path(&[(8.0, 1.8), (8.0, 5.4)]);
            path(&[(8.0, 10.6), (8.0, 14.2)]);
            path(&[(1.8, 8.0), (5.4, 8.0)]);
            path(&[(10.6, 8.0), (14.2, 8.0)]);
        }
        Icon::Drop => {
            path(&[(8.0, 2.4), (5.0, 7.0)]);
            path(&[(8.0, 2.4), (11.0, 7.0)]);
            arc(8.0, 9.4, 3.8, -40.0, 220.0);
        }
        Icon::Camera => {
            path(&[(2.4, 5.0), (5.4, 5.0), (6.4, 3.4), (9.6, 3.4), (10.6, 5.0), (13.6, 5.0), (13.6, 12.6), (2.4, 12.6), (2.4, 4.4)]);
            arc(8.0, 8.6, 2.3, 0.0, 360.0);
        }
        Icon::Grid => {
            for x in [3.0, 9.0] {
                for y in [3.0, 9.0] {
                    bar(x, y, 4.2, 4.2);
                }
            }
        }
        Icon::List => {
            for y in [3.4, 7.2, 11.0] {
                bar(2.6, y, 1.8, 1.7);
                bar(5.8, y, 7.6, 1.7);
            }
        }
        Icon::Star => {
            let v: Vec<Pos2> = (0..10)
                .map(|i| {
                    let (a, r) = ((i as f32 * 36.0 - 90.0).to_radians(), if i % 2 == 0 { 6.0 } else { 2.6 });
                    at(8.0 + r * a.cos(), 8.4 + r * a.sin())
                })
                .collect();
            // Star shapes are not convex: a fan of triangles from the middle fills them.
            for i in 0..10 {
                p.add(Shape::convex_polygon(vec![at(8.0, 8.4), v[i], v[(i + 1) % 10]], c, Stroke::NONE));
            }
        }
        Icon::Gear => {
            arc(8.0, 8.0, 3.8, 0.0, 360.0);
            for i in 0..8 {
                let a = (i as f32 * 45.0).to_radians();
                path(&[(8.0 + 4.0 * a.cos(), 8.0 + 4.0 * a.sin()), (8.0 + 6.0 * a.cos(), 8.0 + 6.0 * a.sin())]);
            }
        }
        Icon::Search => {
            arc(7.0, 7.0, 4.0, 0.0, 360.0);
            path(&[(10.0, 10.0), (13.6, 13.6)]);
        }
        Icon::Folder => path(&[(2.4, 12.6), (2.4, 4.0), (6.4, 4.0), (7.6, 5.6), (13.6, 5.6), (13.6, 12.6), (2.0, 12.6)]),
        Icon::Full => {
            path(&[(2.6, 6.0), (2.6, 2.6), (6.0, 2.6)]);
            path(&[(10.0, 2.6), (13.4, 2.6), (13.4, 6.0)]);
            path(&[(13.4, 10.0), (13.4, 13.4), (10.0, 13.4)]);
            path(&[(6.0, 13.4), (2.6, 13.4), (2.6, 10.0)]);
        }
        Icon::Mic => {
            bar(6.4, 2.2, 3.2, 7.0);
            arc(8.0, 7.6, 4.2, 0.0, 180.0);
            path(&[(8.0, 11.8), (8.0, 14.0)]);
        }
        Icon::Record => drop(p.circle_filled(at(8.0, 8.0), 4.6 * s, c)),
        Icon::Text => {
            path(&[(3.4, 5.0), (3.4, 3.2), (12.6, 3.2), (12.6, 5.0)]);
            path(&[(8.0, 3.2), (8.0, 13.0)]);
            path(&[(6.0, 13.0), (10.0, 13.0)]);
        }
        Icon::Node => {
            path(&[(2.0, 5.0), (7.0, 5.0), (7.0, 11.0), (2.0, 11.0), (2.0, 4.6)]);
            path(&[(7.0, 8.0), (10.0, 8.0)]);
            path(&[(10.0, 6.0), (14.0, 6.0), (14.0, 10.0), (10.0, 10.0), (10.0, 5.6)]);
        }
        Icon::Speaker => {
            p.add(Shape::convex_polygon(vec![at(2.6, 6.2), at(5.0, 6.2), at(8.4, 3.0), at(8.4, 13.0), at(5.0, 9.8), at(2.6, 9.8)], c, Stroke::NONE));
            arc(8.4, 8.0, 3.0, -50.0, 50.0);
            arc(8.4, 8.0, 5.4, -50.0, 50.0);
        }
        Icon::Wave => {
            for (x, h) in [(2.6, 3.0), (5.0, 8.0), (7.4, 5.0), (9.8, 10.0), (12.2, 4.0)] {
                bar(x, 8.0 - h / 2.0, 1.5, h);
            }
        }
        Icon::Up => path(&[(3.5, 10.0), (8.0, 5.5), (12.5, 10.0)]),
        Icon::Down => path(&[(3.5, 6.0), (8.0, 10.5), (12.5, 6.0)]),
        Icon::Copy => {
            path(&[(5.6, 5.6), (13.0, 5.6), (13.0, 13.4), (5.6, 13.4), (5.6, 5.0)]);
            path(&[(10.4, 5.4), (10.4, 2.6), (3.0, 2.6), (3.0, 10.4), (5.4, 10.4)]);
        }
        Icon::Save => {
            path(&[(3.0, 3.0), (11.0, 3.0), (13.0, 5.0), (13.0, 13.0), (3.0, 13.0), (3.0, 2.4)]);
            bar(5.6, 9.0, 4.8, 4.0);
            bar(6.0, 3.0, 4.0, 2.6);
        }
        Icon::Cube => {
            path(&[(8.0, 2.4), (13.0, 5.0), (13.0, 11.0), (8.0, 13.6), (3.0, 11.0), (3.0, 5.0), (8.0, 2.4)]);
            path(&[(3.0, 5.0), (8.0, 7.8), (13.0, 5.0)]);
            path(&[(8.0, 7.8), (8.0, 13.6)]);
        }
        Icon::Split => {
            path(&[(3.0, 3.6), (13.0, 3.6), (13.0, 12.4), (3.0, 12.4), (3.0, 3.0)]);
            bar(3.0, 3.6, 5.0, 8.8);
        }
        Icon::Bars => {
            for (i, y) in [4.0, 7.2, 10.4].into_iter().enumerate() {
                bar(3.0, y, [10.0, 6.0, 8.0][i], 1.6);
            }
        }
    }
}

/// An icon button; `on` paints it as switched on.
pub fn icon_button(ui: &mut Ui, icon: Icon, on: bool, tip: &str) -> Response {
    sized_icon(ui, icon, on, tip, 24.0)
}

pub fn sized_icon(ui: &mut Ui, icon: Icon, on: bool, tip: &str, size: f32) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    let enabled = ui.is_enabled();
    let tip = tr(tip);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, on, tip));
    let back = if resp.is_pointer_button_down_on() {
        th().accent_dark
    } else if on {
        th().accent.lerp_to_gamma(th().header, 0.66)
    } else if resp.hovered() {
        th().hover
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(r, 4.0, back);
    let c = match (enabled, on, resp.hovered()) {
        (false, ..) => th().gray(80),
        (_, true, _) => th().accent.lerp_to_gamma(th().bright, 0.4),
        (_, _, true) => th().bright,
        _ => th().text,
    };
    draw_icon(ui.painter(), r.shrink(size * 0.17), icon, c);
    resp.on_hover_text(tip)
}

/// Text that is cut with an ellipsis to fit.
pub fn fit_text(p: &egui::Painter, text: &str, font: FontId, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.0));
    p.layout_job(job)
}

pub fn panel_title(ui: &mut Ui, title: &str, right: impl FnOnce(&mut Ui)) {
    egui::Frame::new().fill(th().header).inner_margin(egui::Margin::symmetric(8, 3)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.set_min_height(22.0);
            ui.label(egui::RichText::new(tr(title)).strong().color(th().bright));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), right);
        });
    });
}

/// Gives a control a name for screen readers (and for the tests) when it shows none itself.
pub trait Named {
    fn named(self, name: &str) -> Self;
}

impl Named for Response {
    fn named(self, name: &str) -> Self {
        self.ctx.accesskit_node_builder(self.id, |n| n.set_label(name));
        self
    }
}

/// A tab in a row of tabs.
pub fn tab(ui: &mut Ui, text: &str, on: bool) -> Response {
    let text = tr(text);
    let font = FontId::proportional(12.5);
    let g = ui.painter().layout_no_wrap(text.into(), font, if on { th().bright } else { th().dim });
    let (r, resp) = ui.allocate_exact_size(g.size() + vec2(16.0, 10.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, text));
    if resp.hovered() && !on {
        ui.painter().rect_filled(r, 4.0, th().hover);
    }
    ui.painter().galley(r.min + vec2(8.0, 5.0), g, th().text);
    if on {
        let y = r.bottom() - 1.0;
        ui.painter().hline(r.left() + 6.0..=r.right() - 6.0, y, Stroke::new(2.0, th().accent));
    }
    resp
}

/// What a parameter row did.
#[derive(Default)]
pub struct RowAction {
    pub value: Option<f64>,
    pub toggle_key: bool,
    pub reset: bool,
    pub go: Option<i64>,
    pub interp: Option<Interp>,
    /// The mouse was released or the field left: the change is complete.
    pub done: bool,
}

pub struct Row<'a> {
    pub label: &'a str,
    pub range: (f64, f64),
    pub default: f64,
    pub step: f64,
    pub unit: &'a str,
    /// Clip-local frame of the playhead, if it is inside the clip.
    pub frame: Option<i64>,
}

fn decimals(step: f64) -> usize {
    if step >= 1.0 { 0 } else if step >= 0.1 { 1 } else if step >= 0.01 { 2 } else { 3 }
}

/// Label, slider bar with a typed value, keyframe diamond and reset.
pub fn param_row(ui: &mut Ui, row: &Row, a: &Anim) -> RowAction {
    let mut out = RowAction::default();
    let local = row.frame.unwrap_or(0);
    let value = a.at(local);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        name(ui, row.label);
        let mut v = value;
        let width = (ui.available_width() - 84.0).max(60.0);
        let drag = egui::DragValue::new(&mut v)
            .speed(row.step)
            .range(row.range.0..=row.range.1)
            .fixed_decimals(decimals(row.step))
            .suffix(row.unit);
        // An animated value outside the clip has no frame to put a key on.
        let r = ui.add_enabled(!a.is_animated() || row.frame.is_some(), |ui: &mut Ui| ui.add_sized([width, 18.0], drag)).named(row.label);
        if r.changed() && v != value {
            out.value = Some(v);
        }
        out.done = r.drag_stopped() || r.lost_focus();
        if a.is_animated() {
            let prev = a.prev_key(local);
            ui.add_enabled_ui(prev.is_some(), |ui| {
                if sized_icon(ui, Icon::Prev, false, "Previous keyframe", 16.0).clicked() {
                    out.go = prev;
                }
            });
        } else {
            ui.add_space(19.0);
        }
        let here = a.key_at(local).filter(|_| row.frame.is_some());
        let (r, resp) = ui.allocate_exact_size(vec2(16.0, 18.0), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Keyframe {}", row.label)));
        let c = r.center();
        let d = [c + vec2(0.0, -4.5), c + vec2(4.5, 0.0), c + vec2(0.0, 4.5), c + vec2(-4.5, 0.0)].to_vec();
        let color = if row.frame.is_none() {
            th().gray(60)
        } else if a.is_animated() {
            th().selected
        } else if resp.hovered() {
            th().text
        } else {
            th().gray(100)
        };
        if here.is_some() {
            ui.painter().add(Shape::convex_polygon(d, color, Stroke::NONE));
        } else {
            ui.painter().add(Shape::closed_line(d, Stroke::new(1.2, color)));
        }
        let resp = resp.on_hover_text("Add or remove a keyframe at the playhead. Right-click for the kind of movement.");
        if resp.clicked() && row.frame.is_some() {
            out.toggle_key = true;
        }
        if let Some(k) = here {
            resp.context_menu(|ui| {
                for i in Interp::ALL {
                    if ui.radio(a.keys[k].interp == i, i.label()).clicked() {
                        out.interp = Some(i);
                        ui.close();
                    }
                }
            });
        }
        if a.is_animated() {
            let next = a.next_key(local);
            ui.add_enabled_ui(next.is_some(), |ui| {
                if sized_icon(ui, Icon::Next, false, "Next keyframe", 16.0).clicked() {
                    out.go = next;
                }
            });
        } else {
            ui.add_space(19.0);
        }
        if *a != Anim::new(row.default) && sized_icon(ui, Icon::Reset, false, "Reset", 16.0).clicked() {
            out.reset = true;
        }
    });
    out
}

/// The name at the start of a row, always as wide, so the values line up.
pub fn name(ui: &mut Ui, text: &str) {
    let text = tr(text);
    let (r, _) = ui.allocate_exact_size(vec2(84.0, 18.0), Sense::hover());
    let g = fit_text(ui.painter(), text, FontId::proportional(12.0), th().dim, r.width());
    ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, th().dim);
}

/// A section that folds; the body gets the full width.
pub fn section(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
    let head = egui::RichText::new(tr(title)).strong().color(th().text);
    egui::CollapsingHeader::new(head).default_open(true).show_unindented(ui, |ui| {
        ui.add_space(2.0);
        body(ui);
        ui.add_space(4.0);
    });
}

/// Uploads a picture as a texture when `version` is new.
pub fn texture(
    app: &mut crate::app::App,
    key: &str,
    version: u64,
    size: [usize; 2],
    data: impl FnOnce() -> Vec<u8>,
) -> egui::TextureId {
    if let Some((v, t)) = app.textures.get_mut(key) {
        if *v == version {
            return t.id();
        }
        t.set(egui::ColorImage::from_rgba_unmultiplied(size, &data()), egui::TextureOptions::LINEAR);
        *v = version;
        return t.id();
    }
    let img = egui::ColorImage::from_rgba_unmultiplied(size, &data());
    let t = app.ctx.load_texture(key, img, egui::TextureOptions::LINEAR);
    let id = t.id();
    app.textures.insert(key.into(), (version, t));
    id
}

/// A colour wheel for one of lift, gamma, gain and offset. Returns the new balance while it is
/// dragged; the position is (x, y) inside the unit circle.
pub fn wheel(ui: &mut Ui, size: f32, at: (f32, f32), id: &str) -> (Option<(f32, f32)>, Response) {
    let (r, resp) = ui.allocate_exact_size(vec2(size, size), Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, id));
    let p = ui.painter();
    let (c, rad) = (r.center(), size / 2.0 - 2.0);
    // The ring shows which colour lies in which direction.
    let n = 72;
    let mut mesh = egui::Mesh::default();
    for i in 0..=n {
        let a = i as f32 / n as f32 * std::f32::consts::TAU;
        let color = Color32::from(egui::ecolor::Hsva::new((-a / std::f32::consts::TAU + WHEEL_TURN).rem_euclid(1.0), 0.75, 0.75, 1.0));
        let d = vec2(a.cos(), a.sin());
        mesh.colored_vertex(c + d * rad, color);
        mesh.colored_vertex(c + d * (rad - 5.0), color);
        if i < n {
            let k = i * 2;
            mesh.add_triangle(k, k + 1, k + 2);
            mesh.add_triangle(k + 1, k + 2, k + 3);
        }
    }
    p.circle_filled(c, rad - 6.0, th().field);
    p.add(Shape::mesh(mesh));
    let inner = rad - 7.0;
    p.hline(c.x - inner..=c.x + inner, c.y, Stroke::new(1.0, th().gray(48)));
    p.vline(c.x, c.y - inner..=c.y + inner, Stroke::new(1.0, th().gray(48)));
    let dot = c + vec2(at.0, at.1) * inner;
    p.circle(dot, 4.5, th().gray(30), Stroke::new(1.6, th().bright));
    let mut out = None;
    if resp.dragged() {
        // Fine movement: the dot goes a third as far as the mouse.
        let d = resp.drag_delta() / inner / 3.0;
        let (x, y) = (at.0 + d.x, at.1 + d.y);
        let k = (x * x + y * y).sqrt().max(1.0);
        out = Some((x / k, y / k));
    }
    if resp.double_clicked() {
        out = Some((0.0, 0.0));
    }
    (out, resp.on_hover_cursor(CursorIcon::Grab))
}

/// Hue at the wheel's right side, in turns: red sits at the upper left as on a vectorscope.
pub const WHEEL_TURN: f32 = 0.7083;

pub fn outline(p: &egui::Painter, r: Rect, c: Color32, w: f32) {
    p.rect_stroke(r, 3.0, Stroke::new(w, c), StrokeKind::Inside);
}

pub fn label_at(p: &egui::Painter, at: Pos2, a: Align2, t: &str, size: f32, c: Color32) -> Rect {
    p.text(pos2(at.x.round(), at.y.round()), a, t, FontId::proportional(size), c)
}
