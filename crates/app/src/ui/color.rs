// SPDX-License-Identifier: GPL-3.0-or-later
//! The Color page: wheels, adjustments, curves, scopes and a strip of the timeline's clips.

use super::inspector::{change, slot_row};
use super::widgets::*;
use crate::app::*;
use crate::theme::*;
use eframe::egui::{self, pos2, vec2, Align2, Color32, RichText, Rect, Sense, Shape, Stroke, StrokeKind, Ui};
use yc_core::ParamId::*;
use yc_core::*;
use yc_render::ScopeKind;

/// The clip that is graded: the selected one, else the top one under the playhead.
fn target(app: &App) -> Option<std::sync::Arc<Clip>> {
    if let Some((r, c)) = app.primary() {
        if r.kind == TrackKind::Video {
            return Some(c);
        }
    }
    let f = app.playhead();
    app.t().video.iter().rev().filter(|t| t.enabled).find_map(|t| t.clip_at(f)).cloned()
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

pub fn controls(app: &mut App, ui: &mut Ui) {
    let clip = target(app);
    let name = clip.as_ref().map_or("No clip under the playhead".to_string(), |c| c.name.clone());
    panel_title(ui, &format!("Primaries — {name}"), |ui| {
        if let Some(c) = &clip {
            if ui.button("Reset Grade").clicked() {
                change(app, "Reset Grade", &[c.id], false, |c| {
                    c.grade = Grade::default();
                });
            }
        }
    });
    let Some(clip) = clip else { return };
    let ids = [clip.id];
    let node = clip.grade.nodes.first().cloned().unwrap_or_else(|| GradeNode::new(1));
    let local = app.playhead().clamp(clip.start, clip.end() - 1) - clip.start;
    egui::ScrollArea::both().auto_shrink([false, false]).show(ui, |ui| {
        egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 14.0;
                for (title, ch, y, middle, scale) in [
                    ("Lift", [LiftR, LiftG, LiftB], LiftY, 0.0, 0.25),
                    ("Gamma", [GammaR, GammaG, GammaB], GammaY, 0.0, 0.3),
                    ("Gain", [GainR, GainG, GainB], GainY, 1.0, 0.6),
                    ("Offset", [OffsetR, OffsetG, OffsetB], OffsetY, 0.0, 0.25),
                ] {
                    ui.vertical(|ui| {
                        ui.set_width(138.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(title).strong());
                            let changed = ch.iter().chain([&y]).any(|p| node.params.anim(*p).is_some());
                            if changed && sized_icon(ui, Icon::Reset, false, "Reset", 16.0).clicked() {
                                change(app, &format!("Reset {title}"), &ids, false, |c| {
                                    ch.iter().chain([&y]).for_each(|p| c.grade.node_mut(0).params.reset(*p));
                                });
                            }
                        });
                        let now = ch.map(|p| node.params.at(p, local) as f32 - middle);
                        let (new, r) = wheel(ui, 132.0, position(now, scale), title);
                        if let Some(at) = new {
                            let b = balance(at, scale);
                            change(app, title, &ids, true, |c| {
                                ch.iter().zip(b).for_each(|(p, v)| c.grade.node_mut(0).params.set(*p, local, (v + middle) as f64));
                            });
                        }
                        if r.drag_stopped() || r.double_clicked() {
                            app.doc.commit();
                        }
                        // The master level under the wheel, and the numbers of each channel.
                        let i = y.info();
                        let mut v = node.params.at(y, local);
                        ui.spacing_mut().slider_width = 132.0;
                        let (lo, hi) = if title == "Gain" { (0.0, 2.0) } else { (-0.5, 0.5) };
                        let s = ui.add(egui::Slider::new(&mut v, lo..=hi).show_value(false).trailing_fill(false)).named(title);
                        let s = s.on_hover_text(format!("{title}: all channels"));
                        if s.changed() {
                            change(app, title, &ids, true, |c| c.grade.node_mut(0).params.set(y, local, v));
                        }
                        if s.double_clicked() {
                            app.doc.commit();
                            change(app, title, &ids, false, |c| c.grade.node_mut(0).params.reset(y));
                        }
                        if s.drag_stopped() {
                            app.doc.commit();
                        }
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 2.0;
                            ui.spacing_mut().interact_size.x = 30.0;
                            ui.spacing_mut().button_padding.x = 1.0;
                            let colors = [TEXT, DANGER, GOOD, ACCENT];
                            for (p, c) in [y].iter().chain(&ch).zip(colors) {
                                let mut v = node.params.at(*p, local);
                                ui.visuals_mut().override_text_color = Some(c);
                                let d = egui::DragValue::new(&mut v).speed(i.step).range(i.min..=i.max).fixed_decimals(2);
                                let r = ui.add_sized([31.0, 18.0], d).named(p.info().label);
                                if r.changed() {
                                    let live = ui.input(|i| i.pointer.any_down());
                                    change(app, title, &ids, live, |c| c.grade.node_mut(0).params.set(*p, local, v));
                                }
                                if r.drag_stopped() {
                                    app.doc.commit();
                                }
                            }
                        });
                    });
                }
                ui.vertical(|ui| {
                    ui.set_width(286.0);
                    ui.label(RichText::new("Adjust").strong());
                    for (p, l) in [
                        (Temperature, "Temp"),
                        (Tint, "Tint"),
                        (Contrast, "Contrast"),
                        (Pivot, "Pivot"),
                        (Saturation, "Saturation"),
                        (Hue, "Hue"),
                        (Shadows, "Shadows"),
                        (Highlights, "Highlights"),
                    ] {
                        slot_row(app, ui, &ids, &clip, Slot::Grade(0, p), l);
                    }
                });
                ui.vertical(|ui| curves(app, ui, &clip, &node));
            });
        });
    });
}

