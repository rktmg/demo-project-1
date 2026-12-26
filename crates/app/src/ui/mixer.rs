// SPDX-License-Identifier: GPL-3.0-or-later
//! The Audio page's mixer: a strip per track and one for the sum.

use super::widgets::*;
use crate::app::*;
use crate::theme::*;
use eframe::egui::{self, pos2, vec2, Align2, Color32, Rect, RichText, Sense, Stroke, Ui};
use yc_core::*;

/// Fader travel: 0 dB at three quarters, more room for the levels people use.
fn to_pos(db: f64) -> f32 {
    if db >= 0.0 {
        0.75 + 0.25 * (db / 12.0).min(1.0) as f32
    } else {
        0.75 * 10f64.powf(db / 36.0).max(0.0) as f32
    }
}

fn from_pos(p: f32) -> f64 {
    let p = p.clamp(0.0, 1.0) as f64;
    if p >= 0.75 {
        (p - 0.75) / 0.25 * 12.0
    } else if p < 0.004 {
        -96.0
    } else {
        (36.0 * (p / 0.75).log10()).max(-96.0)
    }
}

pub fn show(app: &mut App, ui: &mut Ui) {
    panel_title(ui, "Mixer", |_| {});
    let levels = app.player.levels();
    let playing = app.player.is_playing();
    egui::ScrollArea::horizontal().auto_shrink([false, false]).show(ui, |ui| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.add_space(6.0);
            for i in 0..app.t().audio.len() {
                strip(app, ui, Some(i), levels.tracks.get(i).copied().unwrap_or_default(), playing);
            }
            ui.add_space(10.0);
            strip(app, ui, None, levels.master, playing);
        });
    });
}

