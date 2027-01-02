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
    Star,
    Gear,
    Folder,
    Full,
    Text,
    Node,
    Cube,
    Split,
    Undo,
    Redo,
    Film,
    Music,
    Titles,
    Dissolve,
    Sparkle,
    Filters,
    Shapes,
    Captions,
    Search,
    Sort,
    Share,
    Gauge,
    Freeze,
    Crop,
    Mic,
    Pulse,
    Beat,
    Frame,
    List,
    Grid,
    Down,
    Close,
    Check,
    Overview,
    StarLine,
    Layout,
    Volume,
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
    let w = (1.25 * s).max(1.0);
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
    let frame = |x: f32, y: f32, width: f32, height: f32, round: f32| {
        p.rect_stroke(Rect::from_min_max(at(x, y), at(x + width, y + height)), round * s, Stroke::new(w, c), StrokeKind::Middle);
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
            arc(8.0, 8.0, 2.1, 0.0, 360.0);
            // Eight teeth around a ring.
            let v: Vec<Pos2> = (0..32)
                .map(|i| {
                    let a = (i as f32 * 11.25 - 5.6).to_radians();
                    let r = if i % 4 < 2 { 6.2 } else { 4.7 };
                    at(8.0 + r * a.cos(), 8.0 + r * a.sin())
                })
                .collect();
            p.add(Shape::closed_line(v, Stroke::new(w, c)));
        }
        Icon::Folder => path(&[(2.4, 12.6), (2.4, 4.0), (6.4, 4.0), (7.6, 5.6), (13.6, 5.6), (13.6, 12.6), (2.0, 12.6)]),
        Icon::Full => {
            path(&[(2.6, 6.0), (2.6, 2.6), (6.0, 2.6)]);
            path(&[(10.0, 2.6), (13.4, 2.6), (13.4, 6.0)]);
            path(&[(13.4, 10.0), (13.4, 13.4), (10.0, 13.4)]);
            path(&[(6.0, 13.4), (2.6, 13.4), (2.6, 10.0)]);
        }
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
        Icon::Cube => {
            path(&[(8.0, 2.4), (13.0, 5.0), (13.0, 11.0), (8.0, 13.6), (3.0, 11.0), (3.0, 5.0), (8.0, 2.4)]);
            path(&[(3.0, 5.0), (8.0, 7.8), (13.0, 5.0)]);
            path(&[(8.0, 7.8), (8.0, 13.6)]);
        }
        Icon::Split => {
            path(&[(3.0, 3.6), (13.0, 3.6), (13.0, 12.4), (3.0, 12.4), (3.0, 3.0)]);
            bar(3.0, 3.6, 5.0, 8.8);
        }
        Icon::Undo => {
            path(&[(6.2, 3.0), (3.0, 6.2), (6.2, 9.4)]);
            path(&[(3.2, 6.2), (9.6, 6.2)]);
            arc(9.6, 9.6, 3.4, -90.0, 90.0);
            path(&[(9.6, 13.0), (6.0, 13.0)]);
        }
        Icon::Redo => {
            path(&[(9.8, 3.0), (13.0, 6.2), (9.8, 9.4)]);
            path(&[(12.8, 6.2), (6.4, 6.2)]);
            arc(6.4, 9.6, 3.4, 90.0, 270.0);
            path(&[(6.4, 13.0), (10.0, 13.0)]);
        }
        Icon::Film => {
            frame(2.0, 3.0, 12.0, 10.0, 1.6);
            path(&[(5.0, 3.0), (5.0, 13.0)]);
            path(&[(11.0, 3.0), (11.0, 13.0)]);
            for y in [6.3, 9.7] {
                path(&[(2.0, y), (5.0, y)]);
                path(&[(11.0, y), (14.0, y)]);
            }
        }
        Icon::Music => {
            path(&[(6.0, 12.0), (6.0, 3.6), (13.0, 2.4), (13.0, 10.6)]);
            arc(4.4, 12.0, 1.7, 0.0, 360.0);
            arc(11.4, 10.7, 1.7, 0.0, 360.0);
        }
        Icon::Titles => {
            path(&[(3.0, 5.4), (3.0, 3.0), (13.0, 3.0), (13.0, 5.4)]);
            path(&[(8.0, 3.0), (8.0, 13.0)]);
            path(&[(5.8, 13.0), (10.2, 13.0)]);
        }
        Icon::Dissolve => {
            frame(2.0, 3.0, 12.0, 10.0, 1.6);
            path(&[(2.4, 12.6), (13.6, 3.4)]);
            tri((3.4, 12.2), (13.2, 12.2), (13.2, 4.2));
        }
        Icon::Sparkle => {
            let star = |x: f32, y: f32, r: f32| {
                let v: Vec<Pos2> = (0..32)
                    .map(|i| {
                        let a = i as f32 / 32.0 * std::f32::consts::TAU;
                        // A star with four drawn-in sides.
                        let k = r * (1.0 - 0.72 * (2.0 * a).sin().abs().powf(0.55));
                        at(x + k * a.cos(), y + k * a.sin())
                    })
                    .collect();
                p.add(Shape::closed_line(v, Stroke::new(w, c)));
            };
            star(6.8, 9.0, 5.4);
            star(12.4, 3.8, 2.6);
        }
        Icon::Filters => {
            arc(8.0, 5.8, 3.3, 0.0, 360.0);
            arc(5.6, 10.0, 3.3, 0.0, 360.0);
            arc(10.4, 10.0, 3.3, 0.0, 360.0);
        }
        Icon::Shapes => {
            frame(2.4, 7.4, 6.2, 6.2, 1.0);
            arc(11.0, 10.6, 2.9, 0.0, 360.0);
            path(&[(8.0, 2.2), (4.9, 5.8), (11.1, 5.8), (8.0, 2.2), (7.6, 2.7)]);
        }
        Icon::Captions => {
            frame(2.0, 3.4, 12.0, 9.2, 1.8);
            path(&[(4.6, 7.4), (7.6, 7.4)]);
            path(&[(9.4, 7.4), (11.4, 7.4)]);
            path(&[(4.6, 10.0), (6.4, 10.0)]);
            path(&[(8.2, 10.0), (11.4, 10.0)]);
        }
        Icon::Search => {
            arc(7.0, 7.0, 4.2, 0.0, 360.0);
            path(&[(10.1, 10.1), (13.6, 13.6)]);
        }
        Icon::Sort => {
            path(&[(2.6, 4.4), (13.4, 4.4)]);
            path(&[(4.8, 8.0), (11.2, 8.0)]);
            path(&[(6.8, 11.6), (9.2, 11.6)]);
        }
        Icon::Share => {
            path(&[(8.0, 10.0), (8.0, 2.4)]);
            path(&[(5.0, 5.2), (8.0, 2.2), (11.0, 5.2)]);
            path(&[(3.0, 9.4), (3.0, 13.4), (13.0, 13.4), (13.0, 9.4)]);
        }
        Icon::Gauge => {
            arc(8.0, 9.4, 5.6, 160.0, 380.0);
            path(&[(8.0, 9.4), (11.0, 6.2)]);
            p.circle_filled(at(8.0, 9.4), 1.2 * s, c);
        }
        Icon::Freeze => {
            for a in [0.0f32, 60.0, 120.0] {
                let (y, x) = a.to_radians().sin_cos();
                path(&[(8.0 - 5.8 * x, 8.0 - 5.8 * y), (8.0 + 5.8 * x, 8.0 + 5.8 * y)]);
            }
            arc(8.0, 8.0, 2.6, 0.0, 360.0);
        }
        Icon::Crop => {
            path(&[(4.6, 1.8), (4.6, 11.4), (14.2, 11.4)]);
            path(&[(1.8, 4.6), (11.4, 4.6), (11.4, 14.2)]);
        }
        Icon::Mic => {
            frame(6.0, 2.0, 4.0, 7.4, 2.0);
            arc(8.0, 7.6, 4.4, 0.0, 180.0);
            path(&[(8.0, 12.0), (8.0, 14.2)]);
        }
        Icon::Pulse => path(&[(1.6, 8.0), (4.4, 8.0), (5.8, 3.6), (8.4, 12.6), (10.2, 6.4), (11.2, 8.0), (14.4, 8.0)]),
        Icon::Beat => {
            for (x, h) in [(2.6, 3.0), (5.3, 5.4), (8.0, 2.2), (10.7, 4.4), (13.4, 2.8)] {
                path(&[(x, 8.0 - h), (x, 8.0 + h)]);
            }
        }
        Icon::Frame => {
            frame(2.0, 5.0, 12.0, 6.0, 1.0);
            frame(5.6, 2.0, 4.8, 12.0, 1.0);
        }
        Icon::List => {
            for y in [4.0, 8.0, 12.0] {
                p.circle_filled(at(3.4, y), 0.9 * s, c);
                path(&[(6.0, y), (13.4, y)]);
            }
        }
        Icon::Grid => {
            for (x, y) in [(2.6, 2.6), (9.0, 2.6), (2.6, 9.0), (9.0, 9.0)] {
                frame(x, y, 4.4, 4.4, 0.8);
            }
        }
        Icon::Down => path(&[(3.6, 6.0), (8.0, 10.4), (12.4, 6.0)]),
        Icon::Close => {
            path(&[(4.0, 4.0), (12.0, 12.0)]);
            path(&[(12.0, 4.0), (4.0, 12.0)]);
        }
        Icon::Check => path(&[(3.2, 8.4), (6.6, 11.8), (13.0, 4.6)]),
        Icon::Overview => {
            frame(2.0, 4.0, 12.0, 8.0, 1.2);
            bar(5.0, 4.0, 4.0, 8.0);
        }
        Icon::StarLine => {
            let v: Vec<Pos2> = (0..10)
                .map(|i| {
                    let (a, r) = ((i as f32 * 36.0 - 90.0).to_radians(), if i % 2 == 0 { 6.0 } else { 2.7 });
                    at(8.0 + r * a.cos(), 8.4 + r * a.sin())
                })
                .collect();
            p.add(Shape::closed_line(v, Stroke::new(w * 0.9, c)));
        }
        Icon::Layout => {
            frame(2.0, 3.0, 12.0, 10.0, 1.6);
            path(&[(2.0, 9.0), (14.0, 9.0)]);
            path(&[(6.4, 3.0), (6.4, 9.0)]);
        }
        Icon::Volume => {
            path(&[(2.4, 6.2), (4.8, 6.2), (8.0, 3.4), (8.0, 12.6), (4.8, 9.8), (2.4, 9.8), (2.4, 5.8)]);
            arc(8.0, 8.0, 3.2, -45.0, 45.0);
            arc(8.0, 8.0, 5.8, -45.0, 45.0);
        }
    }
}

