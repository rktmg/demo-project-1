// SPDX-License-Identifier: GPL-3.0-or-later
//! Sections of the inspector beyond position and size: speed, zoom move, steadying,
//! generators, captions and sound.

use super::inspector::*;
use super::widgets::*;
use crate::app::*;
use crate::lang::tr;
use crate::sound::Owner;
use crate::theme::*;
use eframe::egui::{self, pos2, vec2, Align2, Rect, RichText, Sense, Stroke, Ui};
use std::sync::Arc;
use yc_core::*;

/// A choice of names; tells the new one.
pub fn choice<T: Copy + PartialEq>(ui: &mut Ui, label: &str, now: T, all: &[T], text: impl Fn(T) -> &'static str) -> Option<T> {
    let mut pick = now;
    ui.horizontal(|ui| {
        name(ui, label);
        egui::ComboBox::from_id_salt(label).selected_text(tr(text(now))).width(150.0).height(340.0).show_ui(ui, |ui| {
            for x in all {
                ui.selectable_value(&mut pick, *x, tr(text(*x)));
            }
        }).response.named(label);
    });
    (pick != now).then_some(pick)
}

pub fn switch(ui: &mut Ui, label: &str, now: bool) -> Option<bool> {
    let mut on = now;
    ui.horizontal(|ui| {
        name(ui, label);
        ui.checkbox(&mut on, "").named(label);
    });
    (on != now).then_some(on)
}

/// A plain number without keyframes.
pub fn number(ui: &mut Ui, label: &str, now: f64, range: (f64, f64), step: f64, unit: &str) -> Option<f64> {
    let mut v = now;
    ui.horizontal(|ui| {
        name(ui, label);
        let d = if step >= 1.0 { 0 } else if step >= 0.1 { 1 } else if step >= 0.01 { 2 } else { 3 };
        let w = (ui.available_width() - 84.0).max(60.0);
        ui.add_sized([w, 18.0], egui::DragValue::new(&mut v).speed(step).range(range.0..=range.1).fixed_decimals(d).suffix(unit)).named(label);
    });
    (v != now).then_some(v)
}

fn dragging(ui: &Ui) -> bool {
    ui.input(|i| i.pointer.any_down())
}

pub fn generator(app: &mut App, ui: &mut Ui, ids: &[Id], clip: &Arc<Clip>) {
    let ClipKind::Generator(g) = &clip.kind else { return };
    let kind = g.kind;
    section(ui, kind.label(), |ui| {
        if let Some(k) = choice(ui, "Type", kind, GeneratorKind::ALL, GeneratorKind::label) {
            change(app, "Generator", ids, false, |c| c.kind = ClipKind::Generator(Generator::new(k)));
        }
        slots(app, ui, ids, clip, kind.params(), &Slot::Generator);
    });
}

/// Speed as a whole and as a curve, and how pictures between are made.
pub fn speed(app: &mut App, ui: &mut Ui, clip: &Arc<Clip>, sound: bool) {
    if clip.media_id().is_none() && clip.nested_id().is_none() {
        return;
    }
    let chosen = super::inspector::retimable(app);
    let ids: Vec<Id> = chosen.iter().map(|c| c.id).collect();
    let pictures: Vec<Id> = ids.iter().copied().filter(|i| app.t().find(*i).is_some_and(|f| f.0.kind == TrackKind::Video)).collect();
    section(ui, "Speed", |ui| {
        ui.horizontal(|ui| {
            name(ui, "Speed");
            let text = format!("{}{:.1} %", if clip.reverse { "−" } else { "" }, clip.speed * 100.0);
            if ui.button(text).on_hover_text(tr("Change Speed…")).clicked() {
                super::top::open_speed(app);
            }
        });
        if !clip.reverse {
            // The curve multiplies the speed; picture and sound share it.
            slot_row(app, ui, &ids, clip, Slot::Param(ParamId::Speed), "Speed Curve");
        }
        if sound {
            if let Some(on) = switch(ui, "Pitch Follows", clip.tape) {
                change(app, "Pitch Follows Speed", &ids, false, |c| c.tape = on);
            }
        } else if let Some(b) = choice(ui, "In Between", clip.between, &Between::ALL, Between::label) {
            change(app, "Frame Interpolation", &pictures, false, |c| c.between = b);
        }
    });
}

