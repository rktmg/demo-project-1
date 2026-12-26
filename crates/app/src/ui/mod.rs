// SPDX-License-Identifier: GPL-3.0-or-later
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
use crate::theme::th;
use eframe::egui::{self, Frame, Panel};

/// Panels size themselves by their content; most of these paint without telling, so the space
/// they were given is claimed for them.
fn fill(ui: &mut egui::Ui, f: impl FnOnce(&mut egui::Ui)) {
    let r = ui.max_rect();
    f(ui);
    ui.expand_to_include_rect(r);
}

/// The whole window.
pub fn show(app: &mut App, ui: &mut egui::Ui) {
    app.sync();
    app.sync_sound();
    keys::handle(app, ui.ctx());
    let dropped: Vec<_> = ui.ctx().input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).collect());
    if !dropped.is_empty() {
        app.import(dropped);
    }
    let bar = Frame::new().fill(th().header).inner_margin(egui::Margin::symmetric(8, 3));
    if app.cinema {
        return egui::CentralPanel::no_frame().frame(Frame::new().fill(egui::Color32::BLACK)).show(ui, |ui| viewer::whole(app, ui)).inner;
    }
    Panel::top("menu").exact_size(30.0).frame(bar).show(ui, |ui| top::menu_bar(app, ui));
    Panel::bottom("pages").exact_size(34.0).frame(bar).show(ui, |ui| top::page_bar(app, ui));
    let panel = Frame::new().fill(th().panel);
    let height = ui.available_height();
    let keys = |app: &mut App, ui: &mut egui::Ui| {
        if app.keyframes.open {
            Panel::bottom("keyframes")
                .resizable(true)
                .default_size(190.0)
                .size_range(90.0..=(height * 0.5).max(91.0))
                .frame(panel)
                .show(ui, |ui| fill(ui, |ui| keyframes::show(app, ui)));
        }
    };
    match app.page {
        Page::Media => {
            Panel::right("inspector").resizable(true).default_size(306.0).size_range(250.0..=460.0).frame(panel).show(ui, |ui| fill(ui, |ui| inspector::show(app, ui)));
            Panel::top("media viewers")
                .resizable(true)
                .default_size(height * 0.55)
                .size_range(200.0..=(height - 160.0).max(201.0))
                .frame(Frame::new().fill(th().back))
                .show(ui, |ui| fill(ui, |ui| viewer::pair(app, ui)));
            egui::CentralPanel::no_frame().frame(panel).show(ui, |ui| fill(ui, |ui| pool::show(app, ui)));
        }
        Page::Edit | Page::Cut => {
            Panel::bottom("timeline")
                .resizable(true)
                .default_size(height * 0.47)
                .size_range(170.0..=(height - 200.0).max(171.0))
                .frame(panel)
                .show(ui, |ui| {
                    fill(ui, |ui| {
                        if app.page == Page::Cut {
                            timeline::overview(app, ui);
                        }
                        timeline::show(app, ui);
                    })
                });
            keys(app, ui);
            Panel::left("pool")
                .resizable(true)
                .default_size(320.0)
                .size_range(180.0..=560.0)
                .frame(panel)
                .show(ui, |ui| fill(ui, |ui| pool::show(app, ui)));
            Panel::right("inspector")
                .resizable(true)
                .default_size(306.0)
                .size_range(250.0..=460.0)
                .frame(panel)
                .show(ui, |ui| fill(ui, |ui| inspector::show(app, ui)));
            egui::CentralPanel::no_frame().frame(Frame::new().fill(th().back)).show(ui, |ui| {
                viewer::pair(app, ui);
            });
        }
        Page::Color => {
            Panel::bottom("grade")
                .resizable(true)
                .default_size(296.0)
                .size_range(230.0..=(height - 160.0).max(231.0))
                .frame(panel)
                .show(ui, |ui| {
                    fill(ui, |ui| {
                        let full = ui.available_rect_before_wrap();
                        let w = (full.width() * 0.24).clamp(220.0, 460.0);
                        let split = full.right() - w;
                        let left = egui::Rect::from_min_max(full.min, egui::pos2(split - 1.0, full.bottom()));
                        let right = egui::Rect::from_min_max(egui::pos2(split + 1.0, full.top()), full.max);
                        ui.scope_builder(egui::UiBuilder::new().max_rect(left), |ui| color::palettes(app, ui));
                        ui.painter().vline(split, full.y_range(), egui::Stroke::new(2.0, th().line));
                        ui.scope_builder(egui::UiBuilder::new().max_rect(right), |ui| color::scopes(app, ui));
                    })
                });
            keys(app, ui);
            Panel::bottom("strip").exact_size(84.0).frame(panel).show(ui, |ui| fill(ui, |ui| color::clip_strip(app, ui)));
            Panel::left("gallery")
                .resizable(true)
                .default_size(226.0)
                .size_range(120.0..=460.0)
                .frame(panel)
                .show(ui, |ui| fill(ui, |ui| gallery::show(app, ui)));
            Panel::right("nodes")
                .resizable(true)
                .default_size(400.0)
                .size_range(200.0..=800.0)
                .frame(panel)
                .show(ui, |ui| fill(ui, |ui| nodes::show(app, ui)));
            egui::CentralPanel::no_frame()
                .frame(Frame::new().fill(th().back))
                .show(ui, |ui| fill(ui, |ui| viewer::timeline(app, ui)));
        }
        Page::Composite => {
            Panel::bottom("graph")
                .resizable(true)
                .default_size(height * 0.4)
                .size_range(150.0..=(height - 200.0).max(151.0))
                .frame(panel)
                .show(ui, |ui| {
                    fill(ui, |ui| {
                        composite::toolbar(app, ui);
                        graph::show(app, ui);
                    })
                });
            keys(app, ui);
            Panel::bottom("strip").exact_size(84.0).frame(panel).show(ui, |ui| fill(ui, |ui| color::clip_strip(app, ui)));
            Panel::left("node list")
                .resizable(true)
                .default_size(200.0)
                .size_range(130.0..=420.0)
                .frame(panel)
                .show(ui, |ui| fill(ui, |ui| composite::library(app, ui)));
            Panel::right("node settings")
                .resizable(true)
                .default_size(316.0)
                .size_range(250.0..=460.0)
                .frame(panel)
                .show(ui, |ui| fill(ui, |ui| composite::inspector(app, ui)));
            egui::CentralPanel::no_frame()
                .frame(Frame::new().fill(th().back))
                .show(ui, |ui| fill(ui, |ui| nodeview::pair(app, ui)));
        }
        Page::Audio => {
            Panel::bottom("mixer")
                .resizable(true)
                .default_size((height * 0.55).clamp(300.0, 460.0))
                .size_range(230.0..=(height - 200.0).max(231.0))
                .frame(panel)
                .show(ui, |ui| fill(ui, |ui| mixer::show(app, ui)));
            Panel::right("audio-view").resizable(true).default_size(380.0).size_range(240.0..=700.0).frame(panel).show(
                ui,
                |ui| viewer::timeline(app, ui),
            );
            egui::CentralPanel::no_frame().frame(panel).show(ui, |ui| fill(ui, |ui| timeline::show(app, ui)));
        }
        Page::Deliver => {
            Panel::left("settings").exact_size(330.0).frame(panel).show(ui, |ui| fill(ui, |ui| deliver::settings(app, ui)));
            Panel::right("queue").exact_size(300.0).frame(panel).show(ui, |ui| fill(ui, |ui| deliver::queue(app, ui)));
            Panel::bottom("deliver-timeline")
                .resizable(true)
                .default_size(height * 0.36)
                .size_range(150.0..=(height - 200.0).max(151.0))
                .frame(panel)
                .show(ui, |ui| fill(ui, |ui| timeline::show(app, ui)));
            egui::CentralPanel::no_frame()
                .frame(Frame::new().fill(th().back))
                .show(ui, |ui| fill(ui, |ui| viewer::timeline(app, ui)));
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
    dialogs::show(app, ui.ctx());
    // Files held over the window.
    if ui.ctx().input(|i| !i.raw.hovered_files.is_empty()) {
        let r = ui.ctx().content_rect();
        let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("drop")));
        p.rect_filled(r, 0.0, egui::Color32::from_black_alpha(150));
        let font = egui::FontId::proportional(24.0);
        p.text(r.center(), egui::Align2::CENTER_CENTER, "Drop to import", font, th().bright);
    }
}
