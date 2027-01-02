// SPDX-License-Identifier: GPL-3.0-or-later
//! Properties of the selected clip or transition. A slider drag is one undo step.

use super::widgets::*;
use crate::app::*;
use crate::lang::tr;
use crate::theme::*;
use eframe::egui::{self, RichText, Ui};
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
    if act.beside {
        app.complain(KEY_BESIDE);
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
    // Scale X and Y belong together until the chain is opened or Alt is held.
    let twin = match slot {
        Slot::Param(ParamId::ZoomX) if app.scale_linked && !ui.input(|i| i.modifiers.alt) => Some(Slot::Param(ParamId::ZoomY)),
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
                    let key = sized_icon(ui, Icon::Key, moving, "Keyframe", 16.0).clicked();
                    if key && !(clip.start..clip.end()).contains(&playhead) {
                        app.complain(KEY_BESIDE);
                    } else if key {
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
    if let Pick::Transition { clip, edge } = app.pick.clone() {
        panel_title(ui, "Transition", |_| {});
        return transition(app, ui, clip, edge);
    }
    let Some((track, clip)) = app.primary() else {
        panel_title(ui, "Inspector", |_| {});
        return film(app, ui);
    };
    let ids = app.selected();
    head(app, ui, track, &clip, ids.len());
    if track.kind == TrackKind::Subtitle {
        body(ui, |ui| super::extras::caption(app, ui, track, &clip));
        return;
    }
    let of = |k: TrackKind| -> Vec<Id> {
        ids.iter().copied().filter(|i| app.t().find(*i).is_some_and(|f| f.0.kind == k)).collect()
    };
    let (video, audio) = (of(TrackKind::Video), of(TrackKind::Audio));
    let sound = audio.first().and_then(|i| app.t().clip(*i)).cloned();
    let mut tabs = Vec::new();
    if !video.is_empty() {
        tabs.push((0, if matches!(clip.kind, ClipKind::Title(_)) { "Title" } else { "Video" }));
    }
    if clip.media_id().is_some() || clip.nested_id().is_some() {
        tabs.push((3, "Speed"));
    }
    if !video.is_empty() {
        tabs.push((2, "Effects"));
        tabs.push((4, "Color"));
    }
    if sound.is_some() {
        tabs.push((1, "Audio"));
    }
    if !tabs.iter().any(|t| t.0 == app.inspector_tab) {
        app.inspector_tab = tabs[0].0;
    }
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), egui::Sense::hover());
    ui.painter().hline(r.x_range(), r.bottom() - 0.5, egui::Stroke::new(1.0, th().line));
    let inner = r.shrink2(egui::vec2(6.0, 0.0));
    within(ui, r, egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::left_to_right(egui::Align::BOTTOM)), |ui| {
        ui.spacing_mut().item_spacing.x = ((inner.width() - 268.0) / 5.0).clamp(0.0, 8.0);
        for (i, title) in &tabs {
            if tab(ui, title, app.inspector_tab == *i).clicked() {
                app.inspector_tab = *i;
            }
        }
    });
    body(ui, |ui| match app.inspector_tab {
        1 => {
            if let Some(c) = &sound {
                audio_tab(app, ui, &audio, c);
            }
        }
        2 => effects_tab(app, ui, &video, &clip),
        3 => speed_tab(app, ui, &clip, sound.as_ref()),
        4 => color_tab(app, ui, &video, &clip),
        _ => video_tab(app, ui, &video, &clip),
    });
}

fn body(ui: &mut Ui, f: impl FnOnce(&mut Ui)) {
    egui::Frame::new().inner_margin(egui::Margin { left: 12, right: 8, top: 4, bottom: 0 }).show(ui, |ui| {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.set_max_width(ui.available_width() - 4.0);
            f(ui)
        });
    });
}