/// An icon button; `on` paints it as switched on.
pub fn icon_button(ui: &mut Ui, icon: Icon, on: bool, tip: &str) -> Response {
    sized_icon(ui, icon, on, tip, 26.0)
}

pub fn sized_icon(ui: &mut Ui, icon: Icon, on: bool, tip: &str, side: f32) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(side, side), Sense::click());
    let enabled = ui.is_enabled();
    let tip = tr(tip);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, on, tip));
    let back = if resp.is_pointer_button_down_on() {
        th().accent_dark
    } else if on {
        th().accent.gamma_multiply(0.2)
    } else if resp.hovered() {
        th().hover
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(r, size::ROUND, back);
    let c = match (enabled, on, resp.hovered()) {
        (false, ..) => th().gray(78),
        (_, true, _) => th().accent.lerp_to_gamma(th().bright, 0.25),
        (_, _, true) => th().bright,
        _ => th().text,
    };
    draw_icon(ui.painter(), r.shrink(side * 0.19), icon, c);
    resp.on_hover_text(tip)
}

/// Text that is cut with an ellipsis to fit.
pub fn fit_text(p: &egui::Painter, text: &str, font: FontId, color: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.into(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(width.max(0.0));
    let g = p.layout_job(job);
    #[cfg(test)]
    if g.elided {
        CUT.with_borrow_mut(|c| c.insert(text.to_string()));
    }
    g
}

#[cfg(test)]
thread_local! {
    /// Texts that did not fit, for a test that looks for them.
    pub static CUT: std::cell::RefCell<std::collections::BTreeSet<String>> = const { std::cell::RefCell::new(std::collections::BTreeSet::new()) };
}

/// The bar over a panel: its name and, at the right, what belongs to the whole panel.
pub fn panel_title(ui: &mut Ui, title: &str, right: impl FnOnce(&mut Ui)) {
    bar(ui, |ui| {
        ui.label(egui::RichText::new(tr(title)).font(heavy(12.5)).color(th().bright));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), right);
    });
}

