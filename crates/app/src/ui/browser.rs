// SPDX-License-Identifier: GPL-3.0-or-later
//! The left side: a rail with the kinds of things a film is made of, and beside it what there
//! is of the chosen kind.

use super::pool::{cells, plus, star, GAP};
use super::widgets::*;
use crate::app::*;
use crate::lang::tr;
use crate::prefs::Shelf;
use crate::previews::{Previews, PHASES};
use crate::theme::*;
use eframe::egui::{self, pos2, vec2, Color32, FontId, Rect, RichText, Sense, Ui};
use yc_core::*;

pub const RAIL: f32 = 72.0;

fn icon(s: Shelf) -> Icon {
    match s {
        Shelf::Media => Icon::Film,
        Shelf::Audio => Icon::Music,
        Shelf::Titles => Icon::Titles,
        Shelf::Transitions => Icon::Dissolve,
        Shelf::Effects => Icon::Sparkle,
        Shelf::Filters => Icon::Filters,
        Shelf::Graphics => Icon::Shapes,
        Shelf::Captions => Icon::Captions,
    }
}

fn tip(s: Shelf) -> &'static str {
    match s {
        Shelf::Media => "Your video, sound and pictures",
        Shelf::Audio => "Music, voice-over, sound effects and repairs",
        Shelf::Titles => "Texts and credits",
        Shelf::Transitions => "How one clip turns into the next",
        Shelf::Effects => "Blur, light, keying, distortion and more",
        Shelf::Filters => "Finished looks and colour changes",
        Shelf::Graphics => "Colours, patterns and layers",
        Shelf::Captions => "Subtitles, typed or made from speech",
    }
}

/// The rail. A click on the open kind folds the browser away.
pub fn rail(app: &mut App, ui: &mut Ui) {
    let full = ui.max_rect();
    let n = Shelf::ALL.len() as f32;
    let h = ((full.height() - 8.0) / n).clamp(34.0, 56.0);
    for (i, s) in Shelf::ALL.into_iter().enumerate() {
        let r = Rect::from_min_size(pos2(full.left() + 5.0, full.top() + 6.0 + i as f32 * h), vec2(full.width() - 10.0, h - 4.0));
        let resp = ui.interact(r, ui.scope_id().with(("shelf", i)), Sense::click());
        let on = app.prefs.layout.browser && app.prefs.layout.shelf == s;
        resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, format!("{} browser", s.label())));
        let c = if on { th().accent.lerp_to_gamma(th().bright, 0.2) } else if resp.hovered() { th().bright } else { th().dim };
        if on || resp.hovered() {
            ui.painter().rect_filled(r, size::ROUND_CARD, if on { th().accent.gamma_multiply(0.16) } else { th().hover });
        }
        // Low windows leave the words out.
        let words = h >= 46.0;
        let at = if words { pos2(r.center().x, r.top() + 17.0) } else { r.center() };
        draw_icon(ui.painter(), Rect::from_center_size(at, vec2(18.0, 18.0)), icon(s), c);
        if words {
            let g = fit_text(ui.painter(), tr(s.label()), FontId::proportional(10.5), c, r.width());
            ui.painter().galley(pos2(r.center().x - g.size().x / 2.0, r.top() + 31.0), g, c);
        }
        if resp.on_hover_text(format!("{}: {}", tr(s.label()), tr(tip(s)))).clicked() {
            let l = &mut app.prefs.layout;
            l.browser = !(on && l.browser);
            l.shelf = s;
            app.search.clear();
        }
    }
}

