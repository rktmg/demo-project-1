// SPDX-License-Identifier: GPL-3.0-or-later
//! The left column: media pool and library (titles, generators, transitions, effects).

use super::widgets::*;
use crate::app::*;
use crate::lang::tr;
use crate::theme::*;
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, Sense, Ui};
use yc_core::edit::SourceEdit;
use yc_core::time::timecode;
use yc_core::*;
use yc_media::THUMB_HEIGHT;

pub fn show(app: &mut App, ui: &mut Ui) {
    egui::Frame::new().fill(th().header).inner_margin(egui::Margin::symmetric(6, 1)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.set_min_width(ui.available_width());
            if tab(ui, "Media Pool", !app.library_open).clicked() {
                app.library_open = false;
            }
            if tab(ui, "Library", app.library_open).clicked() {
                app.library_open = true;
            }
        });
    });
    egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
        ui.horizontal(|ui| {
            if !app.library_open && ui.button(tr("Import…")).on_hover_text(tr("Ctrl+I, or drop files on the window")).clicked() {
                app.import_dialog();
            }
            let w = ui.available_width();
            ui.add(egui::TextEdit::singleline(&mut app.search).hint_text(tr("Search")).desired_width(w)).named("Search");
        });
        ui.add_space(2.0);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            if app.library_open { library(app, ui) } else { media(app, ui) }
        });
    });
}

fn media(app: &mut App, ui: &mut Ui) {
    let project = app.doc.project().clone();
    let find = app.search.to_lowercase();
    // Timelines first, as items of the pool.
    for (i, t) in project.timelines.iter().enumerate() {
        if !find.is_empty() && !t.name.to_lowercase().contains(&find) {
            continue;
        }
        let on = i == project.active;
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &t.name));
        if on || resp.hovered() {
            ui.painter().rect_filled(r, 4.0, if on { th().accent_dark.gamma_multiply(0.6) } else { th().hover });
        }
        for k in 0..3 {
            let y = r.center().y - 5.0 + k as f32 * 4.0;
            let x = r.left() + 8.0 + [0.0, 4.0, 2.0][k];
            ui.painter().hline(x..=x + [10.0, 8.0, 11.0][k], y, egui::Stroke::new(2.0, th().accent));
        }
        label_at(ui.painter(), pos2(r.left() + 30.0, r.center().y), Align2::LEFT_CENTER, &t.name, 12.5, th().text);
        label_at(ui.painter(), pos2(r.right() - 6.0, r.center().y), Align2::RIGHT_CENTER, &timecode(t.duration(), t.fps), 10.5, th().dim);
        if resp.double_clicked() || (resp.clicked() && !on) {
            app.switch_timeline(i);
        }
    }
    if project.media.is_empty() {
        ui.add_space(30.0);
        ui.vertical_centered(|ui| {
            ui.label(egui::RichText::new(tr("Drop files here to import them")).color(th().dim));
        });
        return;
    }
    ui.add_space(6.0);
    let cell = vec2(104.0, 84.0);
    let gap = 6.0;
    let columns = (((ui.available_width() + gap) / (cell.x + gap)) as usize).max(1);
    let items: Vec<_> = project
        .media
        .iter()
        .filter(|m| find.is_empty() || m.name.to_lowercase().contains(&find))
        .cloned()
        .collect();
    for row in items.chunks(columns) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for m in row {
                card(app, ui, m, cell);
            }
        });
    }
}

