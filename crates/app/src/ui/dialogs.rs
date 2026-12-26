// SPDX-License-Identifier: GPL-3.0-or-later
use crate::app::*;
use super::widgets::Named;
use crate::lang::tr;
use crate::theme::*;
use eframe::egui::{self, vec2, Context, Key, Modal, RichText, Sense, Ui};
use yc_core::*;

pub fn edit_marker(app: &mut App, frame: i64) {
    if let Some((index, m)) = app.t().markers.iter().enumerate().find(|m| m.1.frame == frame) {
        app.dialog = Some(Dialog::Marker { index, name: m.name.clone(), note: m.note.clone(), color: m.color });
    }
}

fn buttons(ui: &mut Ui, f: impl FnOnce(&mut Ui)) {
    ui.add_space(12.0);
    ui.horizontal(|ui| ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), f));
}

fn main_button(ui: &mut Ui, text: &str) -> bool {
    let b = egui::Button::new(RichText::new(text).strong().color(th().bright)).fill(th().accent_dark);
    ui.add(b).clicked()
}

const RATES: [Rational; 8] = [
    Rational::new(24000, 1001),
    Rational::new(24, 1),
    Rational::new(25, 1),
    Rational::new(30000, 1001),
    Rational::new(30, 1),
    Rational::new(50, 1),
    Rational::new(60000, 1001),
    Rational::new(60, 1),
];

const SIZES: [(&str, u32, u32); 7] = [
    ("HD 1920×1080", 1920, 1080),
    ("UHD 3840×2160", 3840, 2160),
    ("HD 1280×720", 1280, 720),
    ("Vertical 1080×1920", 1080, 1920),
    ("Square 1080×1080", 1080, 1080),
    ("Portrait 1080×1350", 1080, 1350),
    ("Cinema 2048×858", 2048, 858),
];

