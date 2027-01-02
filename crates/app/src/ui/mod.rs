// SPDX-License-Identifier: GPL-3.0-or-later
pub mod browser;
pub mod color;
pub mod composite;
pub mod deliver;
pub mod dialogs;
pub mod extras;
pub mod gallery;
pub mod graph;
pub mod inspector;
pub mod keyframes;
pub mod keys;
pub mod mixer;
pub mod multicam;
pub mod nodes;
pub mod nodeview;
pub mod pool;
pub mod rack;
pub mod settings;
pub mod shortcuts;
pub mod timeline;
pub mod top;
pub mod viewer;
pub mod widgets;
pub mod windows;

use crate::app::{App, Page};
use crate::lang::tr;
use crate::theme::*;
use eframe::egui::{self, Frame, Panel, Ui};

/// Panels size themselves by their content; most of these paint without telling, so the space
/// they were given is claimed for them.
fn fill(ui: &mut Ui, f: impl FnOnce(&mut Ui)) {
    let r = ui.max_rect();
    f(ui);
    ui.expand_to_include_rect(r);
}

#[derive(Clone, Copy, PartialEq)]
enum Side {
    Left,
    Right,
    Top,
    Bottom,
}

/// A panel at a side of what is left of the window. Its size can be dragged and is kept for the
/// next time under its name.
#[allow(clippy::too_many_arguments)]
fn dock(app: &mut App, ui: &mut Ui, side: Side, name: &str, size: f32, range: std::ops::RangeInclusive<f32>, back: egui::Color32, body: impl FnOnce(&mut App, &mut Ui)) {
    let (least, most) = (*range.start(), range.end().max(*range.start() + 1.0));
    let size = app.prefs.layout.sizes.get(name).copied().unwrap_or(size);
    let id = egui::Id::unique((name, app.layout_turn));
    let panel = match side {
        Side::Left => Panel::left(id),
        Side::Right => Panel::right(id),
        Side::Top => Panel::top(id),
        Side::Bottom => Panel::bottom(id),
    };
    let r = panel
        .resizable(true)
        .default_size(size)
        .size_range(least..=most)
        .frame(Frame::new().fill(back))
        .show(ui, |ui| fill(ui, |ui| body(app, ui)))
        .response
        .rect;
    let got = if matches!(side, Side::Left | Side::Right) { r.width() } else { r.height() };
    // Only what was dragged is kept; a small window squeezes panels for the moment.
    if ui.input(|i| i.pointer.any_released()) && (got - size).abs() > 1.0 && app.drag.is_none() {
        let edge = match side {
            Side::Left => r.right(),
            Side::Right => r.left(),
            Side::Top => r.bottom(),
            Side::Bottom => r.top(),
        };
        let at = ui.input(|i| i.pointer.interact_pos()).map_or(f32::MAX, |p| if matches!(side, Side::Left | Side::Right) { p.x } else { p.y });
        if (at - edge).abs() < 24.0 {
            app.prefs.layout.sizes.insert(name.into(), got.round());
        }
    }
}