/// The empty bar over a panel.
pub fn bar(ui: &mut Ui, f: impl FnOnce(&mut Ui)) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), size::BAR), Sense::hover());
    ui.painter().hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, th().line));
    let inner = Rect::from_min_max(r.min + vec2(size::EDGE, 0.0), r.max - vec2(8.0, 1.0));
    within(ui, r, egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::left_to_right(egui::Align::Center)), |ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        f(ui)
    });
}

/// Draws into a part of a place that is taken already; what comes next goes below all of it.
pub fn within<R>(ui: &mut Ui, whole: Rect, b: egui::UiBuilder, f: impl FnOnce(&mut Ui) -> R) -> R {
    let out = ui.scope_builder(b, f).inner;
    ui.advance_cursor_after_rect(whole);
    out
}

/// The button for what a window is for.
pub fn primary(ui: &mut Ui, text: &str, size: egui::Vec2) -> Response {
    let b = egui::Button::new(egui::RichText::new(tr(text)).font(heavy(12.5)).color(Color32::WHITE)).fill(th().accent.lerp_to_gamma(Color32::BLACK, 0.18));
    if size.x > 150.0 { ui.add_sized(size, b) } else { ui.add(b.min_size(size)) }
}

/// An icon with a word beside it.
pub fn labelled(ui: &mut Ui, icon: Icon, text: &str, tip: &str) -> Response {
    let enabled = ui.is_enabled();
    let word = tr(text);
    let color = if enabled { th().text } else { th().gray(78) };
    let g = ui.painter().layout_no_wrap(word.into(), FontId::proportional(12.5), color);
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 34.0, 26.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, enabled, word));
    ui.painter().rect_filled(r, size::ROUND, if resp.is_pointer_button_down_on() { th().accent_dark } else if resp.hovered() && enabled { th().hover } else { th().button });
    draw_icon(ui.painter(), Rect::from_center_size(pos2(r.left() + 15.0, r.center().y), vec2(14.0, 14.0)), icon, color);
    ui.painter().galley(pos2(r.left() + 26.0, r.center().y - g.size().y / 2.0), g, color);
    if tip.is_empty() { resp } else { resp.on_hover_text(tr(tip)) }
}