fn curves(app: &mut App, ui: &mut Ui, clip: &Clip, node: &GradeNode) {
    let names = ["Luma", "Red", "Green", "Blue"];
    let colors = [BRIGHT, DANGER, GOOD, ACCENT];
    ui.horizontal(|ui| {
        ui.label(RichText::new("Curves").strong());
        for (i, n) in names.iter().enumerate() {
            let t = RichText::new(*n).size(11.0).color(if app.curve_channel == i { colors[i] } else { DIM });
            if ui.selectable_label(app.curve_channel == i, t).clicked() {
                app.curve_channel = i;
            }
        }
        if !node.curves[app.curve_channel].is_identity() && sized_icon(ui, Icon::Reset, false, "Reset the curve", 16.0).clicked() {
            let k = app.curve_channel;
            change(app, "Reset Curve", &[clip.id], false, |c| c.grade.node_mut(0).curves[k] = Default::default());
        }
    });
    let k = app.curve_channel;
    let (r, resp) = ui.allocate_exact_size(vec2(270.0, 196.0), Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, "Curve"));
    let p = ui.painter().with_clip_rect(r.expand(1.0));
    p.rect(r, 3.0, FIELD, Stroke::new(1.0, Color32::from_gray(56)), StrokeKind::Inside);
    for i in 1..4 {
        let s = Stroke::new(1.0, Color32::from_gray(40));
        p.vline(r.left() + r.width() * i as f32 / 4.0, r.y_range(), s);
        p.hline(r.x_range(), r.top() + r.height() * i as f32 / 4.0, s);
    }
    let to = |q: (f32, f32)| pos2(r.left() + q.0 * r.width(), r.bottom() - q.1 * r.height());
    let from = |q: egui::Pos2| ((q.x - r.left()) / r.width(), (r.bottom() - q.y) / r.height());
    for i in (0..4).filter(|i| *i != k && !node.curves[*i].is_identity()).chain([k]) {
        let pts = (0..=90).map(|x| to((x as f32 / 90.0, node.curves[i].eval(x as f32 / 90.0)))).collect();
        p.add(Shape::line(pts, Stroke::new(if i == k { 1.8 } else { 1.0 }, colors[i].gamma_multiply(if i == k { 1.0 } else { 0.4 }))));
    }
    let curve = &node.curves[k];
    let mouse = resp.interact_pointer_pos().or(resp.hover_pos());
    let near = mouse.and_then(|m| {
        let d = curve.points.iter().map(|q| to(*q).distance(m)).enumerate().min_by(|a, b| a.1.total_cmp(&b.1))?;
        (d.1 < 9.0).then_some(d.0)
    });
    for (i, q) in curve.points.iter().enumerate() {
        p.circle(to(*q), 4.0, if near == Some(i) { colors[k] } else { FIELD }, Stroke::new(1.5, colors[k]));
    }
    let held = resp.id.with("held");
    if resp.drag_started() {
        // A press on the line makes a point there.
        let m = ui.input(|i| i.pointer.press_origin()).unwrap_or_default();
        let near = curve.points.iter().position(|q| to(*q).distance(m) < 9.0);
        let (x, y) = from(m);
        let index = near.unwrap_or_else(|| curve.points.partition_point(|q| q.0 < x));
        app.doc.begin("Edit Curve");
        if near.is_none() {
            change(app, "Edit Curve", &[clip.id], true, |c| {
                c.grade.node_mut(0).curves[k].insert(x, y);
            });
        }
        ui.data_mut(|d| d.insert_temp(held, index));
    } else if resp.dragged() {
        if let (Some(m), Some(i)) = (resp.interact_pointer_pos(), ui.data(|d| d.get_temp::<usize>(held))) {
            let (x, y) = from(m);
            change(app, "Edit Curve", &[clip.id], true, |c| {
                if i < c.grade.node_mut(0).curves[k].points.len() {
                    c.grade.node_mut(0).curves[k].move_point(i, x, y);
                }
            });
        }
    }
    if resp.drag_stopped() {
        app.doc.commit();
    }
    if let (true, Some(i)) = (resp.secondary_clicked() || resp.double_clicked(), near) {
        change(app, "Remove Curve Point", &[clip.id], false, |c| c.grade.node_mut(0).curves[k].remove(i));
    }
    ui.label(RichText::new("Drag the line to bend it, right-click a point to remove it").color(DIM).small());
}

