// SPDX-License-Identifier: GPL-3.0-or-later
//! The Audio page's mixer: a strip for every track and bus, one for the sum, and the loudness.

use super::inspector::{change_timeline, settle};
use super::widgets::*;
use crate::app::*;
use crate::lang::tr;
use crate::sound::Owner;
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
    let recording = app.is_recording();
    panel_title(ui, "Mixer", |ui| {
        if ui.button(tr("Add Bus")).on_hover_text(tr("A bus sums tracks, so they share a fader and effects")).clicked() {
            let n = app.t().buses.len() + 1;
            change_timeline(app, "Add Bus", false, |t| _ = t.add_bus(format!("Bus {n}")));
        }
        let text = RichText::new(tr(if recording { "Stop Recording" } else { "Record" })).color(if recording { th().bright } else { th().text });
        let b = egui::Button::new(text).fill(if recording { th().danger } else { th().field });
        if ui.add(b).on_hover_text(tr("Records the microphone onto the armed track, from the playhead on")).clicked() {
            app.toggle_record();
        }
        ui.checkbox(&mut app.sound.show_curves, tr("Automation curves"));
    });
    let levels = app.player.levels();
    let h = ui.available_height();
    egui::ScrollArea::horizontal().auto_shrink([false, false]).show(ui, |ui| {
        ui.horizontal_top(|ui| {
            ui.set_height(h - 12.0);
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.add_space(6.0);
            for i in 0..app.t().audio.len() {
                let Some(id) = app.t().audio.get(i).map(|t| t.id) else { break };
                strip(app, ui, Owner::Track(id), levels.tracks.get(i).copied().unwrap_or_default());
            }
            for i in 0..app.t().buses.len() {
                let Some(id) = app.t().buses.get(i).map(|b| b.id) else { break };
                strip(app, ui, Owner::Bus(id), levels.buses.get(i).copied().unwrap_or_default());
            }
            ui.add_space(8.0);
            strip(app, ui, Owner::Main, levels.master);
            loudness(app, ui);
        });
    });
    settle(app, ui);
}

const WIDTH: f32 = 108.0;