/// What an empty place says: a sign, what is missing, and how to change that.
pub fn empty(ui: &mut Ui, icon: Icon, title: &str, text: &str) {
    ui.add_space(28.0);
    ui.vertical_centered(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(44.0, 44.0), Sense::hover());
        ui.painter().circle_filled(r.center(), 22.0, th().button);
        draw_icon(ui.painter(), r.shrink(12.0), icon, th().dim);
        ui.add_space(4.0);
        ui.label(egui::RichText::new(tr(title)).font(heavy(12.5)).color(th().text));
        if !text.is_empty() {
            ui.set_max_width(ui.available_width().min(260.0));
            ui.label(egui::RichText::new(tr(text)).color(th().dim).size(11.5));
        }
    });
    ui.add_space(8.0);
}

/// A few choices side by side in one frame. Returns the one that was clicked.
pub fn segments(ui: &mut Ui, now: usize, names: &[&str]) -> Option<usize> {
    let mut out = None;
    let font = FontId::proportional(12.0);
    let galleys: Vec<_> = names.iter().enumerate().map(|(i, n)| ui.painter().layout_no_wrap(tr(n).into(), font.clone(), if i == now { th().bright } else { th().dim })).collect();
    let width: f32 = galleys.iter().map(|g| g.size().x + 18.0).sum();
    let (r, _) = ui.allocate_exact_size(vec2(width + 4.0, 26.0), Sense::hover());
    ui.painter().rect_filled(r, size::ROUND, th().field);
    let mut x = r.left() + 2.0;
    for (i, g) in galleys.into_iter().enumerate() {
        let b = Rect::from_min_size(pos2(x, r.top() + 2.0), vec2(g.size().x + 18.0, 22.0));
        x = b.right();
        let resp = ui.interact(b, ui.scope_id().with(("segment", names[i])), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, i == now, format!("Show {}", names[i])));
        if i == now || resp.hovered() {
            ui.painter().rect_filled(b, size::ROUND - 1.0, if i == now { th().hover } else { th().button });
        }
        ui.painter().galley(b.center() - g.size() / 2.0, g, th().text);
        if resp.clicked() {
            out = Some(i);
        }
    }
    out
}

