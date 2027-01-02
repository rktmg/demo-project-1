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
    super::widgets::primary(ui, text, vec2(76.0, 28.0)).clicked()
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
    let frame = egui::Frame::popup(&ctx.global_style()).inner_margin(20.0).corner_radius(10.0);
    let r = Modal::new(egui::Id::unique("dialog")).frame(frame).backdrop_color(egui::Color32::from_black_alpha(130)).show(ctx, |ui| {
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
                        app.recover_left(file);
                        keep = false;
                    }
                    if ui.button(tr("Discard")).clicked() {
                        app.discard_left(file);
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
            Dialog::Folder { old, new } => {
                ui.heading(tr("Name of the Folder"));
                ui.add_space(6.0);
                let r = ui.add(egui::TextEdit::singleline(new).desired_width(320.0)).named("Name");
                if !r.has_focus() && !r.lost_focus() {
                    r.request_focus();
                }
                buttons(ui, |ui| {
                    if main_button(ui, tr("Rename")) || enter {
                        let (a, b) = (old.clone(), new.trim().to_string());
                        if !b.is_empty() && a != b {
                            app.edit_project("Rename Folder", |p| {
                                p.rename_folder(&a, &b);
                                Ok(())
                            });
                            if app.pool.folder == a {
                                app.pool.folder = b;
                            }
                        }
                        keep = false;
                    }
                    if ui.button(tr("Cancel")).clicked() {
                        keep = false;
                    }
                });
            }
            Dialog::Reframe { width, height, fill, copy } => {
                ui.heading(tr("Shape of the Film"));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    for (name, w, h, what) in SHAPES {
                        if shape_card(ui, name, (w, h), what, (*width, *height) == (w, h)) {
                            (*width, *height) = (w, h);
                        }
                    }
                });
                ui.add_space(8.0);
                if app.t().duration() > 0 {
                    ui.checkbox(fill, tr("Fill the frame: the sides are cut off instead of black bars"));
                    ui.checkbox(copy, tr("Work on a copy and keep this timeline as it is"));
                }
                ui.label(RichText::new(tr("Move each clip in the viewer afterwards to choose what is seen.")).color(th().dim).small());
                buttons(ui, |ui| {
                    if main_button(ui, tr("Change")) || enter {
                        app.reframe(*width, *height, *fill, *copy);
                        keep = false;
                    }
                    if ui.button(tr("Cancel")).clicked() {
                        keep = false;
                    }
                });
            }
            Dialog::Loudness(target) => {
                ui.heading(tr("Even Out Loudness"));
                ui.add_space(6.0);
                ui.label(tr("Measures how loud the selected clips are and sets their volume, so that none is louder than the others."));
                ui.add_space(6.0);
                for (v, name) in [(-14.0, "Loud: music and short videos"), (-16.0, "Usual: speech on the web"), (-23.0, "Quiet: television")] {
                    ui.radio_value(target, v, format!("{}  ({v:.0} LUFS)", tr(name)));
                }
                buttons(ui, |ui| {
                    if main_button(ui, tr("Change")) || enter {
                        app.even_loudness(*target);
                        keep = false;
                    }
                    if ui.button(tr("Cancel")).clicked() {
                        keep = false;
                    }
                });
            }
            Dialog::Speech { track, translate, letters } => keep = speech(app, ui, track, translate, letters, enter),
            Dialog::Versions(list) => {
                ui.heading(tr("Earlier Versions"));
                ui.add_space(6.0);
                ui.label(tr("Kept with every save and every ten minutes of work."));
                ui.add_space(6.0);
                if list.is_empty() {
                    ui.label(RichText::new(tr("There are none of this project yet.")).color(th().dim));
                }
                egui::ScrollArea::vertical().max_height(280.0).auto_shrink([false, true]).show(ui, |ui| {
                    for (at, file) in list.iter() {
                        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click());
                        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Open this version"));
                        if resp.hovered() {
                            ui.painter().rect_filled(r, size::ROUND, th().hover);
                        }
                        super::widgets::label_at(ui.painter(), r.left_center() + vec2(8.0, 0.0), egui::Align2::LEFT_CENTER, &crate::tools::ago(*at), 12.5, th().text);
                        let kb = file.metadata().map_or(0, |m| m.len()) / 1000;
                        super::widgets::label_at(ui.painter(), r.right_center() - vec2(8.0, 0.0), egui::Align2::RIGHT_CENTER, &format!("{kb} KB"), 11.0, th().dim);
                        if resp.clicked() {
                            app.open_version(file);
                            keep = false;
                        }
                    }
                });
                buttons(ui, |ui| {
                    if main_button(ui, tr("Close")) {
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

const SHAPES: [(&str, u32, u32, &str); 5] = [
    ("16:9", 1920, 1080, "YouTube, television"),
    ("9:16", 1080, 1920, "Shorts, Reels, TikTok"),
    ("1:1", 1080, 1080, "Square posts"),
    ("4:5", 1080, 1350, "Upright posts"),
    ("21:9", 2560, 1080, "Cinema"),
];

/// A frame of a shape with its name and what it is for. Returns whether it was clicked.
fn shape_card(ui: &mut Ui, name: &str, (w, h): (u32, u32), what: &str, on: bool) -> bool {
    use super::widgets::label_at;
    let (b, resp) = ui.allocate_exact_size(vec2(84.0, 92.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, format!("Shape {name}")));
    ui.painter().rect_filled(b, size::ROUND_CARD, if resp.hovered() { th().hover } else { th().field });
    if on {
        ui.painter().rect_stroke(b, size::ROUND_CARD, egui::Stroke::new(2.0, th().accent), egui::StrokeKind::Inside);
    }
    let k = 40.0 / w.max(h) as f32;
    let f = egui::Rect::from_center_size(egui::pos2(b.center().x, b.top() + 30.0), vec2(w as f32 * k, h as f32 * k));
    ui.painter().rect_stroke(f, 2.0, egui::Stroke::new(1.5, if on { th().accent } else { th().dim }), egui::StrokeKind::Inside);
    label_at(ui.painter(), egui::pos2(b.center().x, b.top() + 64.0), egui::Align2::CENTER_CENTER, name, 13.0, th().bright);
    label_at(ui.painter(), egui::pos2(b.center().x, b.top() + 79.0), egui::Align2::CENTER_CENTER, &format!("{w}×{h}"), 10.0, th().dim);
    resp.on_hover_text(tr(what)).clicked()
}

const LANGUAGES: [(&str, &str); 18] = [
    ("auto", "Find out by listening"), ("en", "English"), ("ne", "Nepali"), ("hi", "Hindi"), ("ja", "Japanese"), ("zh", "Chinese"), ("ko", "Korean"), ("es", "Spanish"), ("fr", "French"),
    ("de", "German"), ("pt", "Portuguese"), ("it", "Italian"), ("ru", "Russian"), ("ar", "Arabic"), ("bn", "Bengali"), ("ur", "Urdu"), ("id", "Indonesian"), ("tr", "Turkish"),
];

/// Captions from speech: what to listen to, and the program that does it.
fn speech(app: &mut App, ui: &mut Ui, track: &mut Option<usize>, translate: &mut bool, letters: &mut u32, enter: bool) -> bool {
    let mut keep = true;
    ui.heading(tr("Captions from Speech"));
    ui.add_space(6.0);
    let program = app.speech_program();
    let model = app.prefs.speech_model.clone();
    let ready = program.is_some() && model.is_file();
    egui::Grid::new("speech").num_columns(2).spacing([14.0, 8.0]).show(ui, |ui| {
        ui.label(tr("Language"));
        let now = LANGUAGES.iter().find(|l| l.0 == app.prefs.speech_language).map_or("English", |l| l.1);
        egui::ComboBox::from_id_salt("language").selected_text(tr(now)).width(220.0).show_ui(ui, |ui| {
            for (code, name) in LANGUAGES {
                ui.selectable_value(&mut app.prefs.speech_language, code.to_string(), tr(name));
            }
        }).response.named("Language");
        ui.end_row();
        ui.label(tr("Listen to"));
        let t = app.t().clone();
        let shown = track.map_or(tr("All tracks").to_string(), |i| t.track_name(TrackRef::audio(i)));
        egui::ComboBox::from_id_salt("track").selected_text(shown).width(220.0).show_ui(ui, |ui| {
            ui.selectable_value(track, None, tr("All tracks"));
            for i in 0..t.audio.len() {
                ui.selectable_value(track, Some(i), t.track_name(TrackRef::audio(i)));
            }
        }).response.named("Listen to");
        ui.end_row();
        ui.label(tr("Length"));
        ui.horizontal(|ui| {
            for (n, name) in [(24, "Short"), (42, "Usual"), (0, "Sentences")] {
                ui.selectable_value(letters, n, tr(name));
            }
        });
        ui.end_row();
        ui.label("");
        ui.checkbox(translate, tr("Translate into English"));
        ui.end_row();
        ui.label(tr("Program"));
        ui.horizontal(|ui| {
            match &program {
                Some(p) => ui.label(RichText::new(p.file_name().unwrap_or_default().to_string_lossy()).color(th().good)).on_hover_text(p.display().to_string()),
                None => ui.label(RichText::new(tr("whisper.cpp was not found")).color(th().danger.lerp_to_gamma(th().bright, 0.3))),
            };
            if ui.small_button(tr("Choose…")).clicked() {
                app.ask_path(|d| d.set_title("The program whisper-cli").pick_file(), |a, p| a.prefs.speech_program = p);
            }
        });
        ui.end_row();
        ui.label(tr("Model"));
        ui.horizontal(|ui| {
            if model.is_file() {
                ui.label(RichText::new(model.file_name().unwrap_or_default().to_string_lossy()).color(th().good)).on_hover_text(model.display().to_string());
            } else {
                ui.label(RichText::new(tr("No model chosen")).color(th().danger.lerp_to_gamma(th().bright, 0.3)));
            }
            if ui.small_button(tr("Choose…")).clicked() {
                app.ask_path(|d| d.set_title("A speech model").add_filter("ggml", &["bin"]).pick_file(), |a, p| a.prefs.speech_model = p);
            }
        });
        ui.end_row();
    });
    if ready {
        let text = if app.t().marked_range().is_some() { "Only what lies between In and Out is listened to." } else { "The sound stays on this computer. A minute of speech takes from seconds to a minute." };
        ui.label(RichText::new(tr(text)).color(th().dim).small());
    } else {
        ui.add_space(4.0);
        egui::Frame::new().fill(th().field).corner_radius(size::ROUND).inner_margin(10.0).show(ui, |ui| {
            ui.label(tr("This works with whisper.cpp, a free program that runs on your computer. It is set up once:"));
            ui.label(format!("1. {}", tr("Install it: brew install whisper-cpp on a Mac; for Windows and Linux see its page.")));
            ui.label(format!("2. {}", tr("Get a model file there, such as ggml-small.bin, and choose it here.")));
            ui.hyperlink_to("github.com/ggml-org/whisper.cpp", "https://github.com/ggml-org/whisper.cpp");
        });
    }
    buttons(ui, |ui| {
        if ui.add_enabled_ui(ready, |ui| main_button(ui, tr("Make Captions"))).inner || enter && ready {
            app.captions_from_speech(*track, *translate, *letters);
            keep = false;
        }
        if ui.button(tr("Cancel")).clicked() {
            keep = false;
        }
    });
    keep
}

/// The open tool for pauses, beside the timeline, where its finds are marked.
pub fn pauses(app: &mut App, ctx: &Context) {
    let Some(mut tool) = app.pauses.take() else { return };
    let (cuts, kept) = tool.found(app.t(), app.linked);
    if cuts.is_empty() {
        return app.complain("The clip was changed. Look for pauses again");
    }
    let (mut open, mut cut) = (true, false);
    egui::Window::new(tr("Remove Pauses")).id(egui::Id::unique("pauses")).collapsible(false).resizable(false).default_pos(ctx.content_rect().center() - vec2(180.0, 230.0)).show(ctx, |ui| {
        ui.set_width(340.0);
        let fps = app.t().fps.as_f64();
        let n: usize = cuts.iter().map(|c| c.1.len()).sum();
        let gone = cuts.iter().flat_map(|c| &c.1).map(|r| r.1 - r.0).sum::<i64>() as f64 / fps;
        let text = if n == 0 { tr("No pause is that quiet and that long").to_string() } else { format!("{n} {}, {gone:.1} {}", tr("pauses"), tr("seconds")) };
        ui.label(RichText::new(text).font(heavy(13.0)).color(if n == 0 { th().dim } else { th().bright }));
        ui.label(RichText::new(tr("They are marked red in the timeline.")).color(th().dim).small());
        if kept > 0 {
            ui.label(RichText::new(format!("{kept} {}", tr("stay, because a title or sound lies in them"))).color(th().dim).small());
        }
        ui.add_space(6.0);
        egui::Grid::new("pauses").num_columns(2).spacing([12.0, 8.0]).show(ui, |ui| {
            ui.spacing_mut().slider_width = 150.0;
            ui.label(tr("Quieter than"));
            ui.add(egui::Slider::new(&mut tool.below_db, -70.0..=-10.0).suffix(" dB").fixed_decimals(0)).named("Quieter than");
            ui.end_row();
            ui.label(tr("Longer than"));
            ui.add(egui::Slider::new(&mut tool.shortest_s, 0.1..=3.0).suffix(" s").fixed_decimals(2)).named("Longer than");
            ui.end_row();
            ui.label(tr("Leave at the ends"));
            ui.add(egui::Slider::new(&mut tool.keep_s, 0.0..=0.5).suffix(" s").fixed_decimals(2)).named("Leave at the ends");
            ui.end_row();
        });
        ui.checkbox(&mut tool.ripple, tr("Close the gaps"));
        buttons(ui, |ui| {
            cut = ui.add_enabled_ui(n > 0, |ui| main_button(ui, tr("Cut Them Out"))).inner;
            if ui.button(tr("Cancel")).clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                open = false;
            }
        });
    });
    if open {
        app.pauses = Some(tool);
    }
    if cut {
        app.remove_pauses();
    }
}