fn strip(app: &mut App, ui: &mut Ui, owner: Owner, mut level: [f32; 2]) {
    let name = owner.name(app.t());
    let index = match owner {
        Owner::Track(id) => app.t().audio.iter().position(|t| t.id == id),
        Owner::Bus(id) => app.t().buses.iter().position(|b| b.id == id),
        _ => None,
    };
    let (muted, solo) = match (owner, index) {
        (Owner::Track(_), Some(i)) => (app.t().audio[i].muted, app.t().audio[i].solo),
        (Owner::Bus(_), Some(i)) => (app.t().buses[i].muted, app.t().buses[i].solo),
        _ => (false, false),
    };
    let armed = matches!(owner, Owner::Track(_)) && index.is_some_and(|i| app.t().audio[i].armed);
    if armed && app.is_recording() {
        level = [app.sound.input; 2];
    }
    let now = app.playhead();
    let (fader, pan0) = owner.level(app.t());
    let db = (fader + owner.curve(app.t(), Auto::Volume).map_or(0.0, |a| a.at(now))).max(-96.0);
    let pan = (pan0 + owner.curve(app.t(), Auto::Pan).map_or(0.0, |a| a.at(now))).clamp(-1.0, 1.0);
    let head = match owner {
        Owner::Track(_) => th().clip_audio,
        Owner::Bus(_) => th().clip_adjust,
        _ => th().accent_dark,
    };
    egui::Frame::new().fill(th().header).corner_radius(5.0).inner_margin(6.0).show(ui, |ui| {
        ui.push_id(owner, |ui| {
            ui.vertical(|ui| {
                ui.set_width(WIDTH);
                ui.spacing_mut().item_spacing.y = 3.0;
                // Only the name of a bus can be changed here.
                let bus = matches!(owner, Owner::Bus(_));
                let (r, resp) = ui.allocate_exact_size(vec2(WIDTH, 18.0), if bus { Sense::click() } else { Sense::hover() });
                resp.widget_info(|| egui::WidgetInfo::labeled(if bus { egui::Role::Button } else { egui::Role::Label }, true, format!("Strip {name}")));
                ui.painter().rect_filled(r, 3.0, head);
                let g = fit_text(ui.painter(), &name, egui::FontId::proportional(11.5), th().bright, WIDTH - 10.0);
                ui.painter().galley(pos2(r.left() + 5.0, r.center().y - g.size().y / 2.0), g, th().bright);
                if let Owner::Bus(id) = owner {
                    if resp.double_clicked() {
                        app.dialog = Some(Dialog::Rename(Renaming::Bus(id), name.clone()));
                    }
                    resp.context_menu(|ui| {
                        if ui.button(tr("Rename…")).clicked() {
                            app.dialog = Some(Dialog::Rename(Renaming::Bus(id), name.clone()));
                            ui.close();
                        }
                        if ui.button(tr("Delete Bus")).clicked() {
                            change_timeline(app, "Delete Bus", false, |t| t.remove_bus(id));
                            ui.close();
                        }
                    });
                }
                output(app, ui, owner, index);
                // Effects and sends share what room there is above the fader.
                let room = (ui.available_height() - 250.0).clamp(46.0, 190.0);
                egui::Frame::new().fill(th().panel).corner_radius(3.0).inner_margin(3.0).show(ui, |ui| {
                    ui.set_width(WIDTH - 6.0);
                    ui.set_height(room);
                    egui::ScrollArea::vertical().id_salt("chain").auto_shrink([false, false]).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        super::rack::list(app, ui, owner);
                        ui.menu_button(RichText::new(format!("＋ {}", tr("Effect"))).size(10.5).color(th().dim), |ui| super::rack::add_menu(app, ui, owner));
                        if let (Owner::Track(_), Some(i)) = (owner, index) {
                            sends(app, ui, i);
                        }
                    });
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    if owner == Owner::Main {
                        ui.add_space(1.0);
                        ui.allocate_exact_size(vec2(1.0, 26.0), Sense::hover());
                    } else {
                        let (r, resp) = ui.allocate_exact_size(vec2(26.0, 26.0), Sense::click_and_drag());
                        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, "Pan"));
                        knob(ui, r, pan as f32, resp.hovered() || resp.dragged());
                        let text = if pan.abs() < 0.005 { "C".into() } else { format!("{}{:.0}", if pan < 0.0 { "L" } else { "R" }, pan.abs() * 100.0) };
                        ui.label(RichText::new(text).size(10.5).color(th().dim));
                        if resp.dragged() {
                            let d = resp.drag_delta();
                            let v = (pan + (d.x - d.y) as f64 * 0.01).clamp(-1.0, 1.0);
                            if d != egui::Vec2::ZERO {
                                app.move_strip(owner, Auto::Pan, v, true);
                            }
                        }
                        if resp.drag_stopped() {
                            app.end_writing(owner, Auto::Pan);
                        }
                        if resp.double_clicked() {
                            app.move_strip(owner, Auto::Pan, 0.0, false);
                        }
                        resp.on_hover_text(tr("Pan: drag to move, double-click for the middle"));
                    }
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    let mut buttons = vec![("M", muted, th().danger, "Mute"), ("S", solo, th().selected, "Solo")];
                    if matches!(owner, Owner::Track(_)) {
                        buttons.push(("R", armed, th().danger, "Arm for recording"));
                    }
                    if owner == Owner::Main {
                        buttons.clear();
                    }
                    let writes = app.sound.write.contains(&owner.id());
                    buttons.push(("A", writes, th().accent, "Write automation: moving the fader or pan while it plays is recorded"));
                    let w = (WIDTH - 3.0 * (buttons.len() - 1) as f32) / buttons.len() as f32;
                    for (l, on, c, tip) in buttons {
                        let t = RichText::new(l).strong().size(11.0).color(if on { Color32::BLACK } else { th().dim });
                        let b = egui::Button::new(t).fill(if on { c } else { th().field });
                        if !ui.add_sized([w, 18.0], b).on_hover_text(tr(tip)).clicked() {
                            continue;
                        }
                        if l == "A" {
                            if !app.sound.write.remove(&owner.id()) {
                                app.sound.write.insert(owner.id());
                                app.sound.show_curves = true;
                            }
                            continue;
                        }
                        change_timeline(app, tip, false, |t| match (owner, index) {
                            (Owner::Track(_), Some(i)) => match l {
                                "M" => t.audio[i].muted = !muted,
                                "S" => t.audio[i].solo = !solo,
                                // One microphone: one armed track.
                                _ => t.audio.iter_mut().enumerate().for_each(|(k, t)| t.armed = k == i && !armed),
                            },
                            (Owner::Bus(_), Some(i)) => {
                                if l == "M" { t.buses[i].muted = !muted } else { t.buses[i].solo = !solo }
                            }
                            _ => {}
                        });
                    }
                });
                fader_and_meter(app, ui, owner, db, level);
            });
        });
    });
}