/// A slow move over the picture, set with two frames.
pub fn zoom_move(app: &mut App, ui: &mut Ui, ids: &[Id], clip: &Arc<Clip>) {
    section_with(ui, "Dynamic Zoom", clip.zoom_move.is_some(), |_| (), |ui| {
        if let Some(on) = switch(ui, "On", clip.zoom_move.is_some()) {
            change(app, "Dynamic Zoom", ids, false, |c| c.zoom_move = on.then(ZoomMove::default));
        }
        let Some(z) = clip.zoom_move else { return };
        ui.horizontal(|ui| {
            if ui.button(tr("Swap")).clicked() {
                change(app, "Dynamic Zoom", ids, false, |c| {
                    if let Some(z) = &mut c.zoom_move {
                        std::mem::swap(&mut z.from, &mut z.to);
                    }
                });
            }
            ui.label(RichText::new(tr("Drag the green (start) and red (end) frames in the viewer")).color(th().dim).small());
        });
        if let Some(e) = choice(ui, "Ease", z.ease, &[Interp::Linear, Interp::EaseIn, Interp::EaseOut, Interp::EaseInOut], Interp::label) {
            change(app, "Dynamic Zoom", ids, false, |c| c.zoom_move = c.zoom_move.map(|z| ZoomMove { ease: e, ..z }));
        }
        for (k, label) in [("Start", z.from), ("End", z.to)].into_iter().enumerate().map(|(k, x)| (k, x)) {
            let (word, r) = label;
            if let Some(v) = number(ui, &format!("{word} Size"), r[2] as f64 * 100.0, (5.0, 300.0), 0.2, "%") {
                change(app, "Dynamic Zoom", ids, dragging(ui), |c| {
                    if let Some(z) = &mut c.zoom_move {
                        if k == 0 { z.from[2] = v as f32 / 100.0 } else { z.to[2] = v as f32 / 100.0 }
                    }
                });
            }
        }
    });
}

/// The two frames of a zoom move over the picture, to be dragged.
pub fn zoom_frames(app: &mut App, ui: &mut Ui, clip: &Arc<Clip>, r: Rect) {
    let Some(z) = clip.zoom_move else { return };
    for (k, f, c, word) in [(0, z.from, th().good, "Start"), (1, z.to, th().danger, "End")] {
        let size = vec2(r.width() * f[2], r.height() * f[2]);
        let b = Rect::from_center_size(pos2(r.left() + r.width() * f[0], r.top() + r.height() * f[1]), size);
        ui.painter().rect_stroke(b, 0.0, Stroke::new(1.6, c), egui::StrokeKind::Inside);
        let at = if k == 0 { b.left_top() + vec2(5.0, 4.0) } else { b.left_top() + vec2(5.0, 18.0) };
        label_at(ui.painter(), at, Align2::LEFT_TOP, tr(word), 11.0, c);
        // Taken by its edge it moves, by the corner it grows.
        let corner = Rect::from_center_size(b.right_bottom(), vec2(14.0, 14.0));
        ui.painter().rect_filled(corner.shrink(3.0), 1.0, c);
        let grab = |ui: &mut Ui, rect: Rect, what: &str| ui.interact(rect, ui.scope_id().with(("zoom", k, what)), Sense::drag());
        let mut moved = grab(ui, Rect::from_min_max(b.min, pos2(b.max.x, b.min.y + 12.0)), "top");
        for (edge, what) in [
            (Rect::from_min_max(pos2(b.min.x, b.max.y - 12.0), b.max), "bottom"),
            (Rect::from_min_max(b.min, pos2(b.min.x + 12.0, b.max.y)), "left"),
            (Rect::from_min_max(pos2(b.max.x - 12.0, b.min.y), b.max), "right"),
        ] {
            moved = moved.union(grab(ui, edge, what));
        }
        let grow = grab(ui, corner, "corner").on_hover_cursor(egui::CursorIcon::ResizeNwSe);
        let set = |app: &mut App, f: [f32; 3]| {
            change(app, "Dynamic Zoom", &[clip.id], true, |c| {
                if let Some(z) = &mut c.zoom_move {
                    if k == 0 { z.from = f } else { z.to = f }
                }
            });
        };
        if grow.dragged() {
            let d = grow.drag_delta();
            set(app, [f[0], f[1], (f[2] + d.x * 2.0 / r.width()).clamp(0.05, 3.0)]);
        } else if moved.dragged() {
            let d = moved.drag_delta();
            set(app, [f[0] + d.x / r.width(), f[1] + d.y / r.height(), f[2]]);
        }
        moved.on_hover_cursor(egui::CursorIcon::Move);
    }
}

