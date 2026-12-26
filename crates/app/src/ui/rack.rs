// SPDX-License-Identifier: GPL-3.0-or-later
//! Chains of sound effects: the short list on a strip or clip, and the window with the
//! settings of one effect.

use super::inspector::{change_timeline, number_row, settle, Span};
use super::widgets::*;
use crate::app::*;
use crate::lang::tr;
use crate::sound::Owner;
use crate::theme::*;
use eframe::egui::{self, pos2, vec2, Align2, Color32, Pos2, Rect, RichText, Sense, Shape, Stroke, Ui};
use yc_core::audiofx::presets;
use yc_core::*;
use yc_render::dsp::{bands, Biquad};

/// Adds effects, by family, with their ready-made settings.
pub fn add_menu(app: &mut App, ui: &mut Ui, owner: Owner) {
    let add = |app: &mut App, f: AudioFx| {
        let name = format!("Add {}", f.name());
        change_timeline(app, &name, false, |t| {
            if let Some(c) = owner.chain_mut(t) {
                c.push(f.clone());
            }
        });
        let n = owner.chain(app.t()).map_or(0, |c| c.len());
        app.sound.editor = Some((owner, n.saturating_sub(1)));
    };
    for (group, kinds) in AudioFxKind::GROUPS {
        ui.menu_button(tr(group), |ui| {
            for k in *kinds {
                let list = presets(*k);
                if list.is_empty() {
                    if ui.button(tr(k.label())).clicked() {
                        add(app, AudioFx::new(*k));
                        ui.close();
                    }
                    continue;
                }
                ui.menu_button(tr(k.label()), |ui| {
                    if ui.button(tr("Default")).clicked() {
                        add(app, AudioFx::new(*k));
                        ui.close();
                    }
                    for (name, set) in list {
                        if ui.button(tr(name)).clicked() {
                            add(app, AudioFx::with(*k, set));
                            ui.close();
                        }
                    }
                });
            }
        });
    }
    let found = app.plugins();
    if !found.is_empty() {
        ui.menu_button(tr("Plug-ins"), |ui| {
            for f in found {
                if ui.button(&f.name).on_hover_text(&f.vendor).clicked() {
                    add(app, AudioFx::plugin(PluginRef { path: f.path, id: f.id, name: f.name, values: Default::default(), state: String::new() }));
                    ui.close();
                }
            }
        });
    }
}

/// The knobs of a plug-in.
fn knobs(app: &mut App, ui: &mut Ui, owner: Owner, i: usize, r: &PluginRef) {
    let key = (r.path.clone(), r.id.clone());
    let list = app.plugin_params.entry(key).or_insert_with(|| yc_render::clap::params(r)).clone();
    let Some(list) = list else {
        ui.label(RichText::new(tr("This plug-in cannot be loaded. The sound goes through unchanged.")).color(th().danger));
        return;
    };
    egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
        for p in list {
            ui.horizontal(|ui| {
                name(ui, &p.name);
                let mut v = r.values.get(&p.id).copied().unwrap_or(p.default);
                let mut s = egui::Slider::new(&mut v, p.min..=p.max);
                if p.stepped {
                    s = s.step_by(1.0);
                }
                if ui.add(s).named(&p.name).changed() {
                    set(app, owner, i, &format!("Change {}", p.name), true, &|f| {
                        if let Some(x) = &mut f.plugin {
                            x.values.insert(p.id, v);
                        }
                    });
                }
            });
        }
    });
}