/// What belongs to a kind, in groups.
fn groups(s: Shelf) -> Vec<(&'static str, Vec<LibraryItem>)> {
    use LibraryItem::*;
    let effects = |g: EffectGroup| (g.label(), EffectKind::ALL.iter().filter(|e| e.group() == g).map(|e| Effect(*e)).collect());
    match s {
        Shelf::Titles => vec![("Titles", (0..yc_core::Title::presets().len()).map(Title).collect())],
        Shelf::Transitions => {
            use TransitionKind as T;
            let soft = [T::CrossDissolve, T::AdditiveDissolve, T::BlurDissolve, T::DipToBlack, T::DipToWhite, T::NoiseDissolve, T::PixelDissolve];
            let moving = [T::Slide, T::SlideUp, T::Push, T::PushUp, T::Split, T::Zoom, T::CrossZoom, T::Spin, T::WhipPan, T::Glitch, T::LightLeak];
            let wipes = T::VIDEO.iter().copied().filter(|t| !soft.contains(t) && !moving.contains(t));
            vec![
                ("Dissolves", soft.map(Transition).to_vec()),
                ("Motion", moving.map(Transition).to_vec()),
                ("Wipes", wipes.map(Transition).collect()),
                ("For Sound", T::AUDIO.iter().map(|t| Transition(*t)).collect()),
            ]
        }
        Shelf::Effects => EffectGroup::ALL.into_iter().filter(|g| *g != EffectGroup::Color).map(effects).collect(),
        Shelf::Filters => vec![("Looks", (0..grade::looks().len()).map(Look).collect()), effects(EffectGroup::Color)],
        Shelf::Graphics => vec![
            ("Layers", vec![Solid, Adjustment, Composition]),
            ("Patterns and Backgrounds", GeneratorKind::ALL.iter().map(|g| Generator(*g)).collect()),
        ],
        Shelf::Audio => vec![
            ("Audio Effects", AudioFxKind::ALL.iter().filter(|e| **e != AudioFxKind::Plugin).map(|e| AudioEffect(*e)).collect()),
            ("Fades Between Clips", TransitionKind::AUDIO.iter().map(|t| Transition(*t)).collect()),
        ],
        Shelf::Media | Shelf::Captions => Vec::new(),
    }
}

/// Everything there is, for the search over all kinds.
pub fn everything() -> Vec<LibraryItem> {
    let mut all: Vec<LibraryItem> = Vec::new();
    for s in Shelf::ALL {
        for i in groups(s).into_iter().flat_map(|g| g.1) {
            if !all.contains(&i) {
                all.push(i);
            }
        }
    }
    all
}

fn has_picture(i: LibraryItem) -> bool {
    !matches!(i, LibraryItem::AudioEffect(_)) && !matches!(i, LibraryItem::Transition(t) if t.is_audio())
}

pub fn show(app: &mut App, ui: &mut Ui) {
    let shelf = app.prefs.layout.shelf;
    match shelf {
        Shelf::Media => return super::pool::show(app, ui),
        Shelf::Captions => return captions(app, ui),
        _ => {}
    }
    panel_title(ui, shelf.label(), |_| {});
    egui::Frame::new().inner_margin(egui::Margin { left: 12, right: 10, top: 8, bottom: 0 }).show(ui, |ui| {
        let w = ui.available_width();
        search(ui, &mut app.search, "Search titles, effects, transitions…", w);
        egui::ScrollArea::vertical().id_salt(("shelf", shelf as u8)).auto_shrink([false, false]).show(ui, |ui| {
            let find = app.search.trim().to_lowercase();
            if !find.is_empty() {
                return found(app, ui, shelf, &find);
            }
            if shelf == Shelf::Audio {
                sound_tools(app, ui);
            }
            let all = groups(shelf);
            let loved: Vec<_> = all.iter().flat_map(|g| &g.1).copied().filter(|i| app.prefs.favorites.contains(&i.key())).collect();
            if !loved.is_empty() {
                group(app, ui, "With a Star", loved);
            }
            for (title, items) in all {
                group(app, ui, title, items);
            }
            if shelf == Shelf::Filters {
                section(ui, "LUTs", |ui| {
                    super::gallery::luts(app, ui);
                    if labelled(ui, Icon::Folder, "Add a folder…", "A folder with .cube files").clicked() {
                        app.lut_folder_dialog();
                    }
                });
            }
        });
    });
}

fn found(app: &mut App, ui: &mut Ui, shelf: Shelf, find: &str) {
    let fits = |i: &LibraryItem| i.label().to_lowercase().contains(find) || tr(i.label()).to_lowercase().contains(find);
    let here: Vec<_> = groups(shelf).into_iter().flat_map(|g| g.1).filter(|i| fits(i)).collect();
    let others: Vec<_> = everything().into_iter().filter(|i| fits(i) && !here.contains(i)).collect();
    if here.is_empty() && others.is_empty() {
        return empty(ui, Icon::Search, "Nothing found", "Try another word, or look through the kinds at the left.");
    }
    if !here.is_empty() {
        group(app, ui, shelf.label(), here);
    }
    if !others.is_empty() {
        group(app, ui, "Elsewhere", others);
    }
}

fn group(app: &mut App, ui: &mut Ui, title: &str, items: Vec<LibraryItem>) {
    section(ui, title, |ui| {
        let (cell, columns) = cells(ui, 96.0);
        let (cards, lines): (Vec<_>, Vec<_>) = items.into_iter().partition(|i| has_picture(*i));
        for row in cards.chunks(columns) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                for i in row {
                    ui.push_id(title, |ui| card(app, ui, *i, cell));
                }
            });
        }
        for i in lines {
            ui.push_id(title, |ui| line(app, ui, i));
        }
    });
}

