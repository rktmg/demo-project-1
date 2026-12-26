// SPDX-License-Identifier: GPL-3.0-or-later
//! Properties of the selected clip or transition. A slider drag is one undo step.

use super::widgets::*;
use crate::app::*;
use crate::lang::tr;
use crate::theme::*;
use eframe::egui::{self, Color32, RichText, Ui};
use std::sync::Arc;
use yc_core::time::timecode;
use yc_core::*;

/// Changes the selected clips of one kind; a drag is collected into one step.
pub fn change(app: &mut App, name: &str, ids: &[Id], live: bool, f: impl Fn(&mut Clip)) {
    let run = |p: &mut Project| {
        for id in ids {
            f(p.timeline_mut().clip_mut(*id).ok_or(EditError::NoSuchClip)?);
        }
        Ok(())
    };
    if live {
        app.doc.begin(name);
        // Each step builds on the one before it: the row already shows the new value.
        let now = app.doc.project().clone();
        let _ = app.doc.update(|p| {
            *p = (*now).clone();
            run(p)
        });
    } else {
        app.doc.commit();
        app.edit_project(name, run);
    }
}

/// The same for something of the timeline itself.
pub fn change_timeline(app: &mut App, name: &str, live: bool, f: impl Fn(&mut Timeline)) {
    let run = |p: &mut Project| {
        f(p.timeline_mut());
        Ok(())
    };
    if live {
        app.doc.begin(name);
        let now = app.doc.project().clone();
        let _ = app.doc.update(|p| {
            *p = (*now).clone();
            run(p)
        });
    } else {
        app.doc.commit();
        app.edit_project(name, run);
    }
}

/// Ends a change that was made step by step once the mouse and the keyboard are done with it.
pub fn settle(app: &mut App, ui: &Ui) {
    if app.doc.in_gesture() && app.drag.is_none() && !ui.input(|i| i.pointer.any_down()) && !ui.ctx().text_edit_focused() {
        app.doc.commit();
    }
}

/// How a row changes its number: name of the step, whether it goes on, and the change, which
/// gets the number and the local frame of the playhead.
pub type Put<'a> = &'a dyn Fn(&mut App, &str, bool, &dyn Fn(&mut Anim, i64));

/// Stretch of the timeline the keyframes of a number are counted in.
#[derive(Clone, Copy)]
pub struct Span {
    pub start: i64,
    pub length: i64,
}

/// A row for any number that can have keyframes.
#[allow(clippy::too_many_arguments)]
pub fn number_row(app: &mut App, ui: &mut Ui, salt: impl std::hash::Hash + std::fmt::Debug, label: &str, b: Bounds, a: &Anim, span: Span, put: Put) {
    let playhead = app.playhead();
    let frame = (playhead >= span.start && playhead < span.start + span.length).then(|| playhead - span.start);
    let row = Row { label, range: (b.min, b.max), default: b.default, step: b.step, unit: b.unit, frame };
    let act = ui.push_id(salt, |ui| param_row(ui, &row, a)).inner;
    if let Some(v) = act.value {
        let live = ui.input(|i| i.pointer.any_down());
        put(app, &format!("Change {label}"), live, &|a, f| a.set_value(f, v.clamp(b.min, b.max)));
    }
    if act.done {
        app.doc.commit();
    }
    if act.toggle_key {
        put(app, "Keyframe", false, &|a, f| a.toggle_key(f));
    }
    if act.reset {
        put(app, &format!("Reset {label}"), false, &|a, _| *a = Anim::new(b.default));
    }
    if let Some(k) = act.interp {
        put(app, "Keyframe Movement", false, &|a, f| {
            if let Some(n) = a.key_at(f) {
                a.keys[n].interp = k;
            }
        });
    }
    if let Some(f) = act.go {
        app.viewer = Viewer::Timeline;
        app.go(span.start + f);
    }
}

/// Draws the row of one number of a clip and applies what the user did with it.
pub fn slot_row(app: &mut App, ui: &mut Ui, ids: &[Id], clip: &Clip, slot: Slot, label: &str) {
    let (Some(b), Some(a)) = (slot.bounds(clip), slot.get(clip)) else { return };
    // Zoom X and Y belong together until one of them is changed with Alt.
    let twin = match slot {
        Slot::Param(ParamId::ZoomX) if !ui.input(|i| i.modifiers.alt) => Some(Slot::Param(ParamId::ZoomY)),
        _ => None,
    };
    let playhead = app.playhead();
    let span = Span { start: clip.start, length: clip.duration };
    number_row(app, ui, slot, label, b, &a, span, &|app, name, live, f| {
        change(app, name, ids, live, |c| {
            let local = playhead.clamp(c.start, c.end() - 1) - c.start;
            slot.modify(c, |a| f(a, local));
            if let Some(t) = twin {
                t.modify(c, |a| f(a, local));
            }
        });
    });
}