/// What is selected: its sign, name and length, and the switches for the whole clip.
fn head(app: &mut App, ui: &mut Ui, track: TrackRef, clip: &Arc<Clip>, count: usize) {
    let (icon, color) = match (&clip.kind, track.kind) {
        (_, TrackKind::Subtitle) => (Icon::Captions, th().clip_title),
        (_, TrackKind::Audio) => (Icon::Music, th().clip_audio),
        (ClipKind::Title(_), _) => (Icon::Titles, th().clip_title),
        (ClipKind::Nested { .. } | ClipKind::Composition, _) => (Icon::Folder, th().clip_nested),
        (ClipKind::Adjustment, _) => (Icon::Filters, th().clip_adjust),
        (ClipKind::Solid(_) | ClipKind::Generator(_), _) => (Icon::Shapes, th().clip_solid),
        _ => (Icon::Film, th().clip_video),
    };
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 46.0), egui::Sense::hover());
    let sign = egui::Rect::from_min_size(r.min + egui::vec2(12.0, 9.0), egui::vec2(28.0, 28.0));
    ui.painter().rect_filled(sign, size::ROUND, color);
    draw_icon(ui.painter(), sign.shrink(6.5), icon, egui::Color32::WHITE);
    let more = if count > 2 { format!("  (+{})", count - 1) } else { String::new() };
    let shown = match &clip.kind {
        ClipKind::Title(t) => t.text.lines().next().unwrap_or("").to_string(),
        _ => clip.name.clone(),
    };
    let w = r.width() - 52.0 - 62.0;
    let g = fit_text(ui.painter(), &format!("{shown}{more}"), heavy(12.5), th().bright, w);
    ui.painter().galley(egui::pos2(sign.right() + 10.0, r.top() + 7.0), g, th().bright);
    let speed = if clip.speed != 1.0 || clip.reverse { format!("  ·  {}{:.0} %", if clip.reverse { "−" } else { "" }, clip.speed * 100.0) } else { String::new() };
    let text = format!("{}  ·  {}{speed}", app.t().track_name(track), timecode(clip.duration, app.t().fps));
    let g = fit_text(ui.painter(), &text, egui::FontId::proportional(11.0), th().dim, w);
    ui.painter().galley(egui::pos2(sign.right() + 10.0, r.top() + 24.0), g, th().dim);
    let side = egui::Rect::from_min_max(egui::pos2(r.right() - 62.0, r.top()), egui::pos2(r.right() - 8.0, r.bottom()));
    within(ui, r, egui::UiBuilder::new().max_rect(side).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        if sized_icon(ui, if clip.enabled { Icon::Eye } else { Icon::EyeOff }, !clip.enabled, "Switch the clip on or off (D)", 24.0).clicked() {
            app.run("enable");
        }
        if sized_icon(ui, Icon::Key, app.keyframes.open, "Show all keyframes and curves", 24.0).clicked() {
            app.run("keyframes");
        }
    });
}

/// With nothing selected: the film itself.
fn film(app: &mut App, ui: &mut Ui) {
    let t = app.t().clone();
    body(ui, |ui| {
        section(ui, "Film", |ui| {
            let line = |ui: &mut Ui, label: &str, text: String| {
                ui.horizontal(|ui| {
                    name(ui, label);
                    ui.add(egui::Label::new(RichText::new(text).color(th().text)).truncate());
                });
            };
            line(ui, "Timeline", t.name.clone());
            line(ui, "Size", format!("{} × {}  ({})", t.width, t.height, crate::tools::shape(t.width, t.height)));
            line(ui, "Frame rate", format!("{} fps", t.fps.label()));
            line(ui, "Length", timecode(t.duration(), t.fps));
            line(ui, "Tracks", format!("{} {}, {} {}", t.video.len(), tr("video"), t.audio.len(), tr("audio")));
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if labelled(ui, Icon::Gear, "Settings", "Name, size and frame rate").clicked() {
                    app.open_settings();
                }
                if labelled(ui, Icon::Frame, "Change Shape", "Wide, upright or square").clicked() {
                    app.run("reframe");
                }
            });
        });
        empty(ui, Icon::Arrow, "Nothing is selected", "Click a clip in the timeline to change its size, speed, colour and sound here.");
    });
}