/// What a click on the plus does, said in words.
fn use_tip(i: LibraryItem) -> &'static str {
    match i {
        LibraryItem::Effect(_) | LibraryItem::Look(_) | LibraryItem::AudioEffect(_) => "Put it on the selected clip",
        LibraryItem::Transition(_) => "Put it at the nearest cut",
        _ => "Add it at the playhead",
    }
}

fn love(app: &mut App, i: LibraryItem) {
    let k = i.key();
    match app.prefs.favorites.iter().position(|x| *x == k) {
        Some(n) => drop(app.prefs.favorites.remove(n)),
        None => app.prefs.favorites.push(k),
    }
}

fn card(app: &mut App, ui: &mut Ui, i: LibraryItem, cell: egui::Vec2) {
    let (r, resp) = ui.allocate_exact_size(cell, Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, i.label()));
    if !ui.is_rect_visible(r) {
        return;
    }
    let pic = Rect::from_min_size(r.min, vec2(cell.x, cell.y - 22.0));
    let over = ui.rect_contains_pointer(r);
    // While the pointer rests on it, it moves.
    let mut phase = Previews::rest(i);
    if over && Previews::moves(i) {
        phase = (ui.input(|i| i.time) * 12.0) as usize % PHASES;
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
    }
    ui.painter().rect_filled(pic, size::ROUND, th().field);
    let ready = app.previews.get(i, phase).map(|p| (phase, p)).or_else(|| app.previews.get(i, Previews::rest(i)).map(|p| (Previews::rest(i), p)));
    if let Some((phase, p)) = ready {
        let id = texture(app, &format!("lib{}-{phase}", i.key()), 1, [p.w, p.h], || p.data.clone());
        let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        egui::Image::new((id, pic.size())).corner_radius(size::ROUND).uv(whole).paint_at(ui, pic);
    }
    match i {
        LibraryItem::Adjustment | LibraryItem::Composition => {
            // These show what is under them; a sign says what they are.
            ui.painter().rect_filled(pic, size::ROUND, Color32::from_black_alpha(120));
            let sign = if i == LibraryItem::Adjustment { Icon::Filters } else { Icon::Node };
            draw_icon(ui.painter(), Rect::from_center_size(pic.center(), vec2(22.0, 22.0)), sign, Color32::WHITE);
        }
        _ => {}
    }
    if over {
        ui.painter().rect_stroke(pic, size::ROUND, egui::Stroke::new(1.0, th().dim), egui::StrokeKind::Inside);
    }
    let name = tr(i.label());
    let g = fit_text(ui.painter(), name, FontId::proportional(11.5), if over { th().bright } else { th().text }, cell.x - 2.0);
    ui.painter().galley(pos2(r.left() + 1.0, pic.bottom() + 4.0), g, th().text);
    if resp.double_clicked() {
        app.add_library(i);
    }
    resp.dnd_set_drag_payload(Payload::Library(i));
    let loved = app.prefs.favorites.contains(&i.key());
    if star(ui, pic, i.key(), loved, over) {
        love(app, i);
    }
    if plus(ui, pic, i.key(), over, use_tip(i)) {
        app.add_library(i);
    }
}

/// A thing that is heard, not seen.
fn line(app: &mut App, ui: &mut Ui, i: LibraryItem) {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, i.label()));
    let over = ui.rect_contains_pointer(r);
    if over {
        ui.painter().rect_filled(r, size::ROUND, th().hover);
    }
    let sign = if matches!(i, LibraryItem::Transition(_)) { Icon::Dissolve } else { Icon::Pulse };
    draw_icon(ui.painter(), Rect::from_center_size(pos2(r.left() + 14.0, r.center().y), vec2(14.0, 14.0)), sign, th().good);
    let g = fit_text(ui.painter(), tr(i.label()), FontId::proportional(12.5), th().text, r.width() - 84.0);
    ui.painter().galley(pos2(r.left() + 32.0, r.center().y - g.size().y / 2.0), g, th().text);
    if resp.double_clicked() {
        app.add_library(i);
    }
    resp.dnd_set_drag_payload(Payload::Library(i));
    let loved = app.prefs.favorites.contains(&i.key());
    let spot = Rect::from_min_max(pos2(r.right() - 52.0, r.top() + 1.0), pos2(r.right() - 28.0, r.bottom()));
    if star(ui, spot, i.key(), loved, over) {
        love(app, i);
    }
    if plus(ui, r.expand2(vec2(0.0, -1.0)), i.key(), over, use_tip(i)) {
        app.add_library(i);
    }
}