/// Where a track's sound goes.
fn output(app: &mut App, ui: &mut Ui, owner: Owner, index: Option<usize>) {
    let (Owner::Track(_), Some(i)) = (owner, index) else {
        ui.allocate_exact_size(vec2(WIDTH, 18.0), Sense::hover());
        return;
    };
    let t = app.t();
    let was = t.audio[i].output;
    let buses: Vec<(Id, String)> = t.buses.iter().map(|b| (b.id, b.name.clone())).collect();
    let shown = was.and_then(|o| buses.iter().find(|b| b.0 == o)).map_or(tr("Main").to_string(), |b| b.1.clone());
    let mut to = was;
    egui::ComboBox::from_id_salt("output").selected_text(RichText::new(format!("→ {shown}")).size(10.5)).width(WIDTH).show_ui(ui, |ui| {
        ui.selectable_value(&mut to, None, tr("Main"));
        for (id, name) in &buses {
            ui.selectable_value(&mut to, Some(*id), name);
        }
    }).response.named("Output");
    if to != was {
        change_timeline(app, "Track Output", false, |t| t.audio[i].output = to);
    }
}

/// Copies of a track's sound into buses.
fn sends(app: &mut App, ui: &mut Ui, i: usize) {
    let t = app.t();
    let buses: Vec<(Id, String)> = t.buses.iter().map(|b| (b.id, b.name.clone())).collect();
    let list = t.audio[i].sends.clone();
    let free: Vec<_> = buses.iter().filter(|b| !list.iter().any(|s| s.bus == b.0)).collect();
    for (k, s) in list.iter().enumerate() {
        let Some(name) = buses.iter().find(|b| b.0 == s.bus).map(|b| &b.1) else { continue };
        ui.push_id(("send", k), |ui| {
            let mut v = s.db;
            let e = egui::DragValue::new(&mut v).speed(0.2).range(-96.0..=12.0).fixed_decimals(1).prefix(format!("{name}{}  ", if s.pre { " ᴘʀᴇ" } else { "" }));
            let r = ui.add_sized([ui.available_width(), 18.0], e).named(&format!("Send to {name}"));
            if r.changed() {
                let live = ui.input(|i| i.pointer.any_down());
                change_timeline(app, "Send Level", live, |t| t.audio[i].sends[k].db = v);
            }
            r.context_menu(|ui| {
                let mut pre = s.pre;
                if ui.checkbox(&mut pre, tr("Before the fader")).changed() {
                    change_timeline(app, "Send", false, |t| t.audio[i].sends[k].pre = pre);
                    ui.close();
                }
                if ui.button(tr("Remove")).clicked() {
                    change_timeline(app, "Remove Send", false, |t| drop(t.audio[i].sends.remove(k)));
                    ui.close();
                }
            });
        });
    }
    if !free.is_empty() {
        ui.menu_button(RichText::new(format!("＋ {}", tr("Send"))).size(10.5).color(th().dim), |ui| {
            for (id, name) in free {
                if ui.button(name).clicked() {
                    change_timeline(app, "Add Send", false, |t| t.audio[i].sends.push(BusSend { bus: *id, db: -12.0, pre: false }));
                    ui.close();
                }
            }
        });
    }
}

/// A knob for values from -1 to 1.
fn knob(ui: &Ui, r: Rect, v: f32, hot: bool) {
    let p = ui.painter();
    let (c, rad) = (r.center(), r.width() / 2.0 - 1.0);
    p.circle(c, rad - 3.0, th().field, Stroke::new(1.0, if hot { th().accent } else { th().gray(80) }));
    let at = |v: f32, k: f32| {
        let a = (v * 135.0 - 90.0).to_radians();
        c + vec2(a.cos(), a.sin()) * rad * k
    };
    let n = 16;
    let arc: Vec<_> = (0..=n).map(|i| at(v * i as f32 / n as f32, 0.96)).collect();
    p.add(egui::Shape::line(arc, Stroke::new(2.0, th().accent)));
    p.line_segment([at(v, 0.3), at(v, 0.75)], Stroke::new(2.0, th().bright));
}