/// The chain as a short list.
pub fn list(app: &mut App, ui: &mut Ui, owner: Owner) {
    let Some(chain) = owner.chain(app.t()).cloned() else { return };
    let w = ui.available_width();
    for (i, f) in chain.iter().enumerate() {
        ui.push_id(("fx", i), |ui| {
            let (r, resp) = ui.allocate_exact_size(vec2(w, 18.0), Sense::click());
            let open = app.sound.editor == Some((owner, i));
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, open, format!("Effect {}", f.name())));
            let p = ui.painter();
            let back = if open { th().accent_dark } else if resp.hovered() { th().hover } else { th().field };
            p.rect_filled(r, 3.0, back);
            let dot = Rect::from_min_size(r.min, vec2(18.0, 18.0));
            p.circle_filled(dot.center(), 3.5, if f.enabled { th().good } else { th().gray(75) });
            let g = fit_text(p, tr(f.name()), egui::FontId::proportional(11.0), if f.enabled { th().text } else { th().dim }, w - 22.0);
            p.galley(pos2(r.left() + 18.0, r.center().y - g.size().y / 2.0), g, th().text);
            let on_dot = resp.interact_pointer_pos().is_some_and(|p| dot.contains(p));
            if resp.clicked() {
                if on_dot {
                    change_timeline(app, "Switch Effect", false, |t| {
                        if let Some(f) = owner.chain_mut(t).and_then(|c| c.get_mut(i)) {
                            f.enabled = !f.enabled;
                        }
                    });
                } else {
                    app.sound.editor = if open { None } else { Some((owner, i)) };
                }
            }
            resp.on_hover_text(tr("Click for the settings, the dot switches it on and off")).context_menu(|ui| item_menu(app, ui, owner, i, chain.len()));
        });
    }
}

fn item_menu(app: &mut App, ui: &mut Ui, owner: Owner, i: usize, n: usize) {
    let act = |app: &mut App, name: &str, f: &dyn Fn(&mut Vec<AudioFx>)| {
        change_timeline(app, name, false, |t| {
            if let Some(c) = owner.chain_mut(t) {
                f(c);
            }
        });
        app.sound.editor = None;
    };
    if ui.add_enabled(i > 0, egui::Button::new(tr("Move Up"))).clicked() {
        act(app, "Reorder Effects", &|c| c.swap(i, i - 1));
        ui.close();
    }
    if ui.add_enabled(i + 1 < n, egui::Button::new(tr("Move Down"))).clicked() {
        act(app, "Reorder Effects", &|c| c.swap(i, i + 1));
        ui.close();
    }
    if ui.button(tr("Duplicate")).clicked() {
        act(app, "Duplicate Effect", &|c| c.insert(i, c[i].clone()));
        ui.close();
    }
    if ui.button(tr("Remove")).clicked() {
        act(app, "Remove Effect", &|c| drop(c.remove(i)));
        ui.close();
    }
}

/// The window of the effect that is open.
pub fn editor(app: &mut App, ctx: &egui::Context) {
    let Some((owner, i)) = app.sound.editor else {
        app.player.set_tap(None);
        return;
    };
    let Some(f) = owner.chain(app.t()).and_then(|c| c.get(i)).cloned() else {
        app.sound.editor = None;
        return;
    };
    app.player.set_tap((f.kind == AudioFxKind::Equalizer).then_some(owner.id()));
    let title = format!("{} — {}", tr(f.name()), owner.name(app.t()));
    let mut open = true;
    let wide = if f.kind == AudioFxKind::Equalizer { 560.0 } else { 330.0 };
    egui::Window::new(title)
        .id(egui::Id::unique("audio-effect"))
        .open(&mut open)
        .resizable(false)
        .default_width(wide)
        .default_pos(ctx.content_rect().center() - vec2(wide / 2.0, 240.0))
        .show(ctx, |ui| {
            ui.set_width(wide);
            ui.horizontal(|ui| {
                if sized_icon(ui, Icon::Power, f.enabled, "Switch the effect on or off", 22.0).clicked() {
                    set(app, owner, i, "Switch Effect", false, &|f| f.enabled = !f.enabled);
                }
                let list = presets(f.kind);
                if !list.is_empty() {
                    ui.menu_button(tr("Presets"), |ui| {
                        for (name, values) in list {
                            if ui.button(tr(name)).clicked() {
                                set(app, owner, i, "Effect Preset", false, &|f| f.values = AudioFx::with(f.kind, values).values);
                                ui.close();
                            }
                        }
                    });
                }
                if ui.button(tr("Reset")).clicked() {
                    set(app, owner, i, "Reset Effect", false, &|f| f.values = AudioFx::new(f.kind).values);
                }
                if f.kind.takes_key() {
                    listens(app, ui, owner, i, &f);
                }
            });
            ui.add_space(4.0);
            match f.kind {
                AudioFxKind::Equalizer => equalizer(app, ui, owner, i, &f),
                AudioFxKind::Compressor => {
                    transfer(app, ui, owner, i, &f);
                    values(app, ui, owner, i, &f);
                }
                AudioFxKind::Plugin => {
                    if let Some(r) = &f.plugin {
                        knobs(app, ui, owner, i, r);
                    }
                }
                AudioFxKind::Limiter | AudioFxKind::Gate | AudioFxKind::Ducker | AudioFxKind::DeEsser => {
                    values(app, ui, owner, i, &f);
                    reduction(app, ui, owner, i);
                }
                _ => values(app, ui, owner, i, &f),
            }
            settle(app, ui);
        });
    if !open {
        app.sound.editor = None;
    }
}