pub fn stabilize(app: &mut App, ui: &mut Ui, clip: &Arc<Clip>) {
    if clip.media_id().and_then(|m| app.doc.project().media_item(m)).is_none_or(|m| m.kind != MediaKind::Video) {
        return;
    }
    let ids = [clip.id];
    section_with(ui, "Stabilization", clip.stabilize.is_some(), |_| (), |ui| {
        ui.horizontal(|ui| {
            if ui.button(tr(if clip.stabilize.is_some() { "Measure Again" } else { "Stabilize" })).clicked() {
                app.pick = Pick::Clips(app.with_links(&ids));
                app.steady();
            }
            if clip.stabilize.is_some() && ui.button(tr("Remove")).clicked() {
                change(app, "Remove Stabilization", &ids, false, |c| c.stabilize = None);
            }
            if app.jobs.iter().any(|j| j.name == "Measure camera movement" && j.is_running()) {
                ui.spinner();
            }
        });
        let Some(s) = &clip.stabilize else { return };
        let put = |app: &mut App, live: bool, f: &dyn Fn(&mut Stabilize)| {
            change(app, "Stabilization", &ids, live, |c| {
                if let Some(s) = &mut c.stabilize {
                    f(s);
                }
            });
        };
        if let Some(v) = switch(ui, "Lock Camera", s.lock) {
            put(app, false, &|s| s.lock = v);
        }
        if !s.lock {
            if let Some(v) = number(ui, "Smoothness", s.smooth as f64, (0.1, 6.0), 0.02, " s") {
                put(app, dragging(ui), &|s| s.smooth = v as f32);
            }
        }
        if let Some(v) = number(ui, "Strength", s.strength as f64 * 100.0, (0.0, 100.0), 0.5, "%") {
            put(app, dragging(ui), &|s| s.strength = v as f32 / 100.0);
        }
        if let Some(v) = switch(ui, "Zoom to Fill", s.fill) {
            put(app, false, &|s| s.fill = v);
        }
    });
}

/// Effects on the sound of a clip.
pub fn sound_effects(app: &mut App, ui: &mut Ui, clip: &Arc<Clip>) {
    section(ui, "Audio Effects", |ui| {
        super::rack::list(app, ui, Owner::Clip(clip.id));
        ui.menu_button(tr("Add Effect"), |ui| super::rack::add_menu(app, ui, Owner::Clip(clip.id)));
    });
}

// ---- captions -----------------------------------------------------------------------------

/// A caption: its text, the look of its track, and all captions as a list.
pub fn caption(app: &mut App, ui: &mut Ui, track: TrackRef, clip: &Arc<Clip>) {
    let ClipKind::Caption(text) = &clip.kind else { return };
    let mut t = text.clone();
    section(ui, "Caption", |ui| {
        let r = ui.add(egui::TextEdit::multiline(&mut t).desired_rows(3).desired_width(f32::INFINITY).hint_text(tr("Type the caption"))).named("Caption text");
        if std::mem::take(&mut app.focus_text) {
            r.request_focus();
        }
        let seconds = clip.duration as f64 / app.t().fps.as_f64();
        let letters = t.chars().filter(|c| !c.is_whitespace()).count();
        let rate = letters as f64 / seconds.max(0.01);
        // Above 20 letters a second few people can follow.
        let color = if rate > 20.0 { th().danger } else { th().dim };
        ui.label(RichText::new(format!("{letters} {}, {rate:.0} {}", tr("letters"), tr("per second"))).color(color).small());
        ui.horizontal(|ui| {
            for id in ["caption", "split-caption"] {
                if ui.button(tr(if id == "caption" { "Add" } else { "Split" })).clicked() {
                    app.run(id);
                }
            }
            if ui.button(tr("Export…")).clicked() {
                app.save_subtitles_dialog(track.index);
            }
        });
    });
    if t != *text {
        change(app, "Edit Caption", &[clip.id], true, |c| {
            c.name = t.lines().next().unwrap_or("").into();
            c.kind = ClipKind::Caption(t.clone());
        });
    }
    let Some(tr_) = app.t().track(track) else { return };
    let mut style = tr_.style.as_deref().cloned().unwrap_or_else(Title::caption);
    let before = style.clone();
    section(ui, "Look of the Track", |ui| title_fields(app, ui, &mut style, false));
    if style != before {
        change_timeline(app, "Caption Style", true, |t| {
            if let Some(x) = t.track_mut(track) {
                x.style = Some(Box::new(style.clone()));
            }
        });
    }
    section(ui, "All Captions", |ui| list(app, ui, track, clip.id));
    settle(app, ui);
}