fn card(app: &mut App, ui: &mut Ui, m: &MediaItem, size: egui::Vec2) {
    let (r, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());
    let on = app.pool_pick.contains(&m.id);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &m.name));
    if !ui.is_rect_visible(r) {
        return;
    }
    let p = ui.painter().clone();
    if on || resp.hovered() {
        p.rect_filled(r, 5.0, if on { th().accent_dark } else { th().hover });
    }
    let pic = Rect::from_min_size(r.min + vec2(4.0, 4.0), vec2(size.x - 8.0, 56.0));
    p.rect_filled(pic, 3.0, Color32::BLACK);
    if app.is_offline(&m.path) {
        p.rect_filled(pic, 3.0, th().clip_offline);
        label_at(&p, pic.center(), Align2::CENTER_CENTER, "Offline", 11.0, th().bright);
    } else if m.has_video() {
        // The picture a little into the clip says more than a black first frame.
        if let Some(f) = app.thumbs.get(m, m.duration_us / 10) {
            let key = format!("pool{}", m.id);
            let id = texture(app, &key, 1, [f.w, f.h], || f.data.clone());
            let k = (pic.width() / f.w as f32).min(pic.height() / THUMB_HEIGHT as f32);
            let at = Rect::from_center_size(pic.center(), vec2(f.w as f32, f.h as f32) * k);
            p.image(id, at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
    } else {
        let pcm = app.store.open(m);
        let n = pic.width() as i64;
        for x in 0..n {
            let (a, b) = pcm.peak(m.duration_us * x / n, m.duration_us * (x + 1) / n);
            let c = pic.center().y;
            let px = pic.left() + x as f32 + 0.5;
            p.vline(px, c - b * 26.0..=c - a * 26.0 + 1.0, egui::Stroke::new(1.0, th().good));
        }
    }
    if m.kind != MediaKind::Image {
        let s = m.duration_us / 1_000_000;
        let text = format!("{}:{:02}", s / 60, s % 60);
        let g = p.layout_no_wrap(text, FontId::proportional(10.0), Color32::WHITE);
        let b = Rect::from_min_size(pic.max - g.size() - vec2(7.0, 4.0), g.size() + vec2(5.0, 2.0));
        p.rect_filled(b, 2.0, Color32::from_black_alpha(170));
        p.galley(b.min + vec2(2.5, 1.0), g, Color32::WHITE);
    }
    let g = fit_text(&p, &m.name, FontId::proportional(11.0), th().text, size.x - 8.0);
    p.galley(pos2(r.center().x - g.size().x / 2.0, pic.max.y + 5.0), g, th().text);

    let resp = resp.on_hover_ui(|ui| {
        ui.label(egui::RichText::new(&m.name).strong());
        if m.has_video() {
            ui.label(format!("{}×{}  {} fps  {}", m.width, m.height, m.fps.label(), m.codec));
        } else {
            ui.label(m.codec.clone());
        }
        ui.label(egui::RichText::new(m.path.display().to_string()).color(th().dim).small());
    });
    if resp.clicked() {
        let add = ui.input(|i| i.modifiers.command || i.modifiers.shift);
        if !add {
            app.pool_pick = vec![m.id];
        } else if on {
            app.pool_pick.retain(|i| *i != m.id);
        } else {
            app.pool_pick.push(m.id);
        }
    }
    if resp.double_clicked() {
        app.load_source(m.id);
    }
    if resp.drag_started() {
        if !on {
            app.pool_pick = vec![m.id];
        }
        resp.dnd_set_drag_payload(Payload::Media(m.id));
    }
    resp.context_menu(|ui| {
        if !app.pool_pick.contains(&m.id) {
            app.pool_pick = vec![m.id];
        }
        let picked: Vec<_> = app.pool_pick.iter().map(|i| (*i, None)).collect();
        if ui.button(tr("Open in Source Viewer")).clicked() {
            app.load_source(m.id);
            ui.close();
        }
        if ui.button(tr("Append to Timeline")).clicked() {
            app.place(picked.clone(), SourceEdit::Append, None);
            ui.close();
        }
        if ui.button(tr("Insert at Playhead")).clicked() {
            app.place(picked.clone(), SourceEdit::Insert, None);
            ui.close();
        }
        ui.separator();
        for id in ["multicam", "proxies", "forget-proxies"] {
            super::top::entry(app, ui, id);
        }
        if ui.button(tr("Rename…")).clicked() {
            app.dialog = Some(Dialog::Rename(Renaming::Media(m.id), m.name.clone()));
            ui.close();
        }
        if ui.button(tr("Relink…")).clicked() {
            app.relink_dialog(m.id);
            ui.close();
        }
        if ui.button(tr("Remove from Pool")).clicked() {
            let ids = app.pool_pick.clone();
            if ids.iter().any(|i| app.doc.project().is_media_used(*i)) {
                app.complain("This media is used in a timeline. Delete its clips first.");
            } else {
                app.edit_project("Remove Media", |p| {
                    p.media.retain(|m| !ids.contains(&m.id));
                    Ok(())
                });
                if app.source.as_ref().is_some_and(|s| ids.contains(&s.media)) {
                    app.source = None;
                    app.viewer = Viewer::Timeline;
                }
                app.pool_pick.clear();
            }
            ui.close();
        }
    });
}

fn library(app: &mut App, ui: &mut Ui) {
    let find = app.search.to_lowercase();
    let mut group = |ui: &mut Ui, title: &str, items: Vec<LibraryItem>| {
        let items: Vec<_> = items.into_iter().filter(|i| i.label().to_lowercase().contains(&find)).collect();
        if items.is_empty() {
            return;
        }
        section(ui, title, |ui| {
            for i in items {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 23.0), Sense::click_and_drag());
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, i.label()));
                if resp.hovered() || resp.dragged() {
                    ui.painter().rect_filled(r, 4.0, th().hover);
                }
                let mark = Rect::from_center_size(pos2(r.left() + 14.0, r.center().y), vec2(14.0, 10.0));
                let c = match i {
                    LibraryItem::Title(_) => th().clip_title,
                    LibraryItem::Generator(_) => th().clip_solid,
                    LibraryItem::Composition => th().clip_nested,
                    LibraryItem::AudioEffect(_) => th().clip_audio,
                    LibraryItem::Solid => th().clip_solid,
                    LibraryItem::Adjustment => th().clip_adjust,
                    LibraryItem::Effect(_) => th().accent,
                    LibraryItem::Transition(_) => th().selected,
                };
                ui.painter().rect_filled(mark, 2.0, c);
                label_at(ui.painter(), pos2(r.left() + 30.0, r.center().y), Align2::LEFT_CENTER, i.label(), 12.5, th().text);
                let resp = resp.on_hover_text(tr("Double-click to use it, or drag it to the timeline"));
                if resp.double_clicked() {
                    app.add_library(i);
                }
                resp.dnd_set_drag_payload(Payload::Library(i));
            }
        });
    };
    use LibraryItem::*;
    group(ui, "Titles", (0..yc_core::Title::presets().len()).map(Title).collect());
    group(ui, "Generators", [Solid, Adjustment, Composition].into_iter().chain(GeneratorKind::ALL.iter().map(|g| Generator(*g))).collect());
    group(ui, "Transitions", TransitionKind::VIDEO.iter().chain(TransitionKind::AUDIO).map(|t| Transition(*t)).collect());
    for g in EffectGroup::ALL {
        group(ui, g.label(), EffectKind::ALL.iter().filter(|e| e.group() == g).map(|e| Effect(*e)).collect());
    }
    group(ui, "Audio Effects", AudioFxKind::ALL.iter().filter(|e| **e != AudioFxKind::Plugin).map(|e| AudioEffect(*e)).collect());
}