/// The field for searching a list, with its lens and a cross to empty it.
pub fn search(ui: &mut Ui, text: &mut String, hint: &str, width: f32) -> Response {
    let (r, _) = ui.allocate_exact_size(vec2(width, 26.0), Sense::hover());
    ui.painter().rect_filled(r, size::ROUND, th().field);
    draw_icon(ui.painter(), Rect::from_center_size(pos2(r.left() + 14.0, r.center().y), vec2(13.0, 13.0)), Icon::Search, th().dim);
    let inner = Rect::from_min_max(pos2(r.left() + 25.0, r.top() + 4.0), pos2(r.right() - if text.is_empty() { 4.0 } else { 22.0 }, r.bottom() - 4.0));
    let edit = egui::TextEdit::singleline(text).hint_text(tr(hint)).frame(egui::Frame::NONE).desired_width(inner.width());
    let resp = ui.put(inner, edit).named("Search");
    if resp.has_focus() {
        ui.painter().rect_stroke(r, size::ROUND, Stroke::new(1.0, th().accent), StrokeKind::Inside);
    }
    if !text.is_empty() {
        let x = Rect::from_center_size(pos2(r.right() - 12.0, r.center().y), vec2(16.0, 16.0));
        let b = ui.interact(x, ui.scope_id().with("empty search"), Sense::click());
        b.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Empty the search"));
        draw_icon(ui.painter(), x.shrink(3.0), Icon::Close, if b.hovered() { th().bright } else { th().dim });
        if b.clicked() {
            text.clear();
        }
    }
    resp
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
    let font = if on { heavy(12.0) } else { FontId::proportional(12.0) };
    let g = ui.painter().layout_no_wrap(text.into(), font, if on { th().bright } else { th().dim });
    let (r, resp) = ui.allocate_exact_size(g.size() + vec2(16.0, 12.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, text));
    if resp.hovered() && !on {
        ui.painter().rect_filled(r, 4.0, th().hover);
    }
    ui.painter().galley(r.min + vec2(8.0, 6.0), g, th().text);
    if on {
        let y = r.bottom() - 1.0;
        ui.painter().hline(r.left() + 6.0..=r.right() - 6.0, y, Stroke::new(2.0, th().accent));
    }
    resp
}

pub const KEY_BESIDE: &str = "Move the playhead over the clip first; a keyframe is set where it stands.";