fn set(app: &mut App, owner: Owner, i: usize, name: &str, live: bool, f: &dyn Fn(&mut AudioFx)) {
    change_timeline(app, name, live, |t| {
        if let Some(x) = owner.chain_mut(t).and_then(|c| c.get_mut(i)) {
            f(x);
        }
    });
}

/// Which track a side chain listens to.
fn listens(app: &mut App, ui: &mut Ui, owner: Owner, i: usize, f: &AudioFx) {
    let t = app.t().clone();
    let name = |id: Id| t.audio.iter().position(|t| t.id == id).map(|i| t.track_name(TrackRef::audio(i)));
    let shown = f.key.and_then(name).unwrap_or_else(|| tr(if f.kind == AudioFxKind::Ducker { "Choose a track" } else { "Own sound" }).into());
    let mut key = f.key;
    ui.label(RichText::new(tr("Listens to")).color(th().dim));
    egui::ComboBox::from_id_salt("key").selected_text(shown).width(110.0).show_ui(ui, |ui| {
        ui.selectable_value(&mut key, None, tr("Own sound"));
        for (n, x) in t.audio.iter().enumerate().filter(|x| Owner::Track(x.1.id) != owner) {
            ui.selectable_value(&mut key, Some(x.id), t.track_name(TrackRef::audio(n)));
        }
    }).response.named("Listens to");
    if key != f.key {
        set(app, owner, i, "Side Chain", false, &|f| f.key = key);
    }
}

/// Rows for all values of an effect.
fn values(app: &mut App, ui: &mut Ui, owner: Owner, i: usize, f: &AudioFx) {
    let span = match owner {
        Owner::Clip(id) => app.t().clip(id).map_or(Span { start: 0, length: 1 }, |c| Span { start: c.start, length: c.duration }),
        _ => Span { start: 0, length: app.t().duration().max(app.playhead() + 1) },
    };
    let local = app.playhead().clamp(span.start, span.start + span.length - 1) - span.start;
    for (k, d) in f.kind.params().iter().enumerate() {
        let now = f.values.get(k).map_or(d.default, |a| a.at(local));
        match d.control {
            Control::Toggle => {
                ui.horizontal(|ui| {
                    name(ui, d.label);
                    let mut on = now > 0.5;
                    if ui.checkbox(&mut on, "").named(d.label).changed() {
                        set(app, owner, i, d.label, false, &|f| f.set(k, on as u8 as f64));
                    }
                });
            }
            Control::Choice(names) => {
                ui.horizontal(|ui| {
                    name(ui, d.label);
                    let was = (now as usize).min(names.len() - 1);
                    let mut pick = was;
                    egui::ComboBox::from_id_salt(("choice", k)).selected_text(tr(names[was])).width(130.0).show_ui(ui, |ui| {
                        for (n, x) in names.iter().enumerate() {
                            ui.selectable_value(&mut pick, n, tr(x));
                        }
                    }).response.named(d.label);
                    if pick != was {
                        set(app, owner, i, d.label, false, &|f| f.set(k, pick as f64));
                    }
                });
            }
            _ => {
                let a = f.values.get(k).cloned().unwrap_or_else(|| Anim::new(d.default));
                number_row(app, ui, (i, k), d.label, d.bounds(), &a, span, &|app, name, live, change| {
                    set(app, owner, i, name, live, &|f| {
                        if let Some(a) = f.values.get_mut(k) {
                            change(a, local);
                        }
                    });
                });
            }
        }
    }
}

