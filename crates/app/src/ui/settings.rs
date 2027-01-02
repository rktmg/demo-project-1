// SPDX-License-Identifier: GPL-3.0-or-later
//! The window with the user's own settings, the command palette and the edit index.

use super::widgets::*;
use crate::app::*;
use crate::commands::ALL;
use crate::lang::tr;
use crate::prefs::{KeySet, Language, Look};
use crate::theme::*;
use eframe::egui::{self, vec2, Align2, Key, RichText, Sense, Ui};
use yc_core::time::timecode;
use yc_core::*;

const ACCENTS: [[u8; 3]; 8] = [[74, 146, 255], [46, 170, 150], [112, 176, 80], [226, 160, 50], [234, 106, 70], [220, 80, 130], [160, 110, 230], [130, 146, 170]];
const PAGES: [&str; 5] = ["General", "Editing", "Playback", "Media", "Sound"];

/// The rows of the settings window. Changes work at once.
pub fn preferences(app: &mut App, ui: &mut Ui, page: &mut usize) {
    ui.horizontal(|ui| {
        for (i, p) in PAGES.iter().enumerate() {
            if tab(ui, tr(p), *page == i).clicked() {
                *page = i;
            }
        }
    });
    ui.separator();
    ui.add_space(4.0);
    let mut p = app.prefs.clone();
    let row = |ui: &mut Ui, label: &str, f: &mut dyn FnMut(&mut Ui)| {
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(vec2(190.0, 20.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.set_min_width(190.0);
                ui.label(tr(label));
            });
            f(ui);
        });
        ui.add_space(3.0);
    };
    ui.set_min_height(250.0);
    match *page {
        0 => {
            row(ui, "Language", &mut |ui| {
                for l in Language::ALL {
                    ui.selectable_value(&mut p.language, l, l.label());
                }
            });
            row(ui, "Look", &mut |ui| {
                for l in Look::ALL {
                    ui.selectable_value(&mut p.look, l, tr(l.label()));
                }
            });
            row(ui, "Accent Color", &mut |ui| {
                for c in ACCENTS {
                    let (r, resp) = ui.allocate_exact_size(vec2(20.0, 20.0), Sense::click());
                    ui.painter().circle_filled(r.center(), 7.0, egui::Color32::from_rgb(c[0], c[1], c[2]));
                    if p.accent == c {
                        ui.painter().circle_stroke(r.center(), 9.0, egui::Stroke::new(1.5, th().bright));
                    }
                    if resp.clicked() {
                        p.accent = c;
                    }
                }
                ui.color_edit_button_srgb(&mut p.accent).named("Accent Color");
            });
            row(ui, "Interface Size", &mut |ui| {
                for s in [0.8, 0.9, 1.0, 1.15, 1.3, 1.5] {
                    ui.selectable_value(&mut p.scale, s, format!("{:.0} %", s * 100.0));
                }
            });
            row(ui, "Shortcuts", &mut |ui| {
                for k in KeySet::ALL {
                    ui.selectable_value(&mut p.keys, k, tr(k.label()));
                }
            });
        }
        1 => {
            row(ui, "Save a Copy Every", &mut |ui| drop(ui.add(egui::DragValue::new(&mut p.autosave_seconds).range(5..=600).suffix(" s")).named("Save a Copy Every")));
            row(ui, "Earlier Versions to Keep", &mut |ui| drop(ui.add(egui::DragValue::new(&mut p.backups).range(0..=200)).named("Earlier Versions to Keep")));
            row(ui, "Length of Still Pictures", &mut |ui| drop(ui.add(egui::DragValue::new(&mut p.still_seconds).range(0.1..=600.0).speed(0.1).suffix(" s")).named("Length of Still Pictures")));
            row(ui, "Length of Transitions", &mut |ui| {
                ui.add(egui::DragValue::new(&mut p.transition_frames).range(0..=500)).named("Length of Transitions");
                ui.label(RichText::new(tr("frames, 0 = one second")).color(th().dim).small());
            });
            row(ui, "Timeline Shows", &mut |ui| {
                ui.checkbox(&mut p.timeline_thumbnails, tr("Pictures"));
                ui.checkbox(&mut p.waveforms, tr("Waveforms"));
            });
        }
        2 => {
            row(ui, "Graphics Card", &mut |ui| {
                ui.checkbox(&mut p.gpu, tr("Make pictures on it"));
                ui.add_enabled_ui(p.gpu, |ui| ui.checkbox(&mut p.precise, tr("32 bits per channel")));
            });
            let name = app.engines.name().unwrap_or_default();
            row(ui, "In Use", &mut |ui| drop(ui.label(RichText::new(&name).color(th().dim))));
            row(ui, "Memory for Pictures", &mut |ui| drop(ui.add(egui::DragValue::new(&mut p.cache).range(64..=65536).speed(16.0).suffix(" MB")).named("Memory for Pictures")));
            row(ui, "", &mut |ui| drop(ui.checkbox(&mut p.cache_idle, tr("Make pictures ahead while nothing happens"))));
            row(ui, "Viewer", &mut |ui| drop(ui.checkbox(&mut p.safe_areas, tr("Safe areas"))));
        }
        3 => {
            row(ui, "Decoding", &mut |ui| drop(ui.checkbox(&mut p.hardware_decoding, tr("Use the graphics card to read films"))));
            row(ui, "Proxies", &mut |ui| drop(ui.checkbox(&mut p.use_proxies, tr("Use them in the viewer"))));
            row(ui, "Height of Proxies", &mut |ui| {
                for h in [360, 540, 720, 1080] {
                    ui.selectable_value(&mut p.proxy_height, h, format!("{h}"));
                }
            });
        }
        _ => {
            row(ui, "Microphone", &mut |ui| {
                let now = if p.microphone.is_empty() { tr("Of the system").to_string() } else { p.microphone.clone() };
                egui::ComboBox::from_id_salt("microphone").selected_text(now).width(230.0).show_ui(ui, |ui| {
                    // Asking the devices takes a moment, so it is done when the list opens.
                    if app.sound.microphones.is_empty() {
                        app.sound.microphones = crate::audio_in::microphones();
                    }
                    ui.selectable_value(&mut p.microphone, String::new(), tr("Of the system"));
                    for m in &app.sound.microphones {
                        ui.selectable_value(&mut p.microphone, m.clone(), m);
                    }
                }).response.named("Microphone");
            });
            row(ui, "Playhead", &mut |ui| drop(ui.checkbox(&mut p.scrub_sound, tr("Heard while it is dragged"))));
            plugins(app, ui, &mut p.plugin_folders);
        }
    }
    // A slider that is still held would build everything anew with each step.
    if p != app.prefs {
        app.prefs = p;
        app.apply_prefs();
    }
}