/// The controls for a list of effect values: numbers, switches, choices, colours and points.
/// `make` names the slot of a value.
pub fn slots(app: &mut App, ui: &mut Ui, ids: &[Id], clip: &Clip, params: &'static [EffectParam], make: &dyn Fn(usize) -> Slot) {
    let playhead = app.playhead();
    let local = playhead.clamp(clip.start, clip.end() - 1) - clip.start;
    let set = |app: &mut App, name: &str, live: bool, k: usize, v: f64| {
        change(app, name, ids, live, |c| {
            let f = playhead.clamp(c.start, c.end() - 1) - c.start;
            make(k).modify(c, |a| a.set_value(f, v));
        });
    };
    let at = |k: usize| make(k).get(clip).map_or(params[k].default, |a| a.at(local));
    for (k, d) in params.iter().enumerate() {
        match d.control {
            Control::Toggle => {
                ui.horizontal(|ui| {
                    name(ui, d.label);
                    let mut on = at(k) > 0.5;
                    if ui.checkbox(&mut on, "").named(d.label).changed() {
                        set(app, &format!("Change {}", d.label), false, k, on as u8 as f64);
                    }
                });
            }
            Control::Choice(names) => {
                ui.horizontal(|ui| {
                    name(ui, d.label);
                    let now = (at(k) as usize).min(names.len() - 1);
                    let mut pick = now;
                    egui::ComboBox::from_id_salt(("choice", make(k))).selected_text(tr(names[now])).width(150.0).height(340.0).show_ui(ui, |ui| {
                        for (i, n) in names.iter().enumerate() {
                            ui.selectable_value(&mut pick, i, tr(n));
                        }
                    }).response.named(d.label);
                    if pick != now {
                        set(app, &format!("Change {}", d.label), false, k, pick as f64);
                    }
                });
            }
            Control::Color => {
                ui.horizontal(|ui| {
                    name(ui, d.label);
                    let mut c = [at(k) as f32, at(k + 1) as f32, at(k + 2) as f32];
                    if ui.color_edit_button_rgb(&mut c).named(d.label).changed() {
                        change(app, &format!("Change {}", d.label), ids, true, |clip| {
                            let f = playhead.clamp(clip.start, clip.end() - 1) - clip.start;
                            (0..3).for_each(|i| make(k + i).modify(clip, |a| a.set_value(f, c[i] as f64)));
                        });
                    }
                    let moving = make(k).get(clip).is_some_and(|a| a.key_at(local).is_some());
                    if sized_icon(ui, Icon::Key, moving, "Keyframe", 16.0).clicked() {
                        change(app, "Keyframe", ids, false, |clip| {
                            let f = playhead.clamp(clip.start, clip.end() - 1) - clip.start;
                            (0..3).for_each(|i| make(k + i).modify(clip, |a| a.toggle_key(f)));
                        });
                    }
                });
            }
            Control::Part if k > 0 && matches!(params[k - 1].control, Control::Color | Control::Part) => {}
            Control::Part => slot_row(app, ui, ids, clip, make(k), &format!("{} Y", params[k - 1].label)),
            Control::Point => slot_row(app, ui, ids, clip, make(k), &format!("{} X", d.label)),
            _ => slot_row(app, ui, ids, clip, make(k), d.label),
        }
    }
}

fn param(app: &mut App, ui: &mut Ui, ids: &[Id], clip: &Clip, id: ParamId, label: &str) {
    slot_row(app, ui, ids, clip, Slot::Param(id), label);
}

