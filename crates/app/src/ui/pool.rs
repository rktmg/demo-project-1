// SPDX-License-Identifier: GPL-3.0-or-later
//! The media of the project: folders, kinds, search, and a card or a line for every file.

use super::widgets::*;
use crate::app::*;
use crate::lang::tr;
use crate::theme::*;
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, Sense, Ui};
use std::sync::Arc;
use yc_core::edit::SourceEdit;
use yc_core::time::timecode;
use yc_core::*;
use yc_media::THUMB_HEIGHT;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortBy {
    #[default]
    Added,
    Name,
    Length,
    Kind,
}

impl SortBy {
    const ALL: [(SortBy, &'static str); 4] = [(SortBy::Added, "Order of Import"), (SortBy::Name, "Name"), (SortBy::Length, "Length"), (SortBy::Kind, "Kind")];
}

/// What of the pool is shown, and how.
#[derive(Default)]
pub struct PoolState {
    /// The open folder; empty = all media.
    pub folder: String,
    /// Index into `KINDS`.
    pub kind: usize,
    pub unused: bool,
    pub starred: bool,
    pub list: bool,
    pub sort: SortBy,
}

const KINDS: [&str; 4] = ["All", "Video", "Sound", "Pictures"];

fn is_kind(m: &MediaItem, kind: usize) -> bool {
    match kind {
        1 => m.kind == MediaKind::Video,
        2 => m.kind == MediaKind::Audio,
        3 => m.kind == MediaKind::Image,
        _ => true,
    }
}

pub fn show(app: &mut App, ui: &mut Ui) {
    bar(ui, |ui| {
        if primary(ui, "Import", vec2(0.0, 24.0)).on_hover_text(tr("Ctrl+I, or drop files on the window")).clicked() {
            app.import_dialog();
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if icon_button(ui, if app.pool.list { Icon::Grid } else { Icon::List }, false, if app.pool.list { "Show as pictures" } else { "Show as a list" }).clicked() {
                app.pool.list = !app.pool.list;
            }
            let active = app.pool.unused || app.pool.starred || app.pool.sort != SortBy::Added;
            let b = icon_button(ui, Icon::Sort, active, "Sort and filter");
            egui::Popup::menu(&b).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
                ui.label(egui::RichText::new(tr("Sort by")).color(th().dim).small());
                for (s, name) in SortBy::ALL {
                    ui.radio_value(&mut app.pool.sort, s, tr(name));
                }
                ui.separator();
                ui.checkbox(&mut app.pool.unused, tr("Only what no timeline uses"));
                ui.checkbox(&mut app.pool.starred, tr("Only with a star"));
            });
            if icon_button(ui, Icon::Folder, false, "New folder").clicked() {
                let picked = app.pool_pick.clone();
                let made = app.edit_project("New Folder", |p| {
                    let name = p.add_folder("Folder");
                    // Chosen media go into it right away.
                    p.move_to_folder(&picked, &name);
                    Ok(name)
                });
                if let Some(n) = made {
                    app.dialog = Some(Dialog::Folder { old: n.clone(), new: n });
                }
            }
        });
    });
    egui::Frame::new().inner_margin(egui::Margin { left: 12, right: 10, top: 8, bottom: 0 }).show(ui, |ui| {
        let w = ui.available_width();
        search(ui, &mut app.search, "Search media", w);
        if let Some(k) = segments(ui, app.pool.kind, &KINDS) {
            app.pool.kind = k;
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| media(app, ui));
    });
}

