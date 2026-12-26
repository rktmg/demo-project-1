// SPDX-License-Identifier: GPL-3.0-or-later
//! Properties of the selected clip or transition. A slider drag is one undo step.

use super::widgets::*;
use crate::app::*;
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

/// Draws the row of one parameter and applies what the user did with it.
pub fn param(app: &mut App, ui: &mut Ui, ids: &[Id], clip: &Clip, id: ParamId, label: &str) {
    let i = id.info();
    let playhead = app.playhead();
    let frame = clip.contains(playhead).then(|| playhead - clip.start);
    let row = Row { label, range: (i.min, i.max), default: i.default, step: i.step, unit: i.unit, frame };
    let a = clip.params.get(id);
    let act = ui.push_id(id, |ui| param_row(ui, &row, &a)).inner;
    let local = |c: &Clip| playhead.clamp(c.start, c.end() - 1) - c.start;
    let name = format!("Change {}", i.label);
    if let Some(v) = act.value {
        let live = ui.input(|i| i.pointer.any_down());
        // Zoom X and Y belong together until one of them is changed with Alt.
        let twin = match id {
            ParamId::ZoomX if !ui.input(|i| i.modifiers.alt) => Some(ParamId::ZoomY),
            _ => None,
        };
        change(app, &name, ids, live, |c| {
            let f = local(c);
            c.params.set(id, f, v);
            if let Some(t) = twin {
                c.params.set(t, f, v);
            }
        });
    }
    if act.done {
        app.doc.commit();
    }
    if act.toggle_key {
        change(app, "Keyframe", ids, false, |c| {
            let f = local(c);
            c.params.modify(id, |a| a.toggle_key(f));
        });
    }
    if act.reset {
        change(app, &format!("Reset {}", i.label), ids, false, |c| c.params.reset(id));
    }
    if let Some(k) = act.interp {
        change(app, "Keyframe Movement", ids, false, |c| {
            let f = local(c);
            c.params.modify(id, |a| {
                if let Some(n) = a.key_at(f) {
                    a.keys[n].interp = k;
                }
            });
        });
    }
    if let Some(f) = act.go {
        app.viewer = Viewer::Timeline;
        app.go(clip.start + f);
    }
}

pub fn show(app: &mut App, ui: &mut Ui) {
    panel_title(ui, "Inspector", |_| {});
    if let Pick::Transition { clip, edge } = app.pick.clone() {
        return transition(app, ui, clip, edge);
    }
    let Some((track, clip)) = app.primary() else {
        ui.add_space(40.0);
        ui.vertical_centered(|ui| ui.label(RichText::new("Select a clip to see its settings").color(DIM)));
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
        ui.add(egui::Label::new(RichText::new(format!("{}{more}", clip.name)).strong().color(BRIGHT)).truncate());
        let t = app.t();
        let speed = if clip.speed != 1.0 || clip.reverse {
            format!("   {}{:.0} %", if clip.reverse { "−" } else { "" }, clip.speed * 100.0)
        } else {
            String::new()
        };
        let text = format!("{}   {}{speed}", track.label(), timecode(clip.duration, t.fps));
        ui.label(RichText::new(text).color(DIM).small());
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
                ui.label(RichText::new(format!("{:.2} s", *v as f64 / fps.as_f64())).color(DIM).small());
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
        for k in EffectKind::ALL {
            if ui.button(k.label()).clicked() {
                app.add_effect(ids, k);
                ui.close();
            }
        }
    });
    if clip.effects.is_empty() {
        ui.add_space(6.0);
        ui.label(RichText::new("No effects on this clip").color(DIM));
    }
    // Effects are edited on the clip shown; other selected clips may have different ones.
    let one = [clip.id];
    let playhead = app.playhead();
    let frame = clip.contains(playhead).then(|| playhead - clip.start);
    let local = playhead.clamp(clip.start, clip.end() - 1) - clip.start;
    for (n, e) in clip.effects.iter().enumerate() {
        ui.push_id(("fx", n), |ui| {
            ui.separator();
            ui.horizontal(|ui| {
                if sized_icon(ui, Icon::Power, e.enabled, "Switch the effect on or off", 20.0).clicked() {
                    change(app, "Switch Effect", &one, false, |c| c.effects[n].enabled = !c.effects[n].enabled);
                }
                ui.label(RichText::new(e.kind.label()).strong().color(if e.enabled { BRIGHT } else { DIM }));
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
            for (k, (d, a)) in e.kind.params().iter().zip(&e.values).enumerate() {
                let step = (d.max - d.min) / 400.0;
                let row = Row { label: d.label, range: (d.min, d.max), default: d.default, step, unit: "", frame };
                let act = ui.push_id(k, |ui| param_row(ui, &row, a)).inner;
                if let Some(v) = act.value {
                    let live = ui.input(|i| i.pointer.any_down());
                    change(app, &format!("Change {}", d.label), &one, live, |c| {
                        c.effects[n].values[k].set_value(local, v)
                    });
                }
                if act.done {
                    app.doc.commit();
                }
                if act.toggle_key {
                    change(app, "Keyframe", &one, false, |c| c.effects[n].values[k].toggle_key(local));
                }
                if act.reset {
                    change(app, "Reset", &one, false, |c| c.effects[n].values[k] = Anim::new(d.default));
                }
                if let Some(i) = act.interp {
                    change(app, "Keyframe Movement", &one, false, |c| {
                        let a = &mut c.effects[n].values[k];
                        if let Some(x) = a.key_at(local) {
                            a.keys[x].interp = i;
                        }
                    });
                }
                if let Some(f) = act.go {
                    app.viewer = Viewer::Timeline;
                    app.go(clip.start + f);
                }
            }
        });
    }
}

fn transition(app: &mut App, ui: &mut Ui, id: Id, edge: Edge) {
    let Some(c) = app.t().clip(id).cloned() else { return };
    let Some(t) = (if edge == Edge::Start { c.transition_in } else { c.transition_out }) else { return };
    egui::Frame::new().inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| {
        ui.label(RichText::new(t.kind.label()).strong().color(BRIGHT));
        ui.label(RichText::new("Transition").color(DIM).small());
        ui.add_space(6.0);
        let (mut kind, mut len) = (t.kind, t.duration);
        if t.kind != TransitionKind::CrossFade {
            egui::ComboBox::from_label("Type").selected_text(kind.label()).width(150.0).show_ui(ui, |ui| {
                for k in TransitionKind::VIDEO {
                    ui.selectable_value(&mut kind, k, k.label());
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