pub fn show(app: &mut App, ui: &mut Ui) {
    panel_title(ui, "Inspector", |_| {});
    if let Pick::Transition { clip, edge } = app.pick.clone() {
        return transition(app, ui, clip, edge);
    }
    let Some((track, clip)) = app.primary() else {
        ui.add_space(40.0);
        ui.vertical_centered(|ui| ui.label(RichText::new("Select a clip to see its settings").color(th().dim)));
        return;
    };
    let ids = app.selected();
    let of = |k: TrackKind| -> Vec<Id> {
        ids.iter().copied().filter(|i| app.t().find(*i).is_some_and(|f| f.0.kind == k)).collect()
    };
    let (video, audio) = (of(TrackKind::Video), of(TrackKind::Audio));
    let sound = audio.first().and_then(|i| app.t().clip(*i)).cloned();
    egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
        let more = if ids.len() > 2 { format!("  (+{})", ids.len() - 1) } else { String::new() };
        ui.add(egui::Label::new(RichText::new(format!("{}{more}", clip.name)).strong().color(th().bright)).truncate());
        let t = app.t();
        let speed = if clip.speed != 1.0 || clip.reverse {
            format!("   {}{:.0} %", if clip.reverse { "−" } else { "" }, clip.speed * 100.0)
        } else {
            String::new()
        };
        let text = format!("{}   {}{speed}", track.label(), timecode(clip.duration, t.fps));
        ui.label(RichText::new(text).color(th().dim).small());
        let mut tabs = Vec::new();
        if !video.is_empty() {
            tabs.push((0, if matches!(clip.kind, ClipKind::Title(_)) { "Title" } else { "Video" }));
            tabs.push((2, "Effects"));
        }
        if sound.is_some() {
            tabs.push((1, "Audio"));
        }
        if !tabs.iter().any(|t| t.0 == app.inspector_tab) {
            app.inspector_tab = tabs[0].0;
        }
        ui.horizontal(|ui| {
            for (i, title) in &tabs {
                if tab(ui, title, app.inspector_tab == *i).clicked() {
                    app.inspector_tab = *i;
                }
            }
        });
        ui.add_space(4.0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| match app.inspector_tab {
            1 => {
                if let Some(c) = &sound {
                    audio_tab(app, ui, &audio, c);
                }
            }
            2 => effects_tab(app, ui, &video, &clip),
            _ => video_tab(app, ui, &video, &clip),
        });
    });
}

fn video_tab(app: &mut App, ui: &mut Ui, ids: &[Id], clip: &Arc<Clip>) {
    if let ClipKind::Title(t) = &clip.kind {
        title(app, ui, ids, t);
    }
    if let ClipKind::Solid(c) = clip.kind {
        section(ui, "Solid Color", |ui| {
            let mut c2 = c;
            ui.horizontal(|ui| {
                name(ui, "Color");
                if ui.color_edit_button_srgb(&mut c2).named("Color").changed() {
                    change(app, "Solid Color", ids, true, |c| {
                        if let ClipKind::Solid(s) = &mut c.kind {
                            *s = c2;
                        }
                    });
                } else if app.doc.in_gesture() && !ui.input(|i| i.pointer.any_down()) {
                    app.doc.commit();
                }
            });
        });
    }
    use ParamId::*;
    if clip.kind != ClipKind::Adjustment {
        section(ui, "Transform", |ui| {
            for (p, l) in [
                (ZoomX, "Zoom X"),
                (ZoomY, "Zoom Y"),
                (PosX, "Position X"),
                (PosY, "Position Y"),
                (Rotation, "Rotation"),
                (AnchorX, "Anchor X"),
                (AnchorY, "Anchor Y"),
            ] {
                param(app, ui, ids, clip, p, l);
            }
            ui.horizontal(|ui| {
                name(ui, "Flip");
                if ui.selectable_label(clip.flip_h, "Horizontal").clicked() {
                    change(app, "Flip", ids, false, |c| c.flip_h = !c.flip_h);
                }
                if ui.selectable_label(clip.flip_v, "Vertical").clicked() {
                    change(app, "Flip", ids, false, |c| c.flip_v = !c.flip_v);
                }
            });
        });
        section(ui, "Cropping", |ui| {
            for (p, l) in [(CropL, "Left"), (CropR, "Right"), (CropT, "Top"), (CropB, "Bottom")] {
                param(app, ui, ids, clip, p, l);
            }
        });
    }
    section(ui, "Composite", |ui| {
        ui.horizontal(|ui| {
            name(ui, "Mode");
            let mut mode = clip.blend;
            egui::ComboBox::from_id_salt("blend").selected_text(mode.label()).width(130.0).show_ui(ui, |ui| {
                for b in BlendMode::ALL {
                    ui.selectable_value(&mut mode, b, b.label());
                }
            }).response.named("Composite mode");
            if mode != clip.blend {
                change(app, "Composite Mode", ids, false, |c| c.blend = mode);
            }
        });
        param(app, ui, ids, clip, Opacity, "Opacity");
    });
}

