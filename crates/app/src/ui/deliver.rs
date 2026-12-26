// SPDX-License-Identifier: GPL-3.0-or-later
use super::widgets::*;
use crate::app::*;
use crate::theme::*;
use eframe::egui::{self, RichText, Ui};
use std::sync::atomic::Ordering;
use yc_core::time::timecode;
use crate::lang::tr;
use yc_render::{Format, Quality, Subtitles};

pub fn settings(app: &mut App, ui: &mut Ui) {
    panel_title(ui, "Export Settings", |_| {});
    egui::Frame::new().inner_margin(12.0).show(ui, |ui| {
        let w = 200.0;
        let row = |ui: &mut Ui, label: &str, f: &mut dyn FnMut(&mut Ui)| {
            ui.horizontal(|ui| {
                name(ui, label);
                f(ui);
            });
            ui.add_space(3.0);
        };
        row(ui, "File name", &mut |ui| {
            ui.add(egui::TextEdit::singleline(&mut app.deliver.name).desired_width(w)).named("File name");
        });
        row(ui, "Folder", &mut |ui| {
            let text = app.deliver.folder.display().to_string();
            let short = app.deliver.folder.file_name().map_or(text.clone(), |n| n.to_string_lossy().into_owned());
            if ui.add_sized([w, 20.0], egui::Button::new(short).truncate()).on_hover_text(text).clicked() {
                app.folder_dialog();
            }
        });
        row(ui, "Format", &mut |ui| {
            egui::ComboBox::from_id_salt("format").selected_text(app.deliver.format.label()).width(w).show_ui(ui, |ui| {
                for f in Format::ALL {
                    let ok = f.is_available();
                    let text = if ok { f.label().to_string() } else { format!("{} (not in this FFmpeg)", f.label()) };
                    ui.add_enabled_ui(ok, |ui| ui.selectable_value(&mut app.deliver.format, *f, text));
                }
            }).response.named("Format");
        });
        if app.deliver.format.has_quality() {
            row(ui, "Quality", &mut |ui| {
                for q in Quality::ALL {
                    ui.selectable_value(&mut app.deliver.quality, q, tr(q.label()));
                }
            });
        }
        if app.deliver.format.has_picture() {
            row(ui, "Resolution", &mut |ui| {
                let t = app.t();
                let own = format!("Timeline ({}×{})", t.width, t.height);
                let heights = [2160, 1440, 1080, 720, 480];
                let now = app.deliver.height;
                let text = if now == 0 { own.clone() } else { format!("{now}p") };
                egui::ComboBox::from_id_salt("size").selected_text(text).width(w).show_ui(ui, |ui| {
                    ui.selectable_value(&mut app.deliver.height, 0, own);
                    for h in heights {
                        ui.selectable_value(&mut app.deliver.height, h, format!("{h}p"));
                    }
                }).response.named("Resolution");
            });
            let (x, y) = app.export_size();
            row(ui, "", &mut |ui| {
                ui.label(RichText::new(format!("{x}×{y}, {} fps", app.t().fps.label())).color(th().dim).small());
            });
        }
        let d = &mut app.deliver;
        if d.format.has_quality() && d.format.has_picture() {
            row(ui, "Data Rate", &mut |ui| {
                ui.add(egui::DragValue::new(&mut d.bitrate).range(0..=400_000).speed(100.0).suffix(" kbit/s")).named("Data Rate");
                ui.label(RichText::new(tr("0 = by quality")).color(th().dim).small());
            });
        }
        if d.format.has_hardware() {
            row(ui, "Encoder", &mut |ui| drop(ui.checkbox(&mut d.hardware, tr("On the graphics card"))));
        } else {
            d.hardware = false;
        }
        if d.format.has_picture() {
            row(ui, "Subtitles", &mut |ui| {
                let names = [(Subtitles::Burn, "In the picture"), (Subtitles::Track, "As a track"), (Subtitles::File, "As a file"), (Subtitles::Off, "None")];
                let now = names.iter().find(|n| n.0 == d.subtitles).map_or("", |n| n.1);
                egui::ComboBox::from_id_salt("subtitles").selected_text(tr(now)).width(w).show_ui(ui, |ui| {
                    for (s, n) in names {
                        ui.selectable_value(&mut d.subtitles, s, tr(n));
                    }
                }).response.named("Subtitles");
            });
        }
        row(ui, "Loudness", &mut |ui| {
            let names = [(0.0, "As it is"), (-14.0, "−14 LUFS (YouTube, Spotify)"), (-16.0, "−16 LUFS (Podcasts)"), (-23.0, "−23 LUFS (EBU R128)"), (-24.0, "−24 LUFS (ATSC A/85)")];
            let now = names.iter().find(|n| n.0 == d.loudness).map_or("", |n| n.1);
            egui::ComboBox::from_id_salt("loudness").selected_text(tr(now)).width(w).show_ui(ui, |ui| {
                for (l, n) in names {
                    ui.selectable_value(&mut d.loudness, l, tr(n));
                }
            }).response.named("Loudness");
        });
        row(ui, "Files", &mut |ui| drop(ui.checkbox(&mut d.each_clip, tr("One for each clip of the first track"))));
        let marked = app.t().marked_range();
        row(ui, "Range", &mut |ui| {
            ui.selectable_value(&mut app.deliver.range_only, false, tr("Whole timeline"));
            ui.add_enabled_ui(marked.is_some(), |ui| {
                ui.selectable_value(&mut app.deliver.range_only, true, tr("In to out"));
            });
        });
        if marked.is_none() {
            app.deliver.range_only = false;
        }
        let len = match marked {
            Some((a, b)) if app.deliver.range_only => b - a,
            _ => app.t().duration(),
        };
        row(ui, "Length", &mut |ui| {
            ui.label(timecode(len, app.t().fps));
        });
        ui.add_space(8.0);
        let b = egui::Button::new(RichText::new(tr("Export")).strong().color(th().bright)).fill(th().accent_dark);
        let size = [ui.available_width(), 32.0];
        if ui.add_enabled_ui(len > 0, |ui| ui.add_sized(size, b)).inner.clicked() {
            app.start_export();
        }
    });
}