/// The chosen clips that have a speed, with what is linked to them.
pub fn retimable(app: &App) -> Vec<Arc<Clip>> {
    let ids = app.with_links(&app.selected());
    ids.iter().filter_map(|i| app.t().clip(*i)).filter(|c| c.media_id().is_some() || c.nested_id().is_some()).cloned().collect()
}

/// Gives every clip its speed and direction, as one step. Clips that belong together change
/// together, the last ones first, because earlier ones move them.
fn retime(app: &mut App, name: &str, clips: &[Arc<Clip>], to: impl Fn(&Clip) -> (f64, bool)) {
    let mut groups: Vec<(i64, Vec<Id>, (f64, bool))> = Vec::new();
    for c in clips {
        let ids: Vec<Id> = clips.iter().filter(|x| x.id == c.id || (app.linked && c.link != 0 && x.link == c.link)).map(|x| x.id).collect();
        if !groups.iter().any(|g| g.1.contains(&c.id)) {
            groups.push((c.start, ids, to(c)));
        }
    }
    groups.sort_by_key(|g| std::cmp::Reverse(g.0));
    app.edit(name, |t| groups.iter().try_for_each(|(_, ids, (speed, back))| t.set_speed(ids, *speed, *back, true)));
}

/// Speed, the curve of it, and how pictures between are made.
fn speed_tab(app: &mut App, ui: &mut Ui, clip: &Arc<Clip>, sound: Option<&Arc<Clip>>) {
    let chosen = retimable(app);
    let ids: Vec<Id> = chosen.iter().map(|c| c.id).collect();
    ui.add_space(6.0);
    ui.label(RichText::new(tr("Quick choices")).color(th().dim).small());
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 4.0);
        for p in [25.0, 50.0, 75.0, 100.0, 150.0, 200.0, 400.0] {
            let on = chosen.iter().all(|c| (c.speed * 100.0 - p).abs() < 0.05);
            if ui.add(egui::Button::new(format!("{}×", p / 100.0)).selected(on)).clicked() && !on {
                retime(app, "Change Speed", &chosen, |c| (p / 100.0, c.reverse));
            }
        }
    });
    ui.horizontal(|ui| {
        if labelled(ui, Icon::PlayBack, if clip.reverse { "Forwards" } else { "Backwards" }, "Turn the direction around").clicked() {
            let back = !clip.reverse;
            retime(app, "Reverse", &chosen, |c| (c.speed, back));
        }
        if labelled(ui, Icon::Freeze, "Freeze Frame", "Hold the picture under the playhead for two seconds").clicked() {
            app.freeze_frame();
        }
    });
    ui.add_space(4.0);
    super::extras::speed(app, ui, clip, clip.media_id().is_some() && app.t().find(clip.id).is_some_and(|f| f.0.kind == TrackKind::Audio));
    if let Some(s) = sound.filter(|s| s.id != clip.id) {
        section(ui, "Sound", |ui| {
            if let Some(on) = super::extras::switch(ui, "Pitch Follows", s.tape) {
                change(app, "Pitch Follows Speed", &ids, false, |c| c.tape = on);
            }
        });
    }
    settle(app, ui);
}