fn fader_and_meter(app: &mut App, ui: &mut Ui, owner: Owner, db: f64, level: [f32; 2]) {
    let h = (ui.available_height() - 20.0).clamp(70.0, 420.0);
    let (r, resp) = ui.allocate_exact_size(vec2(WIDTH, h), Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, "Fader"));
    let slot = Rect::from_min_max(r.min + vec2(0.0, 8.0), r.max - vec2(0.0, 8.0));
    let y = |db: f64| slot.bottom() - slot.height() * to_pos(db);
    let p = ui.painter();
    let mid = r.left() + 46.0;
    p.vline(mid, slot.y_range(), Stroke::new(3.0, th().line));
    for m in [12.0, 6.0, 0.0, -6.0, -12.0, -24.0, -40.0, -96.0] {
        let t = if m <= -96.0 { "∞".into() } else { format!("{m:.0}") };
        label_at(p, pos2(r.left() + 22.0, y(m)), Align2::RIGHT_CENTER, &t, 9.0, if m == 0.0 { th().text } else { th().dim });
        p.hline(r.left() + 26.0..=r.left() + 33.0, y(m), Stroke::new(1.0, th().gray(70)));
    }
    // Meters hold their highest value for a moment and fall slowly.
    let id = ui.scope_id().with("peak");
    let (mut peak, mut hold): ([f32; 2], [(f32, f64); 2]) = ui.data(|d| d.get_temp(id)).unwrap_or_default();
    let (dt, time) = ui.input(|i| (i.stable_dt.min(0.1), i.time));
    for ch in 0..2 {
        let old = 20.0 * peak[ch].max(1e-6).log10() - dt * 26.0;
        peak[ch] = level[ch].max(10f32.powf(old / 20.0));
        if level[ch] >= hold[ch].0 || time - hold[ch].1 > 1.5 {
            hold[ch] = (level[ch], time);
        }
        let x = r.left() + 72.0 + ch as f32 * 13.0;
        let bar = Rect::from_x_y_ranges(x..=x + 10.0, slot.y_range());
        p.rect_filled(bar, 1.0, th().field);
        let v = 20.0 * peak[ch].max(1e-6).log10() as f64;
        if v > -60.0 {
            let top = y(v);
            for (lo, hi, c) in [(-96.0, -12.0, th().good), (-12.0, -3.0, th().selected), (-3.0, 24.0, th().danger)] {
                let (a, b) = (y(lo), y(hi).max(top));
                if a > b {
                    p.rect_filled(Rect::from_x_y_ranges(x..=x + 10.0, b..=a), 0.0, c);
                }
            }
        }
        let top = 20.0 * hold[ch].0.max(1e-6).log10() as f64;
        if top > -60.0 {
            p.hline(x..=x + 10.0, y(top), Stroke::new(1.5, if top > 0.0 { th().danger } else { th().bright }));
        }
    }
    ui.data_mut(|d| d.insert_temp(id, (peak, hold)));
    if app.player.is_playing() || peak.iter().any(|p| *p > 0.002) {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(30));
    }
    let cap = Rect::from_center_size(pos2(mid, y(db)), vec2(26.0, 13.0));
    p.rect(cap, 3.0, if resp.dragged() { th().accent } else { th().gray(125) }, Stroke::new(1.0, th().line), egui::StrokeKind::Outside);
    p.hline(cap.x_range(), cap.center().y, Stroke::new(1.0, Color32::BLACK));
    let from = id.with("from");
    if resp.drag_started() {
        ui.data_mut(|d| d.insert_temp(from, to_pos(db)));
    }
    if resp.dragged() {
        // The position is kept apart from the value, so small moves add up.
        let k = if ui.input(|i| i.modifiers.shift) { 0.2 } else { 1.0 };
        let was: f32 = ui.data(|d| d.get_temp(from)).unwrap_or(to_pos(db));
        let at = was - resp.drag_delta().y / slot.height() * k;
        ui.data_mut(|d| d.insert_temp(from, at));
        let v = (from_pos(at) * 10.0).round() / 10.0;
        // While automation is written, holding still counts as well.
        if v != (db * 10.0).round() / 10.0 || app.sound.write.contains(&owner.id()) && app.player.is_playing() {
            app.move_strip(owner, Auto::Volume, v, true);
        }
    }
    if resp.drag_stopped() {
        app.end_writing(owner, Auto::Volume);
    }
    if resp.double_clicked() {
        app.move_strip(owner, Auto::Volume, 0.0, false);
    }
    resp.context_menu(|ui| {
        for (k, name) in [(Auto::Volume, "Remove Volume Automation"), (Auto::Pan, "Remove Pan Automation")] {
            let has = owner.curve(app.t(), k).is_some();
            if ui.add_enabled(has, egui::Button::new(tr(name))).clicked() {
                change_timeline(app, name, false, |t| {
                    if let Some(a) = owner.automation(t) {
                        a.remove(&k);
                    }
                });
                ui.close();
            }
        }
    });
    let text = if db <= -96.0 { "−∞ dB".into() } else { format!("{db:+.1} dB") };
    let moves = owner.curve(app.t(), Auto::Volume).is_some();
    ui.vertical_centered(|ui| ui.label(RichText::new(text).size(11.0).color(if moves { th().accent } else { th().text })));
}