pub fn show(app: &mut App, ctx: &Context) {
    let Some(mut d) = app.dialog.take() else { return };
    let mut keep = true;
    let enter = ctx.input(|i| i.key_pressed(Key::Enter));
    let r = Modal::new(egui::Id::unique("dialog")).show(ctx, |ui| {
        ui.set_max_width(460.0);
        match &mut d {
            Dialog::Message(title, text) => {
                ui.heading(title.as_str());
                ui.add_space(6.0);
                ui.label(text.as_str());
                buttons(ui, |ui| {
                    if main_button(ui, tr("OK")) || enter {
                        keep = false;
                    }
                });
            }
            Dialog::Unsaved(after) => {
                ui.heading(tr("Save the changes?"));
                ui.add_space(6.0);
                ui.label(format!("“{}” has changes that are not saved.", app.doc.project().name));
                buttons(ui, |ui| {
                    if main_button(ui, tr("Save")) || enter {
                        app.save(Some(after.clone()));
                        keep = false;
                    }
                    if ui.button(tr("Cancel")).clicked() {
                        keep = false;
                    }
                    if ui.button(tr("Don’t Save")).clicked() {
                        app.proceed(after.clone());
                        keep = false;
                    }
                });
            }
            Dialog::Recover(file) => {
                ui.heading(tr("Recover unsaved work?"));
                ui.add_space(6.0);
                ui.label(tr("The last session did not end normally. A copy of its unsaved project was kept."));
                buttons(ui, |ui| {
                    if main_button(ui, tr("Recover")) || enter {
                        app.recover(file);
                        keep = false;
                    }
                    if ui.button(tr("Discard")).clicked() {
                        app.drop_recovery();
                        keep = false;
                    }
                });
            }
            Dialog::Speed { ids, percent, reverse, ripple } => {
                ui.heading(tr("Change Clip Speed"));
                ui.add_space(6.0);
                egui::Grid::new("speed").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                    ui.label(tr("Speed"));
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(percent).speed(1.0).range(1.0..=10000.0).suffix(" %")).named("Speed");
                        for p in [50.0, 100.0, 200.0, 400.0] {
                            if ui.small_button(format!("{p} %")).clicked() {
                                *percent = p;
                            }
                        }
                    });
                    ui.end_row();
                    ui.label(tr("Direction"));
                    ui.checkbox(reverse, tr("Play backwards"));
                    ui.end_row();
                    ui.label(tr("Timeline"));
                    ui.checkbox(ripple, tr("Move later clips (ripple)"));
                    ui.end_row();
                });
                ui.label(RichText::new(tr("The sound keeps its pitch, unless Pitch Follows is on in the inspector.")).color(th().dim).small());
                buttons(ui, |ui| {
                    if main_button(ui, tr("Change")) || enter {
                        let (ids, s, r, rip) = (ids.clone(), *percent / 100.0, *reverse, *ripple);
                        app.edit("Change Speed", |t| t.set_speed(&ids, s, r, rip));
                        keep = false;
                    }
                    if ui.button(tr("Cancel")).clicked() {
                        keep = false;
                    }
                });
            }
            Dialog::Settings { fps, width, height, name } => {
                ui.heading(tr("Timeline Settings"));
                ui.add_space(6.0);
                let has_clips = app.t().duration() > 0;
                egui::Grid::new("settings").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
                    ui.label(tr("Name"));
                    ui.text_edit_singleline(name).named("Name");
                    ui.end_row();
                    ui.label(tr("Resolution"));
                    ui.horizontal(|ui| {
                        ui.add(egui::DragValue::new(width).range(16..=16384)).named("Width");
                        ui.label("×");
                        ui.add(egui::DragValue::new(height).range(16..=16384)).named("Height");
                        ui.menu_button(tr("Presets"), |ui| {
                            for (n, w, h) in SIZES {
                                if ui.button(n).clicked() {
                                    (*width, *height) = (w, h);
                                    ui.close();
                                }
                            }
                        });
                    });
                    ui.end_row();
                    ui.label(tr("Frame rate"));
                    ui.add_enabled_ui(!has_clips, |ui| {
                        egui::ComboBox::from_id_salt("fps").selected_text(fps.label()).show_ui(ui, |ui| {
                            for r in RATES {
                                ui.selectable_value(fps, r, r.label());
                            }
                        }).response.named("Frame rate");
                    });
                    ui.end_row();
                });
                if has_clips {
                    ui.label(RichText::new(tr("The frame rate is fixed once a timeline has clips.")).color(th().dim).small());
                }
                buttons(ui, |ui| {
                    if main_button(ui, tr("Apply")) || enter {
                        let (f, w, h, n) = (*fps, *width & !1, *height & !1, name.trim().to_string());
                        app.edit("Timeline Settings", |t| {
                            if t.fps != f {
                                t.fps = f;
                                t.start_timecode = 3600 * f.timecode_base();
                            }
                            (t.width, t.height) = (w, h);
                            if !n.is_empty() {
                                t.name = n;
                            }
                            Ok(())
                        });
                        keep = false;
                    }
                    if ui.button(tr("Cancel")).clicked() {
                        keep = false;
                    }
                });
            }
            Dialog::Marker { index, name, note, color } => {
                ui.heading(tr("Marker"));
                ui.add_space(6.0);
                ui.text_edit_singleline(name).named("Name");
                ui.add(egui::TextEdit::multiline(note).hint_text(tr("Note")).desired_rows(3)).named("Note");
                ui.horizontal(|ui| {
                    for c in MARKER_COLORS {
                        let (r, resp) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
                        ui.painter().rect_filled(r.shrink(2.0), 4.0, egui::Color32::from_rgb(c[0], c[1], c[2]));
                        if *color == c {
                            super::widgets::outline(ui.painter(), r, th().bright, 1.5);
                        }
                        if resp.clicked() {
                            *color = c;
                        }
                    }
                });
                buttons(ui, |ui| {
                    if main_button(ui, tr("Save")) {
                        let (i, n, t, c) = (*index, name.clone(), note.clone(), *color);
                        app.edit("Edit Marker", |tl| {
                            let m = tl.markers.get_mut(i).ok_or(EditError::NoSuchClip)?;
                            (m.name, m.note, m.color) = (n, t, c);
                            Ok(())
                        });
                        keep = false;
                    }
                    if ui.button(tr("Cancel")).clicked() {
                        keep = false;
                    }
                    if ui.button(tr("Delete")).clicked() {
                        let i = *index;
                        app.edit("Delete Marker", |t| {
                            if i < t.markers.len() {
                                t.markers.remove(i);
                            }
                            Ok(())
                        });
                        keep = false;
                    }
                });
            }
            Dialog::Rename(what, text) => {
                ui.heading(tr("Rename"));
                ui.add_space(6.0);
                let r = ui.add(egui::TextEdit::singleline(text).desired_width(320.0)).named("Name");
                if !r.has_focus() && !r.lost_focus() {
                    r.request_focus();
                }
                buttons(ui, |ui| {
                    if main_button(ui, tr("Rename")) || enter {
                        let (what, n) = (*what, text.trim().to_string());
                        if !n.is_empty() {
                            app.edit_project("Rename", |p| {
                                match what {
                                    Renaming::Still(id) => p.stills.iter_mut().filter(|s| s.id == id).for_each(|s| s.name = n.clone()),
                                    Renaming::Clip(id) => {
                                        p.timeline_mut().clip_mut(id).ok_or(EditError::NoSuchClip)?.name = n;
                                    }
                                    Renaming::Media(id) => {
                                        let m = p.media.iter_mut().find(|m| m.id == id).ok_or(EditError::NoSuchClip)?;
                                        std::sync::Arc::make_mut(m).name = n;
                                    }
                                    Renaming::Bus(id) => p.timeline_mut().buses.iter_mut().filter(|b| b.id == id).for_each(|b| b.name = n.clone()),
                                }
                                Ok(())
                            });
                        }
                        keep = false;
                    }
                    if ui.button(tr("Cancel")).clicked() {
                        keep = false;
                    }
                });
            }
            Dialog::Multicam { media, by } => {
                ui.heading(tr("New Multicam Clip"));
                ui.add_space(6.0);
                let p = app.doc.project().clone();
                for (i, m) in media.iter().enumerate() {
                    let name = p.media_item(*m).map_or("", |m| m.name.as_str());
                    ui.label(format!("{} {}: {name}", tr("Angle"), i + 1));
                }
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.label(tr("Line up by"));
                    for b in crate::nested::SyncBy::ALL {
                        ui.selectable_value(by, b, tr(b.label()));
                    }
                });
                ui.add_space(4.0);
                ui.label(RichText::new(tr("The clip is put at the end of the timeline. Click a camera in the viewer to cut to it while playing.")).color(th().dim).small());
                buttons(ui, |ui| {
                    if main_button(ui, tr("Create")) || enter {
                        app.make_multicam(media.clone(), *by);
                        keep = false;
                    }
                    if ui.button(tr("Cancel")).clicked() {
                        keep = false;
                    }
                });
            }
            Dialog::Preferences(page) => {
                ui.set_width(560.0);
                ui.heading(tr("Preferences"));
                ui.add_space(6.0);
                super::settings::preferences(app, ui, page);
                buttons(ui, |ui| {
                    if main_button(ui, tr("Close")) {
                        keep = false;
                    }
                });
            }
            Dialog::Palette(text, chosen) => keep = super::settings::palette(app, ui, text, chosen),
            Dialog::Shortcuts => {
                ui.set_width(520.0);
                ui.heading(tr("Keyboard Shortcuts"));
                ui.add_space(6.0);
                super::shortcuts::show(app, ui);
                buttons(ui, |ui| {
                    if main_button(ui, tr("Close")) || enter {
                        keep = false;
                    }
                });
            }
        }
    });
    // Escape or a click beside it closes everything but a question that must be answered.
    if r.should_close() && !matches!(d, Dialog::Recover(_)) && !super::shortcuts::is_waiting(ctx) {
        keep = false;
    }
    if keep && app.dialog.is_none() {
        app.dialog = Some(d);
    }
}
