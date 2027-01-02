// SPDX-License-Identifier: GPL-3.0-or-later
//! All cameras of the multicam clip under the playhead, side by side. The pictures come from a
//! timeline made for it, in which every camera has a corner of the frame.

use super::widgets::*;
use crate::app::*;
use crate::audio_out::AudioOut;
use crate::lang::tr;
use crate::player::Player;
use crate::theme::*;
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, Sense, Stroke, Ui};
use std::sync::Arc;
use yc_core::*;
use yc_render::Mixer;

pub struct Cameras {
    player: Player,
    /// Revision of the project and the timeline it was made for.
    made: (u64, Id),
}

fn columns(n: usize) -> usize {
    (1..).find(|c| c * c >= n).unwrap()
}

/// A project that shows every track of a multicam timeline in a cell of its own.
fn wall(p: &Project, n: &Timeline) -> Project {
    let mut q = p.clone();
    let k = columns(n.video.len());
    let mut t = n.clone();
    t.audio.iter_mut().for_each(|t| t.clips.clear());
    for (i, track) in t.video.iter_mut().enumerate() {
        track.enabled = true;
        let cell = |i: usize, size: u32| ((i as f64 + 0.5) / k as f64 - 0.5) * size as f64;
        for c in &mut track.clips {
            let c = Arc::make_mut(c);
            c.params = Params::default();
            for (id, v) in [
                (ParamId::ZoomX, 1.0 / k as f64),
                (ParamId::ZoomY, 1.0 / k as f64),
                (ParamId::PosX, cell(i % k, n.width)),
                (ParamId::PosY, cell(i / k, n.height)),
            ] {
                c.params.set(id, 0, v);
            }
            (c.transition_in, c.transition_out) = (None, None);
        }
    }
    q.active = q.timelines.iter().position(|x| x.id == n.id).unwrap_or(0);
    let at = q.active;
    q.timelines[at] = t;
    q
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let area = ui.available_rect_before_wrap();
    let frame = app.playhead();
    let found = app.multicam_at(frame).and_then(|(id, _)| app.t().clip(id).cloned());
    let (head, _) = ui.allocate_exact_size(vec2(area.width(), size::BAR), Sense::hover());
    ui.painter().rect_filled(head, 0.0, th().header);
    label_at(ui.painter(), head.center(), Align2::CENTER_CENTER, tr("Cameras"), 13.0, th().bright);
    let left = Rect::from_min_size(head.min + vec2(6.0, 4.0), vec2(170.0, 20.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(left), |ui| {
        ui.horizontal(|ui| {
            if ui.small_button("×").on_hover_text(tr("Close")).clicked() {
                app.multicam_view = false;
            }
            ui.checkbox(&mut app.multicam_sound, tr("Sound too")).on_hover_text(tr("Switching the camera takes its sound along"));
        });
    });
    let Some(clip) = found else {
        label_at(ui.painter(), area.center(), Align2::CENTER_CENTER, tr("No multicam clip under the playhead"), 13.0, th().dim);
        return;
    };
    let project = app.doc.project().clone();
    let Some(n) = clip.nested_id().and_then(|n| project.timeline_by_id(n)) else { return };
    let made = (app.doc.revision(), n.id);
    if app.cameras.as_ref().is_none_or(|c| c.made.1 != n.id) {
        let ctx = ui.ctx().clone();
        let p = Player::new(
            Arc::new(wall(&project, n)),
            AudioOut::silent(),
            Mixer::new(app.store.clone()),
            app.engines.clone(),
            Arc::new(move || ctx.request_repaint()),
        );
        p.set_cache(32 << 20, false);
        app.cameras = Some(Cameras { player: p, made });
    }
    let cams = app.cameras.as_mut().unwrap();
    if cams.made != made {
        cams.player.set_project(Arc::new(wall(&project, n)));
        cams.made = made;
    }
    let inner = n.fps.us_to_frames(clip.source_us(frame - clip.start, project.timeline().fps) + 50);
    cams.player.seek(inner);
    let body = Rect::from_min_max(pos2(area.left(), head.bottom()), area.max).shrink(6.0);
    let k = (body.width() / n.width as f32).min(body.height() / n.height as f32);
    let r = Rect::from_center_size(body.center(), vec2(n.width as f32, n.height as f32) * k);
    let s = (k * ui.ctx().pixels_per_point()).min(1.0);
    let even = |v: f32| ((v * s / 2.0).round() as usize * 2).max(2);
    cams.player.set_size(even(n.width as f32), even(n.height as f32));
    let shown = cams.player.with_shown(|s| (s.serial, s.image.clone()));
    ui.painter().rect_filled(r, 0.0, Color32::BLACK);
    if let Some((serial, img)) = shown {
        let id = texture(app, "cameras", serial, [img.w, img.h], || img.data.clone());
        ui.painter().image(id, r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
    }
    let c = columns(n.video.len());
    let cell = r.size() / c as f32;
    for (i, track) in n.video.iter().enumerate() {
        let b = Rect::from_min_size(r.min + vec2((i % c) as f32 * cell.x, (i / c) as f32 * cell.y), cell);
        let resp = ui.interact(b, ui.scope_id().with(("camera", i)), Sense::click());
        let on = clip.angle.unwrap_or(0) == i;
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, format!("Camera {}", i + 1)));
        let color = if on { if app.player.is_playing() { th().danger } else { th().selected } } else if resp.hovered() { th().bright } else { th().gray(70) };
        ui.painter().rect_stroke(b.shrink(1.0), 2.0, Stroke::new(if on { 3.0 } else { 1.0 }, color), egui::StrokeKind::Inside);
        let text = format!("{}  {}", i + 1, track.name);
        let g = fit_text(ui.painter(), &text, FontId::proportional(11.0), th().on_clip(), b.width() - 14.0);
        let back = Rect::from_min_size(pos2(b.left() + 5.0, b.bottom() - 20.0), g.size() + vec2(6.0, 3.0));
        ui.painter().rect_filled(back, 2.0, Color32::from_black_alpha(160));
        ui.painter().galley(back.min + vec2(3.0, 1.0), g, th().on_clip());
        if resp.clicked() {
            // A click cuts to the camera; with Alt the whole clip changes.
            let whole = ui.input(|i| i.modifiers.alt);
            app.choose_angle(i, !whole);
        }
        resp.on_hover_text(tr("Click: cut to this camera at the playhead. Alt+click: change the whole clip."));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_cover_the_frame() {
        assert_eq!([1, 2, 4, 5, 9, 10].map(columns), [1, 2, 2, 3, 3, 4]);
        let mut p = Project::new("p");
        let ids: Vec<Id> = (0..5)
            .map(|i| {
                let mut m = MediaItem::stub(format!("{i}.mp4").into(), MediaKind::Video);
                (m.width, m.height, m.duration_us, m.fps) = (640, 360, 5_000_000, Rational::new(24, 1));
                p.add_media(m)
            })
            .collect();
        let angles: Vec<_> = ids.iter().map(|m| nest::Angle { media: *m, offset_us: 0 }).collect();
        let id = p.make_multicam(&angles).unwrap();
        let q = wall(&p, p.timeline_by_id(id).unwrap());
        let last = &q.timeline().video[4].clips[0].params;
        assert_eq!((last.at(ParamId::PosX, 0), last.at(ParamId::PosY, 0)), (0.0, 0.0));
        let first = &q.timeline().video[0].clips[0].params;
        assert!((first.at(ParamId::PosX, 0) + 640.0 / 3.0).abs() < 1e-9 && (first.at(ParamId::ZoomX, 0) - 1.0 / 3.0).abs() < 1e-9);
    }
}