pub fn scopes(app: &mut App, ui: &mut Ui) {
    panel_title(ui, "Scopes", |ui| {
        for k in ScopeKind::ALL.into_iter().rev() {
            if ui.selectable_label(app.scopes == k, RichText::new(k.label()).size(11.0)).clicked() {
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
    } else if kind != ScopeKind::Histogram {
        for i in 0..=4 {
            let y = r.bottom() - r.height() * i as f32 / 4.0;
            p.hline(r.x_range(), y, grid);
            label_at(p, pos2(r.left() + 3.0, y), if i == 4 { Align2::LEFT_TOP } else { Align2::LEFT_BOTTOM }, &format!("{}", i * 25), 9.5, DIM);
        }
    }
}

/// Every video clip in time order; a click goes to it.
pub fn clip_strip(app: &mut App, ui: &mut Ui) {
    let current = target(app).map(|c| c.id);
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
                        label_at(ui.painter(), pic.center(), Align2::CENTER_CENTER, &c.name, 11.0, DIM);
                    }
                }
                let graded = c.is_graded();
                let label = format!("{:02}  V{}", n + 1, track + 1);
                label_at(ui.painter(), r.min + vec2(4.0, 8.0), Align2::LEFT_CENTER, &label, 10.5, if on { BRIGHT } else { DIM });
                if graded {
                    ui.painter().circle_filled(pos2(r.right() - 9.0, r.top() + 8.0), 3.5, SELECTED);
                }
                outline(ui.painter(), pic, if on { SELECTED } else if resp.hovered() { DIM } else { LINE }, if on { 2.0 } else { 1.0 });
                if resp.clicked() {
                    app.pick = Pick::Clips(vec![c.id]);
                    let f = app.playhead();
                    if !c.contains(f) {
                        app.go(c.start);
                    }
                }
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