/// The whole window.
pub fn show(app: &mut App, ui: &mut Ui) {
    meet_fonts(ui.ctx());
    app.sync();
    app.sync_sound();
    keys::handle(app, ui.ctx());
    let dropped: Vec<_> = ui.ctx().input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
    if !dropped.is_empty() {
        app.import(dropped);
    }
    if app.cinema {
        return egui::CentralPanel::no_frame().frame(Frame::new().fill(egui::Color32::BLACK)).show(ui, |ui| viewer::whole(app, ui)).inner;
    }
    let bar = |side: i8| Frame::new().fill(th().header).inner_margin(egui::Margin::symmetric(side, 0));
    Panel::top("top").exact_size(46.0).frame(bar(10)).show(ui, |ui| fill(ui, |ui| top::bar(app, ui)));
    Panel::bottom("status").exact_size(25.0).frame(bar(12)).show(ui, |ui| fill(ui, |ui| top::status(app, ui)));
    let (panel, back) = (th().panel, th().back);
    let height = ui.available_height();
    let keys = |app: &mut App, ui: &mut Ui| {
        if app.keyframes.open {
            dock(app, ui, Side::Bottom, "keyframes", 190.0, 90.0..=height * 0.5, panel, keyframes::show);
        }
    };
    let viewer_ = |app: &mut App, ui: &mut Ui, f: fn(&mut App, &mut Ui)| {
        egui::CentralPanel::no_frame().frame(Frame::new().fill(back)).show(ui, |ui| fill(ui, |ui| f(app, ui)));
    };
    match app.page {
        Page::Media => {
            inspector_panel(app, ui);
            rail(app, ui);
            dock(app, ui, Side::Top, "media viewers", height * 0.5, 200.0..=height - 160.0, back, viewer::pair);
            egui::CentralPanel::no_frame().frame(Frame::new().fill(panel)).show(ui, |ui| fill(ui, |ui| browser::show(app, ui)));
        }
        Page::Edit | Page::Cut => {
            dock(app, ui, Side::Bottom, "timeline", height * 0.45, 170.0..=height - 220.0, panel, |app, ui| {
                if app.page == Page::Cut || app.prefs.layout.overview {
                    timeline::overview(app, ui);
                }
                timeline::show(app, ui);
            });
            keys(app, ui);
            rail(app, ui);
            if app.prefs.layout.browser {
                // The picture keeps at least a third of the window.
                let room = (ui.available_width() * 0.45).max(221.0);
                dock(app, ui, Side::Left, "browser", 318.0, 220.0..=room, panel, browser::show);
            }
            inspector_panel(app, ui);
            viewer_(app, ui, viewer::pair);
        }
        Page::Color => {
            dock(app, ui, Side::Bottom, "grade", 334.0, 236.0..=height - 160.0, panel, |app, ui| {
                let full = ui.available_rect_before_wrap();
                let w = (full.width() * 0.24).clamp(220.0, 460.0);
                let split = full.right() - w;
                let left = egui::Rect::from_min_max(full.min, egui::pos2(split - 1.0, full.bottom()));
                let right = egui::Rect::from_min_max(egui::pos2(split + 1.0, full.top()), full.max);
                ui.scope_builder(egui::UiBuilder::new().max_rect(left), |ui| color::palettes(app, ui));
                ui.painter().vline(split, full.y_range(), egui::Stroke::new(2.0, th().line));
                ui.scope_builder(egui::UiBuilder::new().max_rect(right), |ui| color::scopes(app, ui));
            });
            keys(app, ui);
            Panel::bottom("strip").exact_size(84.0).frame(Frame::new().fill(panel)).show(ui, |ui| fill(ui, |ui| color::clip_strip(app, ui)));
            dock(app, ui, Side::Left, "gallery", 236.0, 120.0..=460.0, panel, gallery::show);
            dock(app, ui, Side::Right, "nodes", 390.0, 200.0..=800.0, panel, nodes::show);
            viewer_(app, ui, viewer::timeline);
        }
        Page::Composite => {
            dock(app, ui, Side::Bottom, "graph", height * 0.4, 150.0..=height - 200.0, panel, |app, ui| {
                composite::toolbar(app, ui);
                graph::show(app, ui);
            });
            keys(app, ui);
            Panel::bottom("strip").exact_size(84.0).frame(Frame::new().fill(panel)).show(ui, |ui| fill(ui, |ui| color::clip_strip(app, ui)));
            dock(app, ui, Side::Left, "node list", 210.0, 130.0..=420.0, panel, composite::library);
            dock(app, ui, Side::Right, "node settings", 330.0, 260.0..=480.0, panel, composite::inspector);
            viewer_(app, ui, nodeview::pair);
        }
        Page::Audio => {
            dock(app, ui, Side::Bottom, "mixer", (height * 0.55).clamp(300.0, 460.0), 230.0..=height - 200.0, panel, mixer::show);
            dock(app, ui, Side::Right, "audio view", 380.0, 240.0..=700.0, panel, viewer::timeline);
            egui::CentralPanel::no_frame().frame(Frame::new().fill(panel)).show(ui, |ui| fill(ui, |ui| timeline::show(app, ui)));
        }
        Page::Deliver => {
            dock(app, ui, Side::Left, "presets", 300.0, 240.0..=420.0, panel, deliver::presets);
            dock(app, ui, Side::Right, "export settings", 350.0, 330.0..=460.0, panel, deliver::settings);
            dock(app, ui, Side::Bottom, "exports", height * 0.34, 150.0..=height - 200.0, panel, deliver::queue);
            viewer_(app, ui, viewer::timeline);
        }
    }
    if app.page == Page::Composite {
        composite::finder(app, ui.ctx());
    } else {
        app.comp.finder = None;
        app.comp.maker = None;
    }
    rack::editor(app, ui.ctx());
    settings::edit_index(app, ui.ctx());
    dialogs::pauses(app, ui.ctx());
    dialogs::show(app, ui.ctx());
    // Files held over the window.
    if ui.ctx().input(|i| !i.raw.hovered_files.is_empty()) {
        let r = ui.ctx().content_rect();
        let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop")));
        p.rect_filled(r, 0.0, egui::Color32::from_black_alpha(170));
        p.rect_stroke(r.shrink(18.0), 12.0, egui::Stroke::new(2.0, th().accent), egui::StrokeKind::Inside);
        widgets::draw_icon(&p, egui::Rect::from_center_size(r.center() - egui::vec2(0.0, 30.0), egui::vec2(44.0, 44.0)), widgets::Icon::Film, th().accent);
        p.text(r.center() + egui::vec2(0.0, 16.0), egui::Align2::CENTER_CENTER, tr("Drop to import"), heavy(20.0), egui::Color32::WHITE);
    }
}

fn rail(app: &mut App, ui: &mut Ui) {
    let edge = Frame::new().fill(th().header);
    Panel::left("rail").exact_size(browser::RAIL).resizable(false).frame(edge).show(ui, |ui| fill(ui, |ui| browser::rail(app, ui)));
}

fn inspector_panel(app: &mut App, ui: &mut Ui) {
    if app.prefs.layout.inspector {
        dock(app, ui, Side::Right, "inspector", 334.0, 280.0..=520.0, th().panel, inspector::show);
    }
}
