// SPDX-License-Identifier: GPL-3.0-or-later
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod audio_in;
mod audio_out;
mod cli;
mod commands;
mod exchange;
mod jobs;
mod lang;
mod nested;
mod player;
mod previews;
mod recovery;
mod sound;
mod prefs;
mod theme;
mod tools;
mod ui;
mod vim;
mod work;

#[cfg(test)]
mod tests;

use eframe::egui;

struct Window {
    app: app::App,
    shot: Option<cli::Shot>,
    title: String,
}

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        ui::show(&mut self.app, ui);
        let title = self.app.title();
        if title != self.title {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }
        if ui.ctx().input(|i| i.viewport().close_requested()) && !self.app.quit_now {
            if self.app.doc.is_modified() {
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.app.guarded(app::After::Quit);
            } else {
                self.app.drop_recovery();
            }
        }
        if let Some(s) = &mut self.shot {
            s.step(&mut self.app, ui.ctx());
        }
    }

    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        if self.shot.is_some() {
            // Whatever the pointer hovers would be on the picture.
            raw.events.retain(|e| !matches!(e, egui::Event::PointerMoved(_)));
        }
    }

    fn persist_egui_memory(&self) -> bool {
        self.shot.is_none()
    }
}

fn main() -> std::process::ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let start = match cli::run(&args) {
        cli::Outcome::Done(code) => return code,
        cli::Outcome::Window(s) => s,
    };
    let mut view = egui::ViewportBuilder::default()
        .with_title(yc_core::APP_NAME)
        .with_app_id("yamaarcut")
        .with_icon(eframe::icon_data::from_png_bytes(include_bytes!("../../../assets/icon-256.png")).unwrap_or_default())
        .with_inner_size([1480.0, 880.0])
        .with_min_inner_size([960.0, 600.0])
        .with_drag_and_drop(true);
    if let Some(s) = &start.shot {
        view = view.with_inner_size(s.size).with_decorations(false);
    }
    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions { viewport: view, ..Default::default() };
    #[cfg(windows)]
    {
        options.renderer = eframe::Renderer::Wgpu;
    }
    let r = eframe::run_native(
        yc_core::APP_NAME,
        options,
        Box::new(move |cc| {
            let mut app = app::App::new(&cc.egui_ctx, audio_out::AudioOut::new(), start.shot.is_none());
            if let Some(p) = &start.project {
                app.open(p);
            }
            if !start.media.is_empty() {
                app.import(start.media.clone());
            }
            Ok(Box::new(Window { app, shot: start.shot, title: String::new() }))
        }),
    );
    match r {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("The window could not be opened: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}
