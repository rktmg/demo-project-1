// SPDX-License-Identifier: GPL-3.0-or-later
//! Stills, ready-made looks and look-up tables, left of the Color page's viewer.

use super::color::{edit_grade, edit_node, target, Wipe};
use super::widgets::*;
use crate::app::*;
use crate::lang::tr;
use crate::theme::*;
use eframe::egui::{self, pos2, vec2, Color32, Rect, RichText, Sense, Ui};
use std::path::PathBuf;
use std::sync::Arc;
use yc_core::*;

impl App {
    /// Keeps the grade under the playhead with its picture.
    pub fn grab_still(&mut self) {
        let Some(t) = target(self) else { return };
        let Some(pic) = self.player.with_shown(|s| s.image.clone()) else { return };
        let grade = t.grade().clone();
        let from = (self.t().id, self.playhead());
        let picture = Still::shrink(pic.w, pic.h, &pic.data);
        let id = self.edit_project("Grab Still", |p| {
            let id = p.new_id();
            let name = format!("{}", p.stills.len() + 1);
            p.stills.push(Still { id, name, grade: grade.clone(), from, picture: picture.clone() });
            Ok(id)
        });
        if let Some(id) = id {
            self.references.insert(id, pic);
        }
    }

    pub fn wipe_with(&mut self, s: &Still) {
        let full = self.references.get(&s.id).cloned();
        let small = || s.small().map(|(w, h, data)| Arc::new(yc_render::Picture { w, h, data }));
        if let Some(picture) = full.or_else(small) {
            self.color.wipe = Some(Wipe { picture, at: 0.5, upright: true });
        }
    }

    pub fn apply_lut(&mut self, path: PathBuf) {
        if let Err(e) = yc_render::load_lut(&path) {
            return self.complain(e);
        }
        let Some(t) = target(self) else { return };
        edit_node(self, &t, "Apply LUT", false, |n| n.lut = Some(Lut { path: path.clone(), mix: 1.0 }));
    }
}

fn picture(app: &mut App, ui: &mut Ui, key: &str, title: &str, version: u64, data: impl FnOnce() -> Option<(usize, usize, Vec<u8>)>) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(102.0, 76.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, title));
    let p = ui.painter().clone();
    if resp.hovered() {
        p.rect_filled(r, 4.0, th().hover);
    }
    let pic = Rect::from_min_size(r.min + vec2(3.0, 3.0), vec2(96.0, 54.0));
    p.rect_filled(pic, 2.0, Color32::BLACK);
    let known = app.textures.get(key).filter(|t| t.0 == version).map(|t| t.1.id());
    let id = known.or_else(|| data().map(|(w, h, d)| texture(app, key, version, [w, h], || d)));
    if let Some(id) = id {
        let size = app.textures[key].1.resolution_vec2();
        let k = (pic.width() / size.x).min(pic.height() / size.y);
        p.image(id, Rect::from_center_size(pic.center(), size * k), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    }
    let g = fit_text(&p, title, egui::FontId::proportional(11.0), th().text, 96.0);
    p.galley(pos2(r.center().x - g.size().x / 2.0, r.bottom() - 17.0), g, th().text);
    resp
}

pub fn show(app: &mut App, ui: &mut Ui) {
    bar(ui, |ui| {
            if tab(ui, "Gallery", !app.color.luts).clicked() {
                app.color.luts = false;
            }
            if tab(ui, "LUTs", app.color.luts).clicked() {
                app.color.luts = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !app.color.luts && icon_button(ui, Icon::Camera, false, "Grab a still (Ctrl+Alt+G)").clicked() {
                    app.grab_still();
                }
                if app.color.luts && icon_button(ui, Icon::Folder, false, "Add a folder with LUTs").clicked() {
                    app.lut_folder_dialog();
                }
                if app.color.wipe.is_some() && icon_button(ui, Icon::Split, true, "Stop comparing").clicked() {
                    app.color.wipe = None;
                }
            });
    });
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        egui::Frame::new().inner_margin(egui::Margin { left: 10, right: 6, top: 6, bottom: 0 }).show(ui, |ui| if app.color.luts { luts(app, ui) } else { stills(app, ui) });
    });
}