/// Loudness of what was played since the last start.
fn loudness(app: &mut App, ui: &mut Ui) {
    let r = app.player.loudness();
    let show = |v: f64| if v <= -70.0 { "−∞".into() } else { format!("{v:.1}").replace('-', "−") };
    let target = app.sound.target;
    let paint = |v: f64| if v <= -70.0 { th().dim } else if target == 0.0 || (v - target).abs() <= 1.0 { th().good } else { th().selected };
    egui::Frame::new().fill(th().header).corner_radius(5.0).inner_margin(8.0).show(ui, |ui| {
        ui.vertical(|ui| {
            ui.set_width(168.0);
            ui.label(RichText::new(tr("Loudness")).strong().color(th().bright));
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new(show(r.integrated)).size(27.0).color(paint(r.integrated)));
                ui.label(RichText::new(tr("LUFS")).color(th().dim));
            });
            ui.label(RichText::new(tr("Integrated, since playing began")).size(10.0).color(th().dim));
            ui.add_space(4.0);
            for (name, v, unit) in [("Short-term", r.short, "LUFS"), ("Momentary", r.momentary, "LUFS"), ("True peak", r.peak, "dBTP")] {
                ui.horizontal(|ui| {
                    super::widgets::name(ui, name);
                    let c = if name == "True peak" && v > -1.0 { th().danger } else { th().text };
                    ui.label(RichText::new(show(v)).color(c));
                    ui.label(RichText::new(unit).size(10.0).color(th().dim));
                });
            }
            ui.horizontal(|ui| {
                super::widgets::name(ui, "Range");
                ui.label(format!("{:.1}", r.range));
                ui.label(RichText::new(tr("LU")).size(10.0).color(th().dim));
            });
            // The last 3 seconds against the target.
            let (b, _) = ui.allocate_exact_size(vec2(168.0, 12.0), Sense::hover());
            let x = |v: f64| b.left() + b.width() * (((v + 41.0) / 41.0).clamp(0.0, 1.0)) as f32;
            ui.painter().rect_filled(b, 2.0, th().field);
            ui.painter().rect_filled(Rect::from_min_max(b.min, pos2(x(r.momentary), b.max.y)), 2.0, paint(r.momentary));
            if target != 0.0 {
                ui.painter().vline(x(target), b.y_range(), Stroke::new(1.5, th().bright));
            }
            ui.add_space(4.0);
            let names = [(0.0, "No target"), (-14.0, "Streaming −14"), (-16.0, "Podcast −16"), (-23.0, "EBU R 128 −23"), (-24.0, "ATSC A/85 −24")];
            let shown = names.iter().find(|n| n.0 == target).map_or("", |n| n.1);
            egui::ComboBox::from_id_salt("target").selected_text(tr(shown)).width(150.0).show_ui(ui, |ui| {
                for (v, n) in names {
                    ui.selectable_value(&mut app.sound.target, v, tr(n));
                }
            }).response.named("Loudness target");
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
