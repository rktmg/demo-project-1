// SPDX-License-Identifier: GPL-3.0-or-later
use super::widgets::*;
use crate::app::*;
use crate::theme::*;
use eframe::egui::{self, pos2, vec2, Rect, RichText, Sense, Ui};
use serde::{Deserialize, Serialize};
use std::sync::atomic::Ordering;
use yc_core::time::timecode;
use crate::lang::tr;
use yc_render::{Format, Quality, Subtitles};

/// A kind of export: what it is for and the settings that belong to it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    pub name: String,
    pub format: String,
    pub quality: u8,
    /// The shorter side of the picture, 0 = as the timeline.
    pub short: u32,
    pub bitrate: u32,
    /// LUFS, 0 = as it is.
    pub loudness: f64,
}

/// The kinds most films are made for: name, what it is, format, quality, short side, loudness.
const READY: [(&str, &str, Format, Quality, u32, f64); 8] = [
    ("YouTube 1080p", "MP4, loudness of YouTube", Format::H264, Quality::High, 1080, -14.0),
    ("YouTube 4K", "MP4 with H.265, large and sharp", Format::H265, Quality::High, 2160, -14.0),
    ("Shorts, Reels, TikTok", "MP4, 1080 wide on upright films", Format::H264, Quality::High, 1080, -14.0),
    ("Small File to Send", "MP4, 720 lines", Format::H264, Quality::Small, 720, -16.0),
    ("Master Copy", "ProRes 422 HQ, for archives and other programs", Format::ProResHq, Quality::High, 0, 0.0),
    ("Podcast", "MP3, sound only", Format::Mp3, Quality::High, 0, -16.0),
    ("Sound as WAV", "Without loss", Format::Wav, Quality::High, 0, 0.0),
    ("Animated GIF", "Without sound, 480 lines", Format::Gif, Quality::Medium, 480, 0.0),
];

fn quality(n: u8) -> Quality {
    Quality::ALL.get(n as usize).copied().unwrap_or(Quality::High)
}

impl Kept {
    fn ready(i: usize) -> Self {
        let (name, _, f, q, short, loudness) = READY[i];
        Self { name: name.into(), format: f.name().into(), quality: Quality::ALL.iter().position(|x| *x == q).unwrap_or(0) as u8, short, bitrate: 0, loudness }
    }

    /// Lines of the film when its shorter side is `short`.
    fn height(&self, t: &yc_core::Timeline) -> u32 {
        match self.short {
            0 => 0,
            s if t.height > t.width => (s as f64 * t.height as f64 / t.width as f64 / 2.0).round() as u32 * 2,
            s => s,
        }
    }

    pub fn put(&self, app: &mut App) {
        let h = self.height(app.t());
        let own = app.t().height;
        let d = &mut app.deliver;
        d.format = Format::from_name(&self.format).unwrap_or(Format::H264);
        // The size of the timeline itself is the better name for the same thing.
        (d.quality, d.height, d.bitrate, d.loudness) = (quality(self.quality), if h == own { 0 } else { h }, self.bitrate, self.loudness);
    }

    fn is_set(&self, app: &App) -> bool {
        let d = &app.deliver;
        let h = self.height(app.t());
        d.format.name() == self.format && d.quality == quality(self.quality) && d.bitrate == self.bitrate && d.loudness == self.loudness && (d.height == h || d.height == 0 && h == app.t().height)
    }
}