/// A button as wide as the panel for a tool that works on the selection.
pub fn tool(app: &mut App, ui: &mut Ui, icon: Icon, id: &str, text: &str) {
    let Some(c) = crate::commands::find(id) else { return };
    let on = (c.on)(app);
    let h = if text.is_empty() { 32.0 } else { 44.0 };
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, c.label));
    ui.painter().rect_filled(r, size::ROUND_CARD, if resp.hovered() && on { th().hover } else { th().header });
    let (bright, dim) = if on { (th().text, th().dim) } else { (th().gray(95), th().gray(80)) };
    draw_icon(ui.painter(), Rect::from_center_size(pos2(r.left() + 19.0, r.center().y), vec2(17.0, 17.0)), icon, if on { th().accent } else { th().gray(80) });
    let g = fit_text(ui.painter(), tr(c.label), heavy(12.0), bright, r.width() - 44.0);
    let y = if text.is_empty() { r.center().y - g.size().y / 2.0 } else { r.top() + 7.0 };
    ui.painter().galley(pos2(r.left() + 38.0, y), g, bright);
    if !text.is_empty() {
        let g = fit_text(ui.painter(), tr(text), FontId::proportional(11.0), dim, r.width() - 44.0);
        ui.painter().galley(pos2(r.left() + 38.0, r.top() + 23.0), g, dim);
    }
    if resp.clicked() && on {
        (c.run)(app);
    }
}

fn sound_tools(app: &mut App, ui: &mut Ui) {
    section(ui, "Tools", |ui| {
        tool(app, ui, Icon::Mic, "record", "Speak over the film");
        tool(app, ui, Icon::Blade, "remove-pauses", "Cuts silence out of speech");
        tool(app, ui, Icon::Beat, "find-beats", "Marks the beat of a song to cut on");
        tool(app, ui, Icon::Volume, "even-loudness", "Brings clips to the same loudness");
    });
}

/// Captions: the ways to make them, and all there are.
fn captions(app: &mut App, ui: &mut Ui) {
    panel_title(ui, "Captions", |_| {});
    egui::Frame::new().inner_margin(egui::Margin { left: 12, right: 10, top: 8, bottom: 0 }).show(ui, |ui| {
        egui::ScrollArea::vertical().id_salt("captions").auto_shrink([false, false]).show(ui, |ui| {
            tool(app, ui, Icon::Mic, "auto-captions", "From what is said, on this computer");
            tool(app, ui, Icon::Plus, "caption", "Type one at the playhead");
            ui.horizontal_wrapped(|ui| {
                for (id, icon, text) in [("import-subtitles", Icon::Folder, "Import"), ("export-subtitles", Icon::Share, "Export"), ("split-caption", Icon::Blade, "Split")] {
                    let on = crate::commands::find(id).is_some_and(|c| (c.on)(app));
                    if ui.add_enabled_ui(on, |ui| labelled(ui, icon, text, "")).inner.clicked() {
                        app.run(id);
                    }
                }
            });
            ui.add_space(4.0);
            let tracks = app.t().subtitle.len();
            if tracks == 0 || app.t().subtitle.iter().all(|t| t.clips.is_empty()) {
                return empty(ui, Icon::Captions, "No captions yet", "They show below the picture and can go into the film or a file of their own.");
            }
            let now = app.primary().map_or(0, |c| c.1.id);
            for i in 0..tracks {
                let r = TrackRef::subtitle(i);
                let name = app.t().track_name(r);
                section(ui, &name, |ui| {
                    ui.push_id(i, |ui| super::extras::list(app, ui, r, now));
                });
            }
            ui.label(RichText::new(tr("Select a caption to change its text and look at the right.")).color(th().dim).small());
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn everything_has_its_place() {
        let all = everything();
        for e in EffectKind::ALL {
            assert!(all.contains(&LibraryItem::Effect(*e)), "{e:?}");
        }
        for t in TransitionKind::VIDEO.iter().chain(TransitionKind::AUDIO) {
            assert!(all.contains(&LibraryItem::Transition(*t)), "{t:?}");
        }
        for g in GeneratorKind::ALL {
            assert!(all.contains(&LibraryItem::Generator(*g)));
        }
        for a in AudioFxKind::ALL.iter().filter(|a| **a != AudioFxKind::Plugin) {
            assert!(all.contains(&LibraryItem::AudioEffect(*a)));
        }
        let mut keys: Vec<_> = all.iter().map(|i| i.key()).collect();
        keys.sort();
        let n = keys.len();
        keys.dedup();
        assert_eq!(keys.len(), n, "keys are one of a kind");
    }
}