fn media(app: &mut App, ui: &mut Ui) {
    let project = app.doc.project().clone();
    let find = app.search.to_lowercase();
    if !app.pool.folder.is_empty() && !project.folders().contains(&app.pool.folder) {
        app.pool.folder.clear();
    }
    let inside = app.pool.folder.clone();
    let filtered = !find.is_empty() || app.pool.kind > 0 || app.pool.unused || app.pool.starred;
    if inside.is_empty() && !filtered && (project.timelines.len() > 1 || project.timeline().duration() > 0) {
        section(ui, "Timelines", |ui| timelines(app, ui, &project));
    }
    if inside.is_empty() {
        if project.media.is_empty() {
            empty(ui, Icon::Film, "No media yet", "Import video, sound and pictures, or drop files anywhere on the window.");
            return;
        }
    } else {
        ui.horizontal(|ui| {
            if labelled(ui, Icon::Prev, "All media", "").clicked() {
                app.pool.folder.clear();
            }
            ui.label(egui::RichText::new(&inside).font(heavy(12.5)).color(th().bright));
        });
    }
    let mut items: Vec<_> = project
        .media
        .iter()
        // A search looks into the folders as well.
        .filter(|m| m.bin == inside || inside.is_empty() && filtered)
        .filter(|m| is_kind(m, app.pool.kind) && (find.is_empty() || m.name.to_lowercase().contains(&find) || m.notes.to_lowercase().contains(&find)))
        .filter(|m| !app.pool.starred || m.rating > 0)
        .filter(|m| !app.pool.unused || !project.is_media_used(m.id))
        .cloned()
        .collect();
    match app.pool.sort {
        SortBy::Added => {}
        SortBy::Name => items.sort_by_key(|m| m.name.to_lowercase()),
        SortBy::Length => items.sort_by_key(|m| m.duration_us),
        SortBy::Kind => items.sort_by_key(|m| (m.kind as u8, m.name.to_lowercase())),
    }
    if inside.is_empty() && !filtered {
        for f in project.folders() {
            folder(app, ui, &project, &f);
        }
    }
    if items.is_empty() && (filtered || !inside.is_empty()) {
        return empty(ui, if filtered { Icon::Search } else { Icon::Folder }, if filtered { "Nothing found" } else { "This folder is empty" }, if filtered { "" } else { "Drag media onto a folder to put them in." });
    }
    ui.add_space(2.0);
    if app.pool.list {
        items.iter().for_each(|m| line(app, ui, m));
        return;
    }
    let (cell, columns) = cells(ui, 112.0);
    for row in items.chunks(columns) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = GAP;
            for m in row {
                card(app, ui, m, cell);
            }
        });
    }
}

pub const GAP: f32 = 8.0;

/// Cards as wide as they have to be to fill a row, and how many there are in it.
pub fn cells(ui: &Ui, least: f32) -> (egui::Vec2, usize) {
    let w = ui.available_width();
    let n = (((w + GAP) / (least + GAP)) as usize).max(1);
    let cell = ((w - GAP * (n - 1) as f32) / n as f32).floor();
    (vec2(cell, (cell * 9.0 / 16.0).round() + 22.0), n)
}

fn timelines(app: &mut App, ui: &mut Ui, project: &Project) {
    for (i, t) in project.timelines.iter().enumerate() {
        let on = i == project.active;
        let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), size::LINE), Sense::click());
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &t.name));
        if on || resp.hovered() {
            ui.painter().rect_filled(r, size::ROUND, if on { th().accent.gamma_multiply(0.22) } else { th().hover });
        }
        let icon = match t.kind {
            TimelineKind::Multicam => Icon::Camera,
            TimelineKind::Compound => Icon::Folder,
            _ => Icon::Layout,
        };
        draw_icon(ui.painter(), Rect::from_center_size(pos2(r.left() + 14.0, r.center().y), vec2(14.0, 14.0)), icon, if on { th().accent } else { th().dim });
        let g = fit_text(ui.painter(), &t.name, FontId::proportional(12.5), if on { th().bright } else { th().text }, r.width() - 120.0);
        ui.painter().galley(pos2(r.left() + 30.0, r.center().y - g.size().y / 2.0), g, th().text);
        label_at(ui.painter(), pos2(r.right() - 8.0, r.center().y), Align2::RIGHT_CENTER, &timecode(t.duration(), t.fps), 10.5, th().dim);
        if resp.double_clicked() || (resp.clicked() && !on) {
            app.switch_timeline(i);
        }
        resp.context_menu(|ui| {
            if app.doc.project().active != i {
                app.switch_timeline(i);
            }
            super::top::entries(app, ui, &["project-settings", "reframe", "duplicate-timeline", "new-timeline", "-", "delete-timeline"]);
        });
    }
}

fn folder(app: &mut App, ui: &mut Ui, project: &Project, name: &str) {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Folder {name}")));
    let held = resp.dnd_hover_payload::<Payload>().is_some_and(|p| matches!(*p, Payload::Media(_)));
    ui.painter().rect_filled(r, size::ROUND, if resp.hovered() || held { th().hover } else { th().header });
    if held {
        outline(ui.painter(), r, th().accent, 1.5);
    }
    draw_icon(ui.painter(), Rect::from_center_size(pos2(r.left() + 16.0, r.center().y), vec2(15.0, 15.0)), Icon::Folder, th().selected);
    let g = fit_text(ui.painter(), name, FontId::proportional(12.5), th().text, r.width() - 90.0);
    ui.painter().galley(pos2(r.left() + 32.0, r.center().y - g.size().y / 2.0), g, th().text);
    let n = project.media.iter().filter(|m| m.bin == name).count();
    label_at(ui.painter(), pos2(r.right() - 10.0, r.center().y), Align2::RIGHT_CENTER, &n.to_string(), 11.0, th().dim);
    if let Some(Payload::Media(m)) = resp.dnd_release_payload::<Payload>().map(|p| (*p).clone()) {
        let ids = if app.pool_pick.contains(&m) { app.pool_pick.clone() } else { vec![m] };
        app.edit_project("Move to Folder", |p| {
            p.move_to_folder(&ids, name);
            Ok(())
        });
    }
    if resp.clicked() {
        app.pool.folder = name.into();
        app.pool_pick.clear();
    }
    resp.context_menu(|ui| {
        if ui.button(tr("Rename…")).clicked() {
            app.dialog = Some(Dialog::Folder { old: name.into(), new: name.into() });
            ui.close();
        }
        if ui.button(tr("Dissolve the Folder")).on_hover_text(tr("Its media stay in the project")).clicked() {
            app.edit_project("Dissolve Folder", |p| {
                p.rename_folder(name, "");
                Ok(())
            });
            ui.close();
        }
    });
}