pub fn queue(app: &mut App, ui: &mut Ui) {
    panel_title(ui, "Exports", |ui| {
        let done = app.jobs.iter().any(|j| !j.is_running());
        if done && ui.button(tr("Clear finished")).clicked() {
            app.jobs.retain(Job::is_running);
        }
    });
    if app.jobs.is_empty() {
        ui.add_space(30.0);
        ui.vertical_centered(|ui| ui.label(RichText::new(tr("Nothing exported yet")).color(th().dim)));
        return;
    }
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        for j in &app.jobs {
            egui::Frame::new().inner_margin(10.0).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(egui::Label::new(RichText::new(&j.name).strong()).truncate()).on_hover_text(j.path.display().to_string());
                let s = j.state.lock();
                match &s.result {
                    None => {
                        let k = s.done as f32 / s.total.max(1) as f32;
                        ui.add(egui::ProgressBar::new(k).show_percentage().desired_height(14.0));
                        ui.horizontal(|ui| {
                            let left = if s.done > 10 {
                                let t = s.started.elapsed().as_secs_f32() * (1.0 / k - 1.0);
                                format!("about {}:{:02} left", t as u64 / 60, t as u64 % 60)
                            } else {
                                "Starting…".into()
                            };
                            ui.label(RichText::new(left).color(th().dim).small());
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if ui.small_button(tr("Cancel")).clicked() {
                                    j.cancel.store(true, Ordering::Relaxed);
                                }
                            });
                        });
                    }
                    Some((Ok(()), t)) => {
                        let size = j.path.metadata().map_or(0, |m| m.len()) as f64 / 1e6;
                        let text = format!("Done in {:.1} s, {size:.1} MB", t.as_secs_f32());
                        ui.label(RichText::new(text).color(th().good).small());
                        if !s.note.is_empty() {
                            ui.label(RichText::new(&s.note).color(th().dim).small());
                        }
                    }
                    Some((Err(e), _)) => {
                        ui.label(RichText::new(e).color(th().danger).small());
                    }
                }
            });
            ui.separator();
        }
    });
}