fn stills(app: &mut App, ui: &mut Ui) {
    let list = app.doc.project().stills.clone();
    if list.is_empty() {
        ui.label(RichText::new(tr("Grab a still to keep a grade and compare with it")).color(th().dim).small());
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        for s in &list {
            let r = picture(app, ui, &format!("still{}", s.id), &s.name, 1, || s.small());
            if r.double_clicked() {
                if let Some(t) = target(app) {
                    edit_grade(app, &t, "Apply Still", false, |g| *g = s.grade.clone());
                }
            }
            r.on_hover_text(tr("Double-click to use its grade, right-click for more")).context_menu(|ui| {
                if ui.button(tr("Apply Grade")).clicked() {
                    if let Some(t) = target(app) {
                        edit_grade(app, &t, "Apply Still", false, |g| *g = s.grade.clone());
                    }
                    ui.close();
                }
                if ui.button(tr("Add its Nodes")).clicked() {
                    if let Some(t) = target(app) {
                        edit_grade(app, &t, "Add Nodes", false, |g| {
                            for n in &s.grade.nodes {
                                let last = g.nodes.len();
                                let id = g.nodes.iter().map(|n| n.id).max().unwrap_or(0) + 1;
                                g.nodes.push(GradeNode { id, join: if last == 0 { Join::Serial } else { n.join }, ..n.clone() });
                            }
                        });
                    }
                    ui.close();
                }
                if ui.button(tr("Compare in Viewer")).clicked() {
                    app.wipe_with(s);
                    ui.close();
                }
                if ui.button(tr("Rename…")).clicked() {
                    app.dialog = Some(Dialog::Rename(Renaming::Still(s.id), s.name.clone()));
                    ui.close();
                }
                if ui.button(tr("Delete")).clicked() {
                    let id = s.id;
                    app.edit_project("Delete Still", |p| {
                        p.stills.retain(|s| s.id != id);
                        Ok(())
                    });
                    ui.close();
                }
            });
        }
    });
    ui.add_space(6.0);
    section(ui, "Looks", |ui| {
        // Shown on the picture under the playhead.
        let base = target(app).and_then(|t| {
            let c = t.clip()?.clone();
            let m = app.doc.project().media_item(c.media_id()?)?.clone();
            let us = c.source_us(t.local(app), app.t().fps).div_euclid(1_000_000) * 1_000_000;
            Some((m.id, us, app.thumbs.get(&m, us)?))
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
            for (i, (name, g)) in yc_core::grade::looks().into_iter().enumerate() {
                let version = base.as_ref().map_or(0, |b| b.0 * 1_000_003 + b.1 as u64 + 1);
                let r = picture(app, ui, &format!("look{name}"), tr(name), version, || {
                    let (_, _, f) = base.as_ref()?;
                    let mut img = yc_render::Image::from_frame(f);
                    yc_render::Program::of(&g, 0, img.w, img.h)?.apply(&mut img);
                    Some((img.w, img.h, img.to_picture().data))
                });
                if r.on_hover_text(tr("Double-click to add it as a node")).double_clicked() {
                    if app.color.timeline {
                        if let Some(t) = target(app) {
                            edit_grade(app, &t, &format!("Look {name}"), false, |x| {
                                let id = x.nodes.iter().map(|n| n.id).max().unwrap_or(0) + 1;
                                x.nodes.push(GradeNode { id, label: name.into(), ..g.nodes[0].clone() });
                            });
                        }
                    } else {
                        app.add_library(LibraryItem::Look(i));
                    }
                }
            }
        });
    });
}

pub fn luts(app: &mut App, ui: &mut Ui) {
    if app.prefs.lut_folders.is_empty() {
        ui.label(RichText::new(tr("Add a folder with .cube files")).color(th().dim).small());
    }
    for folder in app.prefs.lut_folders.clone() {
        let title = folder.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let files = app.lut_files(&folder);
        section(ui, &title, |ui| {
            for f in files {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 22.0), Sense::click());
                let name = f.file_stem().unwrap_or_default().to_string_lossy().into_owned();
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
                if resp.hovered() {
                    ui.painter().rect_filled(r, 3.0, th().hover);
                }
                draw_icon(ui.painter(), Rect::from_center_size(r.left_center() + vec2(10.0, 0.0), vec2(14.0, 14.0)), Icon::Cube, th().dim);
                let g = fit_text(ui.painter(), &name, egui::FontId::proportional(12.0), th().text, r.width() - 26.0);
                ui.painter().galley(pos2(r.left() + 22.0, r.center().y - g.size().y / 2.0), g, th().text);
                if resp.on_hover_text(tr("Double-click to put it on the chosen node")).double_clicked() {
                    app.apply_lut(f);
                }
            }
            if ui.small_button(tr("Remove Folder")).clicked() {
                app.prefs.lut_folders.retain(|x| *x != folder);
            }
        });
    }
}