fn strip(app: &mut App, ui: &mut Ui, track: Option<usize>, level: [f32; 2], playing: bool) {
    let (name, db, pan, muted, solo) = match track {
        Some(i) => {
            let t = &app.t().audio[i];
            (app.t().track_name(TrackRef::audio(i)), t.gain_db, t.pan, t.muted, t.solo)
        }
        None => ("Main".into(), app.t().master_db, 0.0, false, false),
    };
    let set = |app: &mut App, name: &str, live: bool, f: &dyn Fn(&mut Timeline)| {
        if live {
            app.doc.begin(name);
            let now = app.doc.project().clone();
            let _ = app.doc.update(|p| {
                *p = (*now).clone();
                f(p.timeline_mut());
                Ok(())
            });
        } else {
            app.doc.commit();
            app.edit(name, |t| {
                f(t);
                Ok(())
            });
        }
    };
    egui::Frame::new().fill(HEADER).corner_radius(5.0).inner_margin(6.0).show(ui, |ui| {
        ui.push_id(track, |ui| {
            ui.vertical(|ui| {
                ui.set_width(84.0);
                let c = if track.is_some() { TEXT } else { BRIGHT };
                ui.add(egui::Label::new(RichText::new(name).color(c).strong().size(11.5)).truncate());
                if let Some(i) = track {
                    let mut p = pan * 100.0;
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Pan").color(DIM).small());
                        let r = ui.add_sized([52.0, 17.0], egui::DragValue::new(&mut p).speed(0.5).range(-100.0..=100.0).fixed_decimals(0)).named("Pan");
                        if r.changed() {
                            let live = ui.input(|i| i.pointer.any_down());
                            set(app, "Pan", live, &|t| t.audio[i].pan = p / 100.0);
                        }
                        if r.drag_stopped() {
                            app.doc.commit();
                        }
                    });
                    ui.horizontal(|ui| {
                        for (l, on, c, tip) in [("M", muted, DANGER, "Mute"), ("S", solo, SELECTED, "Solo")] {
                            let t = RichText::new(l).strong().size(11.5).color(if on { Color32::BLACK } else { DIM });
                            let b = egui::Button::new(t).fill(if on { c } else { FIELD });
                            if ui.add_sized([38.0, 18.0], b).on_hover_text(tip).clicked() {
                                set(app, tip, false, &|t| {
                                    let t = &mut t.audio[i];
                                    if l == "M" { t.muted = !t.muted } else { t.solo = !t.solo }
                                });
                            }
                        }
                    });
                } else {
                    ui.add_space(49.0);
                }
                let h = (ui.available_height() - 24.0).clamp(60.0, 420.0);
                let (r, resp) = ui.allocate_exact_size(vec2(84.0, h), Sense::click_and_drag());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, "Fader"));
                let slot = Rect::from_min_max(r.min + vec2(0.0, 8.0), r.max - vec2(0.0, 8.0));
                let y = |db: f64| slot.bottom() - slot.height() * to_pos(db);
                let p = ui.painter();
                p.vline(r.left() + 40.0, slot.y_range(), Stroke::new(3.0, LINE));
                for m in [12.0, 6.0, 0.0, -6.0, -12.0, -24.0, -40.0, -96.0] {
                    let t = if m <= -96.0 { "∞".into() } else { format!("{m:.0}") };
                    label_at(p, pos2(r.left() + 20.0, y(m)), Align2::RIGHT_CENTER, &t, 9.0, if m == 0.0 { TEXT } else { DIM });
                    p.hline(r.left() + 24.0..=r.left() + 30.0, y(m), Stroke::new(1.0, Color32::from_gray(70)));
                }
                // Meters hold their highest value for a moment and fall slowly.
                let id = ui.scope_id().with("peak");
                let mut peak: [f32; 2] = ui.data(|d| d.get_temp(id)).unwrap_or_default();
                let fall = ui.input(|i| i.stable_dt).min(0.1) * 26.0;
                for ch in 0..2 {
                    let old = 20.0 * peak[ch].max(1e-6).log10() - fall;
                    peak[ch] = level[ch].max(10f32.powf(old / 20.0));
                    let x = r.left() + 58.0 + ch as f32 * 11.0;
                    let bar = Rect::from_x_y_ranges(x..=x + 8.0, slot.y_range());
                    p.rect_filled(bar, 1.0, FIELD);
                    let v = 20.0 * peak[ch].max(1e-6).log10() as f64;
                    if v > -60.0 {
                        let top = y(v);
                        for (lo, hi, c) in [(-96.0, -12.0, GOOD), (-12.0, -3.0, SELECTED), (-3.0, 24.0, DANGER)] {
                            let (a, b) = (y(lo), y(hi).max(top));
                            if a > b {
                                p.rect_filled(Rect::from_x_y_ranges(x..=x + 8.0, b..=a), 0.0, c);
                            }
                        }
                    }
                }
                ui.data_mut(|d| d.insert_temp(id, peak));
                if playing || peak.iter().any(|p| *p > 0.002) {
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
                }
                let knob = Rect::from_center_size(pos2(r.left() + 40.0, y(db)), vec2(24.0, 12.0));
                p.rect(knob, 3.0, if resp.dragged() { ACCENT } else { Color32::from_gray(120) }, Stroke::new(1.0, LINE), egui::StrokeKind::Outside);
                p.hline(knob.x_range(), knob.center().y, Stroke::new(1.0, Color32::BLACK));
                let label = if track.is_some() { "Track Level" } else { "Main Level" };
                let write = |t: &mut Timeline, v: f64| match track {
                    Some(i) => t.audio[i].gain_db = v,
                    None => t.master_db = v,
                };
                if resp.drag_started() {
                    ui.data_mut(|d| d.insert_temp(id.with("from"), to_pos(db)));
                }
                if resp.dragged() {
                    // The position is kept apart from the value, so small moves add up.
                    let k = if ui.input(|i| i.modifiers.shift) { 0.2 } else { 1.0 };
                    let at: f32 = ui.data(|d| d.get_temp(id.with("from"))).unwrap_or(to_pos(db));
                    let at = at - resp.drag_delta().y / slot.height() * k;
                    ui.data_mut(|d| d.insert_temp(id.with("from"), at));
                    let v = (from_pos(at) * 10.0).round() / 10.0;
                    set(app, label, true, &|t| write(t, v));
                }
                if resp.drag_stopped() {
                    app.doc.commit();
                }
                if resp.double_clicked() {
                    set(app, label, false, &|t| write(t, 0.0));
                }
                let text = if db <= -96.0 { "−∞ dB".into() } else { format!("{db:+.1} dB") };
                ui.vertical_centered(|ui| ui.label(RichText::new(text).size(11.0)));
            });
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fader_positions_and_levels_agree() {
        for db in [-96.0, -60.0, -40.0, -12.0, -3.0, 0.0, 4.0, 12.0] {
            assert!((from_pos(to_pos(db)) - db).abs() < 0.3, "{db}: {}", from_pos(to_pos(db)));
        }
    }
}