/// The left column: kinds of export. Ticked ones are exported together.
pub fn presets(app: &mut App, ui: &mut Ui) {
    panel_title(ui, "What Is It For?", |_| {});
    egui::Frame::new().inner_margin(egui::Margin { left: 12, right: 8, top: 8, bottom: 0 }).show(ui, |ui| {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for (i, r) in READY.iter().enumerate() {
                let sign = match r.2.group() {
                    yc_render::FormatGroup::Sound => Icon::Music,
                    yc_render::FormatGroup::Master => Icon::Folder,
                    _ if r.0.starts_with("Shorts") => Icon::Frame,
                    _ => Icon::Film,
                };
                preset(app, ui, &Kept::ready(i), sign, r.1, false);
            }
            let own = app.prefs.export_presets.clone();
            ui.add_space(6.0);
            section(ui, "Your Own", |ui| {
                for k in &own {
                    let f = Format::from_name(&k.format).map_or("", |f| f.label());
                    preset(app, ui, k, Icon::StarLine, f, true);
                }
                if labelled(ui, Icon::Plus, "Keep These Settings", "As a kind of export of your own").clicked() {
                    let d = &app.deliver;
                    let n = own.len() + 1;
                    let t = app.t();
                    let short = if d.height == 0 { 0 } else if t.height > t.width { (d.height as f64 * t.width as f64 / t.height as f64).round() as u32 } else { d.height };
                    let q = Quality::ALL.iter().position(|q| *q == d.quality).unwrap_or(0) as u8;
                    let k = Kept { name: format!("{} {n}", tr("My export")), format: d.format.name().into(), quality: q, short, bitrate: d.bitrate, loudness: d.loudness };
                    app.prefs.export_presets.push(k);
                }
            });
            let ticked: Vec<Kept> = (0..READY.len()).map(Kept::ready).chain(app.prefs.export_presets.clone()).filter(|k| app.ticked.contains(&k.name)).collect();
            if !ticked.is_empty() {
                ui.add_space(8.0);
                let text = format!("{} ({})", tr("Export the Ticked Ones"), ticked.len());
                if primary(ui, &text, vec2(ui.available_width(), 32.0)).clicked() {
                    app.export_kinds(&ticked);
                }
            }
        });
    });
}

fn preset(app: &mut App, ui: &mut Ui, k: &Kept, icon: Icon, text: &str, own: bool) {
    let ok = Format::from_name(&k.format).is_some_and(|f| f.is_available());
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), Sense::click());
    let on = k.is_set(app);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ok, on, format!("Preset {}", k.name)));
    ui.painter().rect_filled(r, size::ROUND_CARD, if on { th().accent.gamma_multiply(0.2) } else if resp.hovered() { th().hover } else { th().header });
    if on {
        ui.painter().rect_stroke(r, size::ROUND_CARD, egui::Stroke::new(1.0, th().accent), egui::StrokeKind::Inside);
    }
    let c = if ok { th().bright } else { th().gray(90) };
    draw_icon(ui.painter(), Rect::from_center_size(pos2(r.left() + 20.0, r.center().y), vec2(17.0, 17.0)), icon, if ok { th().accent } else { th().gray(80) });
    let g = fit_text(ui.painter(), tr(&k.name), heavy(12.5), c, r.width() - 72.0);
    ui.painter().galley(pos2(r.left() + 40.0, r.top() + 7.0), g, c);
    let text = if ok { tr(text) } else { tr("This FFmpeg cannot make it") };
    let g = fit_text(ui.painter(), text, egui::FontId::proportional(11.0), th().dim, r.width() - 72.0);
    ui.painter().galley(pos2(r.left() + 40.0, r.top() + 25.0), g, th().dim);
    let mut tick = app.ticked.contains(&k.name);
    let b = Rect::from_center_size(pos2(r.right() - 18.0, r.center().y), vec2(20.0, 20.0));
    if ok && ui.put(b, egui::Checkbox::without_text(&mut tick)).on_hover_text(tr("Export several kinds together")).named(&format!("Tick {}", k.name)).changed() {
        if tick { app.ticked.push(k.name.clone()) } else { app.ticked.retain(|n| *n != k.name) }
    }
    ui.advance_cursor_after_rect(r);
    if resp.clicked() && ok {
        k.put(app);
    }
    if own {
        resp.context_menu(|ui| {
            if ui.button(tr("Remove")).clicked() {
                app.prefs.export_presets.retain(|x| x != k);
                ui.close();
            }
        });
    }
}

pub fn settings(app: &mut App, ui: &mut Ui) {
    panel_title(ui, "Export Settings", |_| {});
    egui::Frame::new().inner_margin(12.0).show(ui, |ui| {
        let w = (ui.available_width() - 100.0).clamp(180.0, 260.0);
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
        let size = vec2(ui.available_width(), 36.0);
        if ui.add_enabled_ui(len > 0, |ui| primary(ui, "Export", size)).inner.clicked() {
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
        return empty(ui, Icon::Share, "Nothing exported yet", "Exports run beside your work: you can go on editing meanwhile.");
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