/// The adjustments most films need, on the clip's first node. Everything else is a page away.
fn color_tab(app: &mut App, ui: &mut Ui, ids: &[Id], clip: &Arc<Clip>) {
    use ParamId::*;
    let groups: [(&str, &[(ParamId, &str)]); 2] = [
        ("Light", &[(GainY, "Brightness"), (Contrast, "Contrast"), (Highlights, "Highlights"), (Shadows, "Shadows"), (GammaY, "Midtones"), (LiftY, "Blacks")]),
        ("Color", &[(Temperature, "Temperature"), (Tint, "Tint"), (Saturation, "Saturation"), (Boost, "Vibrance"), (Hue, "Hue")]),
    ];
    for (title, rows) in groups {
        let touched = clip.grade.nodes.first().is_some_and(|n| rows.iter().any(|r| n.params.get(r.0) != Anim::new(r.0.info().default)));
        let mut reset = false;
        section_with(ui, title, true, |ui| reset = touched && sized_icon(ui, Icon::Reset, false, "Reset the section", 20.0).clicked(), |ui| {
            for (p, label) in rows {
                slot_row(app, ui, ids, clip, Slot::Grade(0, *p), label);
            }
        });
        if reset {
            change(app, "Reset Color", ids, false, |c| {
                for (p, _) in rows {
                    c.grade.node_mut(0).params.modify(*p, |a| *a = Anim::new(p.info().default));
                }
            });
        }
    }
    section(ui, "Detail", |ui| {
        slot_row(app, ui, ids, clip, Slot::Grade(0, Crisp), "Sharpen");
        slot_row(app, ui, ids, clip, Slot::Grade(0, MidDetail), "Clarity");
    });
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        if labelled(ui, Icon::Wheel, "All Color Tools", "Wheels, curves, masks with tracking, scopes").clicked() {
            app.go_page(Page::Color);
        }
        if labelled(ui, Icon::Filters, "Looks", "Finished looks in the browser at the left").clicked() {
            app.prefs.layout.browser = true;
            app.prefs.layout.shelf = crate::prefs::Shelf::Filters;
        }
    });
    if clip.grade.nodes.len() > 1 {
        ui.label(RichText::new(format!("{} {}", clip.grade.nodes.len(), tr("nodes; these sliders change the first one"))).color(th().dim).small());
    }
    settle(app, ui);
}

fn video_tab(app: &mut App, ui: &mut Ui, ids: &[Id], clip: &Arc<Clip>) {
    if let ClipKind::Title(t) = &clip.kind {
        title(app, ui, ids, t);
    }
    super::extras::generator(app, ui, ids, clip);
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
        let moved = [ZoomX, ZoomY, PosX, PosY, Rotation, AnchorX, AnchorY];
        let touched = moved.iter().any(|p| clip.params.get(*p) != Anim::new(p.info().default));
        let (mut reset, mut link) = (false, false);
        let linked = app.scale_linked;
        section_with(ui, "Transform", true, |ui| {
            reset = touched && sized_icon(ui, Icon::Reset, false, "Reset the section", 20.0).clicked();
            link = sized_icon(ui, Icon::Link, linked, "Scale X and Y change together", 20.0).clicked();
        }, |ui| {
            for (p, l) in [
                (ZoomX, "Scale X"),
                (ZoomY, "Scale Y"),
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
                if ui.selectable_label(clip.flip_h, tr("Horizontal")).clicked() {
                    change(app, "Flip", ids, false, |c| c.flip_h = !c.flip_h);
                }
                if ui.selectable_label(clip.flip_v, tr("Vertical")).clicked() {
                    change(app, "Flip", ids, false, |c| c.flip_v = !c.flip_v);
                }
            });
        });
        if link {
            app.scale_linked = !app.scale_linked;
        }
        if reset {
            change(app, "Reset Transform", ids, false, |c| moved.iter().for_each(|p| c.params.modify(*p, |a| *a = Anim::new(p.info().default))));
        }
        let cropped = [CropL, CropR, CropT, CropB].iter().any(|p| clip.params.get(*p) != Anim::new(0.0));
        section_with(ui, "Cropping", cropped, |_| (), |ui| {
            for (p, l) in [(CropL, "Left"), (CropR, "Right"), (CropT, "Top"), (CropB, "Bottom")] {
                param(app, ui, ids, clip, p, l);
            }
        });
    }
    section(ui, "Opacity and Blending", |ui| {
        param(app, ui, ids, clip, Opacity, "Opacity");
        ui.horizontal(|ui| {
            name(ui, "Mode");
            let mut mode = clip.blend;
            egui::ComboBox::from_id_salt("blend").selected_text(tr(mode.label())).width(130.0).show_ui(ui, |ui| {
                for b in BlendMode::ALL {
                    ui.selectable_value(&mut mode, b, tr(b.label()));
                }
            }).response.named("Composite mode");
            if mode != clip.blend {
                change(app, "Composite Mode", ids, false, |c| c.blend = mode);
            }
        });
    });
    if clip.kind != ClipKind::Adjustment {
        super::extras::zoom_move(app, ui, ids, clip);
    }
    super::extras::stabilize(app, ui, clip);
    settle(app, ui);
}