/// A file in the list.
fn line(app: &mut App, ui: &mut Ui, m: &Arc<MediaItem>) {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 30.0), Sense::click_and_drag());
    let on = app.pool_pick.contains(&m.id);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &m.name));
    if ui.is_rect_visible(r) {
        let p = ui.painter().clone();
        if on || resp.hovered() {
            p.rect_filled(r, size::ROUND, if on { th().accent.gamma_multiply(0.24) } else { th().hover });
        }
        picture(app, &p, m, Rect::from_min_size(r.min + vec2(4.0, 3.0), vec2(42.0, 24.0)), false);
        let g = fit_text(&p, &m.name, FontId::proportional(12.0), th().text, r.width() - 110.0);
        p.galley(pos2(r.left() + 54.0, r.center().y - g.size().y / 2.0), g, th().text);
        if m.kind != MediaKind::Image {
            label_at(&p, pos2(r.right() - 8.0, r.center().y), Align2::RIGHT_CENTER, &minutes(m.duration_us), 11.0, th().dim);
        }
    }
    act(app, ui, m, resp, on);
}

fn minutes(us: i64) -> String {
    let s = us / 1_000_000;
    if s >= 3600 { format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60) } else { format!("{}:{:02}", s / 60, s % 60) }
}

/// The first look at a file: a picture of it, or its waveform.
fn picture(app: &mut App, p: &egui::Painter, m: &Arc<MediaItem>, pic: Rect, signs: bool) {
    p.rect_filled(pic, size::ROUND - 1.0, Color32::BLACK);
    if app.is_offline(&m.path) {
        p.rect_filled(pic, size::ROUND - 1.0, th().clip_offline);
        if signs {
            label_at(p, pic.center(), Align2::CENTER_CENTER, tr("Missing"), 11.0, Color32::WHITE);
        }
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
        p.rect_filled(pic, size::ROUND - 1.0, th().clip_audio.lerp_to_gamma(Color32::BLACK, 0.45));
        let pcm = app.store.open(m);
        let n = (pic.width() / 2.0) as i64;
        for x in 0..n {
            let (a, b) = pcm.peak(m.duration_us * x / n, m.duration_us * (x + 1) / n);
            let (c, h) = (pic.center().y, pic.height() * 0.42);
            let px = pic.left() + x as f32 * 2.0 + 1.0;
            p.vline(px, c - b * h..=c - a * h + 1.0, egui::Stroke::new(1.0, th().good));
        }
    }
}