fn title(app: &mut App, ui: &mut Ui, ids: &[Id], now: &Title) {
    let mut t = now.clone();
    section(ui, "Text", |ui| {
        ui.add(egui::TextEdit::multiline(&mut t.text).desired_rows(3).desired_width(f32::INFINITY)).named("Title text");
        let fonts = app.fonts.clone();
        ui.horizontal(|ui| {
            let shown = if t.font.is_empty() { "Default font" } else { t.font.as_str() }.to_string();
            egui::ComboBox::from_id_salt("font").selected_text(shown).width(160.0).height(320.0).show_ui(ui, |ui| {
                ui.selectable_value(&mut t.font, String::new(), "Default font");
                for f in fonts.iter() {
                    ui.selectable_value(&mut t.font, f.clone(), f);
                }
            }).response.named("Font");
            ui.toggle_value(&mut t.bold, RichText::new("B").strong());
            ui.toggle_value(&mut t.italic, RichText::new("I").italics());
        });
        let field = |ui: &mut Ui, label: &str, w: &mut dyn FnMut(&mut Ui)| {
            ui.horizontal(|ui| {
                name(ui, label);
                w(ui);
            });
        };
        let num = |ui: &mut Ui, label: &str, v: &mut f32, speed: f64, r: std::ops::RangeInclusive<f32>| {
            ui.add_sized([90.0, 18.0], egui::DragValue::new(v).speed(speed).range(r)).named(label);
        };
        let pick = |ui: &mut Ui, label: &str, c: &mut [u8; 4]| {
            let mut e = Color32::from_rgba_unmultiplied(c[0], c[1], c[2], c[3]);
            if ui.color_edit_button_srgba(&mut e).named(label).changed() {
                *c = e.to_srgba_unmultiplied();
            }
        };
        field(ui, "Size", &mut |ui| num(ui, "Size", &mut t.size, 0.5, 4.0..=2000.0));
        field(ui, "Color", &mut |ui| pick(ui, "Text color", &mut t.color));
        field(ui, "Align", &mut |ui| {
            for (a, n) in [(Align::Left, "Left"), (Align::Center, "Center"), (Align::Right, "Right")] {
                ui.selectable_value(&mut t.align, a, n);
            }
        });
        field(ui, "Position", &mut |ui| {
            num(ui, "Position X of the text", &mut t.x, 0.002, -1.0..=2.0);
            num(ui, "Position Y of the text", &mut t.y, 0.002, -1.0..=2.0);
        });
        field(ui, "Outline", &mut |ui| {
            num(ui, "Outline", &mut t.outline, 0.1, 0.0..=60.0);
            pick(ui, "Outline color", &mut t.outline_color);
        });
        field(ui, "Background", &mut |ui| pick(ui, "Background", &mut t.background));
        field(ui, "Shadow", &mut |ui| {
            ui.checkbox(&mut t.shadow, "On");
        });
    });
    if t != *now {
        // Typing and dragging are collected until the field is left or the mouse released.
        change(app, "Edit Title", ids, true, |c| {
            if let ClipKind::Title(x) = &mut c.kind {
                *x = t.clone();
            }
        });
    } else if app.doc.in_gesture() && !ui.input(|i| i.pointer.any_down()) && !ui.ctx().text_edit_focused() {
        app.doc.commit();
    }
}

fn audio_tab(app: &mut App, ui: &mut Ui, ids: &[Id], clip: &Arc<Clip>) {
    section(ui, "Audio", |ui| {
        param(app, ui, ids, clip, ParamId::Volume, "Volume");
        param(app, ui, ids, clip, ParamId::Pan, "Pan");
    });
    section(ui, "Fades", |ui| {
        let fps = app.t().fps;
        let (mut a, mut b) = (clip.fade_in, clip.fade_out);
        for (label, v) in [("Fade in", &mut a), ("Fade out", &mut b)] {
            ui.horizontal(|ui| {
                name(ui, label);
                ui.add_sized([90.0, 18.0], egui::DragValue::new(v).range(0..=clip.duration).suffix(" frames")).named(label);
                ui.label(RichText::new(format!("{:.2} s", *v as f64 / fps.as_f64())).color(th().dim).small());
            });
        }
        if (a, b) != (clip.fade_in, clip.fade_out) {
            change(app, "Fade", ids, true, |c| {
                (c.fade_in, c.fade_out) = (a, b);
                c.limit_fades();
            });
        } else if app.doc.in_gesture() && !ui.input(|i| i.pointer.any_down()) {
            app.doc.commit();
        }
    });
}