fn plugins(app: &mut App, ui: &mut Ui, folders: &mut Vec<std::path::PathBuf>) {
    ui.add_space(6.0);
    ui.label(RichText::new(tr("CLAP Plug-ins")).strong());
    let list = app.plugins();
    let text = if list.is_empty() { tr("None found in the usual folders.").to_string() } else { list.iter().map(|p| p.name.clone()).collect::<Vec<_>>().join(", ") };
    ui.label(RichText::new(text).color(th().dim).small());
    let mut gone = None;
    for (i, f) in folders.iter().enumerate() {
        ui.horizontal(|ui| {
            if ui.small_button("×").clicked() {
                gone = Some(i);
            }
            ui.label(f.display().to_string());
        });
    }
    if let Some(i) = gone {
        folders.remove(i);
        app.forget_plugins();
    }
    ui.horizontal(|ui| {
        if ui.button(tr("Add Folder…")).clicked() {
            app.plugin_folder_dialog();
        }
        if ui.button(tr("Look Again")).clicked() {
            app.forget_plugins();
        }
    });
}

/// All commands by name. Returns whether it stays open.
pub fn palette(app: &mut App, ui: &mut Ui, text: &mut String, chosen: &mut usize) -> bool {
    ui.set_width(440.0);
    let field = ui.add(egui::TextEdit::singleline(text).hint_text(tr("Find a command, effect, title or transition")).desired_width(f32::INFINITY)).named("Find a command");
    if !field.has_focus() {
        field.request_focus();
    }
    if field.changed() {
        *chosen = 0;
    }
    let words: Vec<String> = text.to_lowercase().split_whitespace().map(String::from).collect();
    enum Found {
        Command(&'static crate::commands::Command),
        Thing(LibraryItem),
    }
    let fits = |label: &str| words.iter().all(|w| label.to_lowercase().contains(w) || tr(label).to_lowercase().contains(w));
    let mut list: Vec<Found> = ALL
        .iter()
        .filter(|c| c.id != "palette" && c.page.is_none_or(|p| p == app.page) && fits(c.label))
        .map(Found::Command)
        .collect();
    // Effects, titles and the like come after what the program does, and only when asked for.
    if !words.is_empty() {
        list.extend(super::browser::everything().into_iter().filter(|i| fits(i.label())).map(Found::Thing));
    }
    let (up, down, enter) = ui.input(|i| (i.key_pressed(Key::ArrowUp), i.key_pressed(Key::ArrowDown), i.key_pressed(Key::Enter)));
    if down {
        *chosen += 1;
    }
    if up {
        *chosen = chosen.saturating_sub(1);
    }
    *chosen = (*chosen).min(list.len().saturating_sub(1));
    let mut run = enter.then_some(*chosen).filter(|i| *i < list.len());
    egui::ScrollArea::vertical().max_height(360.0).auto_shrink([false, true]).show(ui, |ui| {
        if list.is_empty() {
            ui.label(RichText::new(tr("Nothing found")).color(th().dim));
        }
        for (i, f) in list.iter().enumerate() {
            let (label, on, side) = match f {
                Found::Command(c) => (c.label, (c.on)(app), app.keymap.shown(c.id)),
                Found::Thing(t) => (t.label(), true, tr(kind_of(*t)).to_string()),
            };
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), size::LINE), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, format!("Run {label}")));
            if i == *chosen || resp.hovered() {
                ui.painter().rect_filled(r, size::ROUND, if i == *chosen { th().accent.gamma_multiply(0.3) } else { th().hover });
            }
            let color = if on { th().text } else { th().dim };
            label_at(ui.painter(), r.left_center() + vec2(8.0, 0.0), Align2::LEFT_CENTER, tr(label), 13.0, color);
            label_at(ui.painter(), r.right_center() - vec2(8.0, 0.0), Align2::RIGHT_CENTER, &side, 11.0, th().dim);
            if (up || down) && i == *chosen {
                resp.scroll_to_me(None);
            }
            if resp.clicked() {
                run = Some(i);
            }
        }
    });
    match run.map(|i| &list[i]) {
        Some(Found::Command(c)) => {
            if (c.on)(app) {
                (c.run)(app);
            }
            false
        }
        Some(Found::Thing(t)) => {
            app.add_library(*t);
            false
        }
        None => true,
    }
}