fn card(app: &mut App, ui: &mut Ui, m: &Arc<MediaItem>, cell: egui::Vec2) {
    let (r, resp) = ui.allocate_exact_size(cell, Sense::click_and_drag());
    let on = app.pool_pick.contains(&m.id);
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &m.name));
    if !ui.is_rect_visible(r) {
        return;
    }
    let p = ui.painter().clone();
    let pic = Rect::from_min_size(r.min, vec2(cell.x, cell.y - 22.0));
    picture(app, &p, m, pic, true);
    let over = ui.rect_contains_pointer(r);
    if on {
        p.rect_stroke(pic, size::ROUND, egui::Stroke::new(2.0, th().accent), egui::StrokeKind::Inside);
    } else if over {
        p.rect_stroke(pic, size::ROUND, egui::Stroke::new(1.0, th().dim), egui::StrokeKind::Inside);
    }
    if m.kind != MediaKind::Image {
        let g = p.layout_no_wrap(minutes(m.duration_us), FontId::proportional(10.0), Color32::WHITE);
        let b = Rect::from_min_size(pos2(pic.left() + 4.0, pic.bottom() - g.size().y - 6.0), g.size() + vec2(6.0, 2.0));
        p.rect_filled(b, 3.0, Color32::from_black_alpha(170));
        p.galley(b.min + vec2(3.0, 1.0), g, Color32::WHITE);
    }
    // What is already in a timeline has a tick.
    if app.doc.project().is_media_used(m.id) {
        let c = pos2(pic.left() + 11.0, pic.top() + 11.0);
        p.circle_filled(c, 6.5, Color32::from_black_alpha(150));
        draw_icon(&p, Rect::from_center_size(c, vec2(9.0, 9.0)), Icon::Check, Color32::WHITE);
    }
    let g = fit_text(&p, &m.name, FontId::proportional(11.5), if on { th().bright } else { th().text }, cell.x - 4.0);
    p.galley(pos2(r.left() + 1.0, pic.bottom() + 4.0), g, th().text);
    act(app, ui, m, resp, on);
    if star(ui, pic, m.id, m.rating > 0, over) {
        let id = m.id;
        app.edit_project("Star", |p| {
            p.media.iter_mut().filter(|m| m.id == id).for_each(|m| {
                let m = Arc::make_mut(m);
                m.rating = if m.rating > 0 { 0 } else { 5 };
            });
            Ok(())
        });
    }
    if plus(ui, pic, m.id, over, "Add to the end of the timeline") {
        app.place(vec![(m.id, None)], SourceEdit::Append, None);
    }
}

/// The star in the corner of a card; seen when set or when the pointer is on the card.
pub fn star(ui: &mut Ui, pic: Rect, id: impl std::hash::Hash + std::fmt::Debug, on: bool, over: bool) -> bool {
    if !on && !over {
        return false;
    }
    let r = Rect::from_min_size(pos2(pic.right() - 22.0, pic.top() + 3.0), vec2(19.0, 19.0));
    let resp = ui.interact(r, ui.scope_id().with(("star", egui::Id::unique(&id))), Sense::click());
    ui.painter().circle_filled(r.center(), 9.5, Color32::from_black_alpha(if resp.hovered() { 220 } else { 150 }));
    draw_icon(ui.painter(), r.shrink(4.0), if on { Icon::Star } else { Icon::StarLine }, if on { th().selected } else { Color32::WHITE });
    resp.on_hover_text(tr(if on { "Take the star away" } else { "Mark with a star" })).clicked()
}

/// The button that puts a card's thing to use without dragging.
pub fn plus(ui: &mut Ui, pic: Rect, id: impl std::hash::Hash + std::fmt::Debug, over: bool, tip: &str) -> bool {
    if !over {
        return false;
    }
    let r = Rect::from_min_size(pic.max - vec2(25.0, 25.0), vec2(21.0, 21.0));
    let resp = ui.interact(r, ui.scope_id().with(("plus", egui::Id::unique(&id))), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, tip));
    ui.painter().circle_filled(r.center(), 10.5, if resp.hovered() { th().accent.lerp_to_gamma(Color32::WHITE, 0.15) } else { th().accent });
    draw_icon(ui.painter(), r.shrink(4.5), Icon::Plus, Color32::WHITE);
    resp.on_hover_text(tr(tip)).clicked()
}

/// What the mouse does with a file, as a card or a line.
fn act(app: &mut App, ui: &mut Ui, m: &Arc<MediaItem>, resp: egui::Response, on: bool) {
    let resp = resp.on_hover_ui(|ui| {
        ui.label(egui::RichText::new(&m.name).strong());
        if m.has_video() {
            ui.label(format!("{}×{}  {} fps  {}", m.width, m.height, m.fps.label(), m.codec));
        } else {
            ui.label(m.codec.clone());
        }
        if !m.notes.is_empty() {
            ui.label(&m.notes);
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
        let folders = app.doc.project().folders();
        ui.add_enabled_ui(!folders.is_empty(), |ui| {
            ui.menu_button(tr("Move to Folder"), |ui| {
                let ids = app.pool_pick.clone();
                for (f, name) in std::iter::once((String::new(), tr("All media").to_string())).chain(folders.into_iter().map(|f| (f.clone(), f))) {
                    if ui.button(name).clicked() {
                        app.edit_project("Move to Folder", |p| {
                            p.move_to_folder(&ids, &f);
                            Ok(())
                        });
                        ui.close();
                    }
                }
            });
        });
        ui.separator();
        if ui.button(tr("Rename…")).clicked() {
            app.dialog = Some(Dialog::Rename(Renaming::Media(m.id), m.name.clone()));
            ui.close();
        }
        if ui.button(tr("Relink…")).clicked() {
            app.relink_dialog(m.id);
            ui.close();
        }
        super::top::entry(app, ui, "find-missing");
        ui.separator();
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