pub fn list(app: &mut App, ui: &mut Ui, track: TrackRef, now: Id) {
    let Some(x) = app.t().track(track).cloned() else { return };
    let find_id = egui::Id::unique("find-caption");
    let mut find: String = ui.data(|d| d.get_temp(find_id)).unwrap_or_default();
    ui.add(egui::TextEdit::singleline(&mut find).hint_text(tr("Search")).desired_width(f32::INFINITY)).named("Search captions");
    ui.data_mut(|d| d.insert_temp(find_id, find.clone()));
    let find = find.to_lowercase();
    for c in &x.clips {
        let ClipKind::Caption(text) = &c.kind else { continue };
        if !find.is_empty() && !text.to_lowercase().contains(&find) {
            continue;
        }
        let on = c.id == now;
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 20.0), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, format!("Caption {text}")));
        if on || resp.hovered() {
            ui.painter().rect_filled(r, 3.0, if on { th().accent_dark } else { th().hover });
        }
        let time = app.t().length_text(c.start);
        label_at(ui.painter(), r.left_center() + vec2(4.0, 0.0), Align2::LEFT_CENTER, &time, 10.0, th().dim);
        let g = fit_text(ui.painter(), &text.replace('\n', " / "), egui::FontId::proportional(11.5), th().text, r.width() - 76.0);
        ui.painter().galley(pos2(r.left() + 72.0, r.center().y - g.size().y / 2.0), g, th().text);
        if resp.clicked() {
            app.pick = Pick::Clips(vec![c.id]);
            app.go(c.start);
        }
        if resp.double_clicked() {
            app.focus_text = true;
        }
    }
}

/// Font, bold and italic.
pub fn font_fields(app: &mut App, ui: &mut Ui, t: &mut Title) {
    let fonts = app.fonts.clone();
    ui.horizontal(|ui| {
        let shown = if t.font.is_empty() { tr("Default font") } else { t.font.as_str() }.to_string();
        egui::ComboBox::from_id_salt("font").selected_text(shown).width(160.0).height(320.0).show_ui(ui, |ui| {
            ui.selectable_value(&mut t.font, String::new(), tr("Default font"));
            for f in fonts.iter() {
                ui.selectable_value(&mut t.font, f.clone(), f);
            }
        }).response.named("Font");
        ui.toggle_value(&mut t.bold, RichText::new(tr("B")).strong());
        ui.toggle_value(&mut t.italic, RichText::new(tr("I")).italics());
    });
}

/// The fields for the look of a text. `whole` adds what only titles have.
pub fn title_fields(app: &mut App, ui: &mut Ui, t: &mut Title, whole: bool) {
    font_fields(app, ui, t);
    let field = |ui: &mut Ui, label: &str, w: &mut dyn FnMut(&mut Ui)| {
        ui.horizontal(|ui| {
            name(ui, label);
            w(ui);
        });
    };
    let num = |ui: &mut Ui, label: &str, v: &mut f32, speed: f64, r: std::ops::RangeInclusive<f32>| {
        ui.add_sized([72.0, 18.0], egui::DragValue::new(v).speed(speed).range(r).max_decimals(3)).named(label);
    };
    let pick = |ui: &mut Ui, label: &str, c: &mut [u8; 4]| {
        let mut e = egui::Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]);
        if ui.color_edit_button_srgba(&mut e).named(label).changed() {
            *c = e.to_srgba_unmultiplied();
        }
    };
    field(ui, "Size", &mut |ui| num(ui, "Size", &mut t.size, 0.5, 4.0..=2000.0));
    field(ui, "Color", &mut |ui| pick(ui, "Text color", &mut t.color));
    field(ui, "Align", &mut |ui| {
        for (a, n) in [(Align::Left, "Left"), (Align::Center, "Center"), (Align::Right, "Right")] {
            ui.selectable_value(&mut t.align, a, tr(n));
        }
    });
    field(ui, "Position", &mut |ui| {
        num(ui, "Position X of the text", &mut t.x, 0.002, -1.0..=2.0);
        num(ui, "Position Y of the text", &mut t.y, 0.002, -1.0..=2.0);
    });
    field(ui, "Letter Space", &mut |ui| num(ui, "Letter Space", &mut t.tracking, 1.0, -500.0..=2000.0));
    field(ui, "Line Height", &mut |ui| num(ui, "Line Height", &mut t.line_height, 0.005, 0.5..=4.0));
    field(ui, "Outline", &mut |ui| {
        num(ui, "Outline", &mut t.outline, 0.1, 0.0..=60.0);
        pick(ui, "Outline color", &mut t.outline_color);
    });
    field(ui, "Background", &mut |ui| pick(ui, "Background", &mut t.background));
    field(ui, "Shadow", &mut |ui| drop(ui.checkbox(&mut t.shadow, "").named("Shadow")));
    if whole {
        if let Some(m) = choice(ui, "Motion", t.motion, &TitleMotion::ALL, TitleMotion::label) {
            t.motion = m;
        }
        if !matches!(t.motion, TitleMotion::None | TitleMotion::Roll | TitleMotion::Crawl) {
            field(ui, "Motion Length", &mut |ui| {
                ui.add_sized([72.0, 18.0], egui::DragValue::new(&mut t.motion_frames).range(1..=2000)).named("Motion Length");
                ui.label(RichText::new(tr("frames")).color(th().dim).small());
            });
        }
    }
}