fn effects_tab(app: &mut App, ui: &mut Ui, ids: &[Id], clip: &Arc<Clip>) {
    ui.menu_button("Add Effect", |ui| {
        for g in EffectGroup::ALL {
            ui.menu_button(g.label(), |ui| {
                for k in EffectKind::ALL.iter().filter(|k| k.group() == g) {
                    if ui.button(k.label()).clicked() {
                        app.add_effect(ids, *k);
                        ui.close();
                    }
                }
            });
        }
    });
    if clip.effects.is_empty() {
        ui.add_space(6.0);
        ui.label(RichText::new("No effects on this clip").color(th().dim));
    }
    // Effects are edited on the clip shown; other selected clips may have different ones.
    let one = [clip.id];
    for (n, e) in clip.effects.iter().enumerate() {
        ui.push_id(("fx", n), |ui| {
            ui.separator();
            ui.horizontal(|ui| {
                if sized_icon(ui, Icon::Power, e.enabled, "Switch the effect on or off", 20.0).clicked() {
                    change(app, "Switch Effect", &one, false, |c| c.effects[n].enabled = !c.effects[n].enabled);
                }
                ui.label(RichText::new(e.kind.label()).strong().color(if e.enabled { th().bright } else { th().dim }));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if sized_icon(ui, Icon::Trash, false, "Remove the effect", 20.0).clicked() {
                        change(app, "Remove Effect", &one, false, |c| drop(c.effects.remove(n)));
                    }
                    ui.add_enabled_ui(n + 1 < clip.effects.len(), |ui| {
                        if ui.small_button("↓").on_hover_text("Apply later").clicked() {
                            change(app, "Reorder Effects", &one, false, |c| c.effects.swap(n, n + 1));
                        }
                    });
                    ui.add_enabled_ui(n > 0, |ui| {
                        if ui.small_button("↑").on_hover_text("Apply earlier").clicked() {
                            change(app, "Reorder Effects", &one, false, |c| c.effects.swap(n, n - 1));
                        }
                    });
                });
            });
            slots(app, ui, &one, clip, e.kind.params(), &|k| Slot::Effect(n, k));
        });
    }
}

fn transition(app: &mut App, ui: &mut Ui, id: Id, edge: Edge) {
    let Some(c) = app.t().clip(id).cloned() else { return };
    let Some(t) = (if edge == Edge::Start { c.transition_in } else { c.transition_out }) else { return };
    egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
        ui.label(RichText::new(t.kind.label()).strong().color(th().bright));
        ui.label(RichText::new("Transition").color(th().dim).small());
        ui.add_space(6.0);
        let (mut kind, mut len) = (t.kind, t.duration);
        if !t.kind.is_audio() {
            egui::ComboBox::from_label("Type").selected_text(kind.label()).width(150.0).show_ui(ui, |ui| {
                for k in TransitionKind::VIDEO {
                    ui.selectable_value(&mut kind, *k, k.label());
                }
            });
        }
        ui.horizontal(|ui| {
            ui.add_sized([90.0, 18.0], egui::DragValue::new(&mut len).range(2..=2000).suffix(" frames")).named("Length");
            ui.label("Length");
        });
        if (kind, len) != (t.kind, t.duration) {
            let linked = app.linked;
            app.doc.begin("Change Transition");
            let now = app.doc.project().clone();
            let r = app.doc.update(|p| {
                *p = (*now).clone();
                let t = p.timeline_mut();
                for i in t.trim_group(id, edge, linked) {
                    let has = t.clip(i).is_some_and(|c| if edge == Edge::Start { c.transition_in } else { c.transition_out }.is_some());
                    if has {
                        t.set_transition(i, edge, kind, len)?;
                    }
                }
                Ok(())
            });
            if let Err(e) = r {
                app.complain(e.to_string());
            }
        } else if app.doc.in_gesture() && !ui.input(|i| i.pointer.any_down()) {
            app.doc.commit();
        }
        ui.add_space(8.0);
        if ui.button("Remove").clicked() {
            app.delete(false);
        }
    });
}