fn title(app: &mut App, ui: &mut Ui, ids: &[Id], now: &Title) {
    let mut t = now.clone();
    section(ui, "Text", |ui| {
        let r = ui.add(egui::TextEdit::multiline(&mut t.text).desired_rows(3).desired_width(f32::INFINITY)).named("Title text");
        if std::mem::take(&mut app.focus_text) {
            r.request_focus();
        }
        super::extras::title_fields(app, ui, &mut t, true);
    });
    if t != *now {
        // Typing and dragging are collected until the field is left or the mouse released.
        change(app, "Edit Title", ids, true, |c| {
            if let ClipKind::Title(x) = &mut c.kind {
                *x = t.clone();
            }
        });
    }
    settle(app, ui);
}

fn audio_tab(app: &mut App, ui: &mut Ui, ids: &[Id], clip: &Arc<Clip>) {
    section(ui, "Volume", |ui| {
        param(app, ui, ids, clip, ParamId::Volume, "Volume");
        param(app, ui, ids, clip, ParamId::Pan, "Pan");
        param(app, ui, ids, clip, ParamId::Pitch, "Pitch");
    });
    super::browser::tool(app, ui, Icon::Volume, "even-loudness", "");
    super::browser::tool(app, ui, Icon::Blade, "remove-pauses", "");
    super::browser::tool(app, ui, Icon::Beat, if app.has_beats() { "forget-beats" } else { "find-beats" }, "");
    ui.add_space(4.0);
    super::extras::sound_effects(app, ui, clip);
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
    ui.add_space(6.0);
    ui.menu_button(tr("Add Effect"), |ui| {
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
        empty(ui, Icon::Sparkle, "No effects on this clip", "Choose one in the Effects browser, or drag it onto the clip.");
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
                        if ui.small_button("↓").on_hover_text(tr("Apply later")).clicked() {
                            change(app, "Reorder Effects", &one, false, |c| c.effects.swap(n, n + 1));
                        }
                    });
                    ui.add_enabled_ui(n > 0, |ui| {
                        if ui.small_button("↑").on_hover_text(tr("Apply earlier")).clicked() {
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
        ui.label(RichText::new(tr("Transition")).color(th().dim).small());
        ui.add_space(6.0);
        let (mut kind, mut len) = (t.kind, t.duration);
        if !t.kind.is_audio() {
            egui::ComboBox::from_label("Type").selected_text(tr(kind.label())).width(150.0).show_ui(ui, |ui| {
                for k in TransitionKind::VIDEO {
                    ui.selectable_value(&mut kind, *k, tr(k.label()));
                }
            });
        }
        ui.horizontal(|ui| {
            ui.add_sized([90.0, 18.0], egui::DragValue::new(&mut len).range(2..=2000).suffix(" frames")).named("Length");
            ui.label(tr("Length"));
        });
        if edge == Edge::Start && c.start > 0 {
            if let Some(al) = super::extras::choice(ui, "Alignment", t.align, &Alignment::ALL, Alignment::label) {
                let linked = app.linked;
                app.edit("Transition Alignment", |t| t.trim_group(id, edge, linked).into_iter().try_for_each(|i| t.align_transition(i, al)));
            }
        }
        if !t.kind.is_audio() {
            if let Some(r) = super::extras::switch(ui, "Reverse", t.reverse) {
                change(app, "Reverse Transition", &[id], false, |c| {
                    let x = if edge == Edge::Start { &mut c.transition_in } else { &mut c.transition_out };
                    if let Some(x) = x {
                        x.reverse = r;
                    }
                });
            }
        }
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
        if ui.button(tr("Remove")).clicked() {
            app.delete(false);
        }
    });
}