/// What a parameter row did.
#[derive(Default)]
pub struct RowAction {
    pub value: Option<f64>,
    pub toggle_key: bool,
    /// A keyframe was asked for with the playhead beside the clip.
    pub beside: bool,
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

/// The part of a range a slider covers, when one makes sense: positions in pixels and the like
/// are dragged or typed. Typed values may go past it.
fn reach(row: &Row) -> Option<(f64, f64)> {
    let (a, b) = row.range;
    match row.label {
        "Scale" | "Scale X" | "Scale Y" => Some((0.0, 4.0)),
        "Volume" => Some((-60.0, 12.0)),
        "Speed Curve" => Some((10.0, 400.0)),
        _ if row.unit == "°" => Some((a.max(-180.0), b.min(180.0))),
        _ if b - a > 1000.0 => None,
        _ => Some((a, b)),
    }
}

/// A slider that fills from the value things rest at. Returns the new value while it is held.
fn slide(ui: &mut Ui, row: &Row, width: f32, value: f64, (a, b): (f64, f64)) -> (Option<f64>, Response) {
    let (r, resp) = ui.allocate_exact_size(vec2(width, size::ROW), Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::slider(ui.is_enabled(), value, format!("{} slider", row.label)));
    let line = r.shrink2(vec2(6.0, 0.0));
    let x = |v: f64| line.left() + line.width() * ((v - a) / (b - a)).clamp(0.0, 1.0) as f32;
    let (p, y) = (ui.painter(), r.center().y);
    let on = ui.is_enabled();
    p.hline(line.x_range(), y, Stroke::new(3.0, th().gray(54)));
    let (from, to) = (x(row.default), x(value));
    p.hline(from.min(to)..=from.max(to), y, Stroke::new(3.0, if on { th().accent } else { th().gray(70) }));
    if row.default > a && row.default < b {
        p.vline(from, y - 4.0..=y + 4.0, Stroke::new(1.0, th().gray(90)));
    }
    let hot = resp.hovered() || resp.dragged();
    p.circle(pos2(to, y), if hot { 6.0 } else { 5.0 }, if on { th().bright } else { th().gray(90) }, Stroke::new(1.0, th().line));
    let mut out = None;
    if resp.dragged() || resp.is_pointer_button_down_on() {
        if let Some(m) = resp.interact_pointer_pos() {
            let v = a + (b - a) * ((m.x - line.left()) / line.width()).clamp(0.0, 1.0) as f64;
            let v = (v / row.step).round() * row.step;
            // Near the resting value it stays there.
            let near = (x(v) - from).abs() < 3.0;
            out = Some(if near { row.default } else { v.clamp(a, b) }).filter(|v| *v != value);
        }
    }
    if resp.double_clicked() {
        out = Some(row.default);
    }
    (out, resp)
}

/// Label, slider, typed value, keyframe diamond and reset.
pub fn param_row(ui: &mut Ui, row: &Row, a: &Anim) -> RowAction {
    let mut out = RowAction::default();
    let local = row.frame.unwrap_or(0);
    let value = a.at(local);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        ui.spacing_mut().interact_size.y = size::ROW;
        name(ui, row.label);
        let mut v = value;
        let room = ui.available_width() - 74.0;
        // An animated value outside the clip has no frame to put a key on.
        let on = !a.is_animated() || row.frame.is_some();
        let reach = reach(row).filter(|_| room > 118.0);
        if let Some(reach) = reach {
            let (new, r) = ui.add_enabled_ui(on, |ui| slide(ui, row, room - 61.0, value, reach)).inner;
            out.value = new;
            out.done |= r.drag_stopped() || r.clicked();
        }
        let width = if reach.is_some() { 58.0 } else { room.max(60.0) };
        let drag = egui::DragValue::new(&mut v)
            .speed(row.step)
            .range(row.range.0..=row.range.1)
            .fixed_decimals(decimals(row.step))
            .suffix(if row.unit.starts_with(char::is_alphabetic) { format!(" {}", row.unit) } else { row.unit.to_string() });
        let r = ui.add_enabled(on, |ui: &mut Ui| ui.add_sized([width, size::ROW - 1.0], drag)).named(row.label);
        if r.changed() && v != value {
            out.value = Some(v);
        }
        out.done |= r.drag_stopped() || r.lost_focus();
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
        let resp = resp.on_hover_text(tr(if row.frame.is_some() { "Add or remove a keyframe at the playhead. Right-click for the kind of movement." } else { KEY_BESIDE }));
        if resp.clicked() {
            out.toggle_key = row.frame.is_some();
            out.beside = row.frame.is_none();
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
    let (r, resp) = ui.allocate_exact_size(vec2(88.0, ui.spacing().interact_size.y.max(size::ROW)), Sense::hover());
    let g = fit_text(ui.painter(), text, FontId::proportional(12.0), th().dim, r.width());
    if g.elided {
        resp.on_hover_text(text);
    }
    ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, th().dim);
}

/// A section that folds; the body gets the full width.
pub fn section(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
    section_with(ui, title, true, |_| (), body);
}

/// The same with something at the right of its name.
pub fn section_with(ui: &mut Ui, title: &str, open: bool, right: impl FnOnce(&mut Ui), body: impl FnOnce(&mut Ui)) {
    let id = ui.make_persistent_id(("section", title));
    let mut state = egui::collapsing_header::CollapsingState::load_with_default_open(ui.ctx(), id, open);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
    let resp = ui.interact(r, id.with("head"), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, state.is_open(), format!("{title} section")));
    let c = if resp.hovered() { th().bright } else { th().text };
    draw_icon(ui.painter(), Rect::from_center_size(pos2(r.left() + 6.0, r.center().y), vec2(11.0, 11.0)), if state.is_open() { Icon::Down } else { Icon::Next }, th().dim);
    let g = ui.painter().layout_no_wrap(tr(title).into(), heavy(12.0), c);
    ui.painter().galley(pos2(r.left() + 18.0, r.center().y - g.size().y / 2.0), g, c);
    let side = Rect::from_min_max(pos2(r.center().x, r.top()), r.max);
    within(ui, r, egui::UiBuilder::new().max_rect(side).layout(egui::Layout::right_to_left(egui::Align::Center)), right);
    if resp.clicked() {
        state.toggle(ui);
    }
    state.show_body_unindented(ui, |ui| {
        ui.set_min_width(ui.available_width());
        body(ui);
        ui.add_space(6.0);
    });
    let y = ui.cursor().top();
    ui.painter().hline(r.x_range(), y, Stroke::new(1.0, th().line.gamma_multiply(0.8)));
    ui.add_space(3.0);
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