fn kind_of(i: LibraryItem) -> &'static str {
    match i {
        LibraryItem::Title(_) => "Title",
        LibraryItem::Effect(_) => "Effect",
        LibraryItem::Transition(_) => "Transition",
        LibraryItem::AudioEffect(_) => "Audio effect",
        LibraryItem::Look(_) => "Look",
        _ => "Graphic",
    }
}

/// Every clip of the timeline in its order; a click goes there.
pub fn edit_index(app: &mut App, ctx: &egui::Context) {
    if !app.index_open {
        return;
    }
    let mut open = true;
    egui::Window::new(tr("Edit Index")).id(egui::Id::unique("edit index")).open(&mut open).default_size([560.0, 340.0]).show(ctx, |ui| {
        let t = app.t().clone();
        let mut rows: Vec<(String, std::sync::Arc<Clip>)> = Vec::new();
        for r in t.track_refs() {
            let track = t.track(r).unwrap();
            rows.extend(track.clips.iter().map(|c| (r.label(), c.clone())));
        }
        rows.sort_by_key(|r| r.1.start);
        let mut go = None;
        egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, 18.0, rows.len(), |ui, range| {
            egui::Grid::new("index").num_columns(5).striped(true).start_row(range.start).show(ui, |ui| {
                for (track, c) in &rows[range] {
                    let on = app.pick.has(c.id);
                    let tc = |f: i64| timecode(t.start_timecode + f, t.fps);
                    ui.label(track);
                    if ui.selectable_label(on, &c.name).clicked() {
                        go = Some(c.clone());
                    }
                    ui.monospace(tc(c.start));
                    ui.monospace(tc(c.end()));
                    ui.monospace(timecode(c.duration, t.fps));
                    ui.end_row();
                }
            });
        });
        if let Some(c) = go {
            app.pick = Pick::Clips(vec![c.id]);
            app.viewer = Viewer::Timeline;
            app.go(c.start);
        }
    });
    app.index_open = open;
}