/// How much the effect turns down right now.
fn reduction(app: &App, ui: &mut Ui, owner: Owner, i: usize) {
    let down = app.player.levels().down.iter().find(|d| (d.0, d.1) == (owner.id(), i)).map_or(0.0, |d| d.2);
    ui.horizontal(|ui| {
        name(ui, "Reduction");
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width() - 60.0, 10.0), Sense::hover());
        ui.painter().rect_filled(r, 2.0, th().field);
        let w = r.width() * (down / 24.0).clamp(0.0, 1.0);
        ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(w, r.height())), 2.0, th().selected);
        ui.label(RichText::new(format!("−{down:.1} dB")).size(11.0).color(th().dim));
    });
}

/// The compressor's curve: what comes out for what goes in.
fn transfer(app: &mut App, ui: &mut Ui, owner: Owner, i: usize, f: &AudioFx) {
    let v = |k: usize| f.at(k, app.playhead());
    let (threshold, ratio, knee, make_up) = (v(0), v(1).max(1.0), v(4), v(5));
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 130.0), Sense::hover());
    let p = ui.painter().with_clip_rect(r);
    p.rect_filled(r, 4.0, th().field);
    let at = |x: f64, y: f64| pos2(r.left() + r.width() * ((x + 60.0) / 60.0) as f32, r.bottom() - r.height() * ((y + 60.0) / 66.0) as f32);
    for db in [-48.0, -36.0, -24.0, -12.0] {
        p.vline(at(db, 0.0).x, r.y_range(), Stroke::new(1.0, th().gray(38)));
        p.hline(r.x_range(), at(0.0, db).y, Stroke::new(1.0, th().gray(38)));
        label_at(&p, at(db, -60.0) + vec2(3.0, -3.0), Align2::LEFT_BOTTOM, &format!("{db:.0}"), 9.0, th().dim);
    }
    let out = |x: f64| {
        let over = x - threshold;
        let down = if over <= -knee / 2.0 {
            0.0
        } else if over < knee / 2.0 {
            (over + knee / 2.0).powi(2) / (2.0 * knee.max(1e-3)) * (1.0 - 1.0 / ratio)
        } else {
            over * (1.0 - 1.0 / ratio)
        };
        x - down + make_up
    };
    p.line_segment([at(-60.0, -60.0), at(0.0, 0.0)], Stroke::new(1.0, th().gray(70)));
    p.vline(at(threshold, 0.0).x, r.y_range(), Stroke::new(1.0, Color32::from_rgb(120, 90, 50)));
    let pts: Vec<Pos2> = (0..=120).map(|k| k as f64 / 2.0 - 60.0).map(|x| at(x, out(x))).collect();
    p.add(Shape::line(pts, Stroke::new(2.0, th().accent)));
    ui.add_space(2.0);
    reduction(app, ui, owner, i);
}

const BAND_COLORS: [Color32; 6] = [
    Color32::from_rgb(226, 96, 92),
    Color32::from_rgb(236, 164, 72),
    Color32::from_rgb(222, 212, 88),
    Color32::from_rgb(98, 200, 126),
    Color32::from_rgb(86, 166, 246),
    Color32::from_rgb(180, 126, 236),
];

/// The equalizer's curve with a handle for each band, over the spectrum of the sound.
fn equalizer(app: &mut App, ui: &mut Ui, owner: Owner, i: usize, f: &AudioFx) {
    let v: Vec<f32> = (0..25).map(|k| f.at(k, app.playhead()) as f32).collect();
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 220.0), Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Canvas, true, "Equalizer curve"));
    let p = ui.painter().with_clip_rect(r);
    p.rect_filled(r, 4.0, th().field);
    let x_of = |f: f32| r.left() + r.width() * ((f / 20.0).ln() / 1000f32.ln());
    let f_of = |x: f32| 20.0 * 1000f32.powf(((x - r.left()) / r.width()).clamp(0.0, 1.0));
    let y_of = |db: f32| r.center().y - db / 24.0 * (r.height() / 2.0 - 8.0);
    let db_of = |y: f32| ((r.center().y - y) / (r.height() / 2.0 - 8.0) * 24.0).clamp(-24.0, 24.0);
    // The sound itself, from -90 to 0 dB.
    let levels = app.player.levels();
    if !levels.tapped.is_empty() {
        let s = yc_render::spectrum(&levels.tapped);
        let mut pts = Vec::new();
        let mut x = r.left();
        while x <= r.right() {
            let (a, b) = (f_of(x), f_of(x + 2.0));
            let k = |f: f32| (f * yc_render::TAP as f32 / 48_000.0) as usize;
            let top = s[k(a).min(s.len() - 1)..(k(b) + 1).min(s.len())].iter().copied().fold(-120.0, f32::max);
            pts.push(pos2(x, r.bottom() - r.height() * ((top + 90.0) / 90.0).clamp(0.0, 1.0)));
            x += 2.0;
        }
        for w in pts.windows(2) {
            let q = vec![w[0], w[1], pos2(w[1].x, r.bottom()), pos2(w[0].x, r.bottom())];
            p.add(Shape::convex_polygon(q, Color32::from_rgba_unmultiplied(90, 130, 170, 46), Stroke::NONE));
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(40));
    }
    for (f, t) in [(50.0, "50"), (100.0, "100"), (200.0, "200"), (500.0, "500"), (1000.0, "1k"), (2000.0, "2k"), (5000.0, "5k"), (10_000.0, "10k")] {
        p.vline(x_of(f), r.y_range(), Stroke::new(1.0, th().gray(38)));
        label_at(&p, pos2(x_of(f) + 2.0, r.bottom() - 2.0), Align2::LEFT_BOTTOM, t, 9.0, th().dim);
    }
    for db in [-18.0, -12.0, -6.0, 0.0, 6.0, 12.0, 18.0] {
        p.hline(r.x_range(), y_of(db), Stroke::new(1.0, th().gray(if db == 0.0 { 74 } else { 38 })));
        label_at(&p, pos2(r.left() + 3.0, y_of(db) - 1.0), Align2::LEFT_BOTTOM, &format!("{db:+.0}"), 9.0, th().dim);
    }
    let filters: Vec<Option<Biquad>> = bands(&v)
        .iter()
        .map(|b| {
            b.map(|(shape, f, q)| {
                let mut b = Biquad::default();
                b.set(shape, f, q);
                b
            })
        })
        .collect();
    let pts: Vec<Pos2> = (0..=(r.width() / 2.0) as usize)
        .map(|k| r.left() + k as f32 * 2.0)
        .map(|x| pos2(x, y_of(filters.iter().flatten().map(|b| b.response(f_of(x))).sum::<f32>() + v[24])))
        .collect();
    p.add(Shape::line(pts, Stroke::new(2.0, if f.enabled { th().bright } else { th().dim })));
    // The handles.
    let id = ui.scope_id().with("band");
    let mut held: Option<usize> = ui.data(|d| d.get_temp(id)).flatten();
    let on = |b: usize| v[b * 4] as usize != 0;
    let flat = |b: usize| v[b * 4] as usize >= 4;
    let place = |b: usize| pos2(x_of(v[b * 4 + 1]), y_of(if flat(b) { 0.0 } else { v[b * 4 + 2] }));
    let pointer = ui.ctx().pointer_latest_pos().filter(|q| r.expand(8.0).contains(*q));
    let near = pointer.and_then(|q| (0..6).filter(|b| on(*b)).min_by(|a, b| place(*a).distance(q).total_cmp(&place(*b).distance(q))).filter(|b| place(*b).distance(q) < 14.0));
    if resp.drag_started() {
        held = near;
    }
    if let (Some(b), Some(q), true) = (held, pointer, resp.dragged()) {
        let fine = ui.input(|i| i.modifiers.shift);
        let d = resp.drag_delta() * if fine { 0.2 } else { 1.0 };
        let now = place(b);
        let _ = q;
        let (freq, db) = (f_of(now.x + d.x), db_of(now.y + d.y));
        set(app, owner, i, "Equalizer Band", true, &|f| {
            f.set(b * 4 + 1, freq as f64);
            if !flat(b) {
                f.set(b * 4 + 2, db as f64);
            }
        });
    }
    if resp.drag_stopped() {
        app.doc.commit();
        held = None;
    }
    if let Some(b) = near.or(held) {
        let turn = ui.input(|i| i.smooth_scroll_delta().y);
        if turn != 0.0 {
            let q = (v[b * 4 + 3] * (turn / 200.0).exp()).clamp(0.1, 18.0);
            set(app, owner, i, "Equalizer Band", true, &|f| f.set(b * 4 + 3, q as f64));
        }
        if resp.double_clicked() {
            set(app, owner, i, "Equalizer Band", false, &|f| f.set(b * 4 + 2, 0.0));
        }
    }
    ui.data_mut(|d| d.insert_temp(id, held));
    for b in (0..6).filter(|b| on(*b)) {
        let c = place(b);
        let strong = near == Some(b) || held == Some(b);
        p.circle(c, if strong { 8.0 } else { 6.5 }, BAND_COLORS[b].gamma_multiply(if strong { 1.0 } else { 0.8 }), Stroke::new(1.0, th().line));
        label_at(&p, c, Align2::CENTER_CENTER, &(b + 1).to_string(), 9.5, Color32::BLACK);
    }
    resp.on_hover_text(tr("Drag a band to move it, turn the wheel over it for its width, double-click for 0 dB"));
    // The numbers of all bands.
    ui.add_space(6.0);
    let cell = (ui.available_width() - 5.0 * 6.0) / 6.0;
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 3.0);
        for b in 0..6 {
            ui.push_id(b, |ui| {
                ui.vertical(|ui| {
                    ui.set_width(cell);
                    let was = (v[b * 4] as usize).min(BAND_KINDS.len() - 1);
                    let mut kind = was;
                    let title = RichText::new(format!("{} {}", b + 1, tr(BAND_KINDS[was]))).size(10.5).color(if on(b) { BAND_COLORS[b] } else { th().dim });
                    egui::ComboBox::from_id_salt("kind").selected_text(title).width(cell).show_ui(ui, |ui| {
                        for (n, x) in BAND_KINDS.iter().enumerate() {
                            ui.selectable_value(&mut kind, n, tr(x));
                        }
                    }).response.named(&format!("Band {} kind", b + 1));
                    if kind != was {
                        set(app, owner, i, "Equalizer Band", false, &|f| f.set(b * 4, kind as f64));
                    }
                    ui.add_enabled_ui(on(b), |ui| {
                        for (k, label, suffix, speed) in [(1, "Frequency", " Hz", 0.0), (2, "Gain", " dB", 0.1), (3, "Q", " Q", 0.01)] {
                            if k == 2 && flat(b) {
                                ui.add_space(21.0);
                                continue;
                            }
                            let d = &AudioFxKind::Equalizer.params()[b * 4 + k];
                            let mut x = v[b * 4 + k] as f64;
                            let speed = if k == 1 { x * 0.01 } else { speed };
                            let e = egui::DragValue::new(&mut x).speed(speed).range(d.min..=d.max).suffix(suffix).fixed_decimals(if k == 1 { 0 } else { k - 1 });
                            let e = ui.add_sized([cell, 18.0], e).named(&format!("Band {} {label}", b + 1));
                            if e.changed() {
                                let live = ui.input(|i| i.pointer.any_down());
                                set(app, owner, i, "Equalizer Band", live, &|f| f.set(b * 4 + k, x));
                            }
                        }
                    });
                });
            });
        }
    });
    ui.add_space(4.0);
    let a = f.values.get(24).cloned().unwrap_or_default();
    let d = &AudioFxKind::Equalizer.params()[24];
    let span = Span { start: 0, length: app.t().duration().max(1) };
    number_row(app, ui, "output", d.label, d.bounds(), &a, span, &|app, name, live, change| {
        set(app, owner, i, name, live, &|f| {
            if let Some(a) = f.values.get_mut(24) {
                change(a, 0);
            }
        });
    });
}
