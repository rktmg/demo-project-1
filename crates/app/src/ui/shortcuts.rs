// SPDX-License-Identifier: GPL-3.0-or-later
//! The list of shortcuts, where they can be changed as well.

use super::keys::SUBJECTS;
use super::widgets::*;
use crate::app::*;
use crate::commands::{find, Chord, ALL};
use crate::lang::tr;
use crate::prefs::KeySet;
use crate::theme::*;
use eframe::egui::{self, Event, RichText, Ui};

pub fn show(app: &mut App, ui: &mut Ui) {
    let id = egui::Id::unique("record-shortcut");
    let mut waiting: Option<&'static str> = ui.data(|d| d.get_temp(id)).flatten();
    ui.horizontal(|ui| {
        ui.label(tr("Shortcuts"));
        let mut set = app.prefs.keys;
        egui::ComboBox::from_id_salt("keyset").selected_text(tr(set.label())).width(170.0).show_ui(ui, |ui| {
            for k in KeySet::ALL {
                ui.selectable_value(&mut set, k, tr(k.label()));
            }
        }).response.named("Set of shortcuts");
        if set != app.prefs.keys {
            app.prefs.keys = set;
            app.apply_prefs();
        }
        if ui.add_enabled(!app.prefs.own_keys.is_empty(), egui::Button::new(tr("Forget Own Shortcuts"))).clicked() {
            app.prefs.own_keys.clear();
            app.apply_prefs();
        }
    });
    if app.prefs.keys == KeySet::Vim {
        ui.label(RichText::new(tr("In Vim mode these keys work after Ctrl+\\; press F1 there for the Vim keys.")).color(th().dim).small());
    }
    let find_id = egui::Id::unique("find-shortcut");
    let mut text: String = ui.data(|d| d.get_temp(find_id)).unwrap_or_default();
    ui.add(egui::TextEdit::singleline(&mut text).hint_text(tr("Search")).desired_width(f32::INFINITY)).named("Search shortcuts");
    ui.data_mut(|d| d.insert_temp(find_id, text.clone()));
    let text = text.to_lowercase();
    ui.label(RichText::new(tr("Click a shortcut and press the new keys. Backspace clears it, Esc leaves it as it is.")).color(th().dim).small());
    if let Some(c) = waiting {
        // The next key belongs to the command.
        let key = ui.input_mut(|i| {
            let at = i.events.iter().position(|e| matches!(e, Event::Key { pressed: true, .. } | Event::Copy | Event::Cut | Event::Paste(_)))?;
            Some(i.events.remove(at))
        });
        match key {
            Some(Event::Key { key: egui::Key::Escape, .. }) => waiting = None,
            Some(Event::Key { key: egui::Key::Backspace, modifiers, .. }) if modifiers.is_none() => {
                app.prefs.own_keys.insert(c.into(), String::new());
                waiting = None;
            }
            Some(Event::Key { key, modifiers, .. }) => {
                app.prefs.own_keys.insert(c.into(), Chord::new(key, modifiers).text());
                waiting = None;
            }
            _ => {}
        }
        if waiting.is_none() {
            app.apply_prefs();
        }
        ui.ctx().request_repaint();
    }
    egui::ScrollArea::vertical().max_height((ui.ctx().content_rect().height() - 260.0).max(160.0)).auto_shrink([false, false]).show(ui, |ui| {
        let known: Vec<&str> = SUBJECTS.iter().flat_map(|s| s.1.iter().copied()).collect();
        let others: Vec<&str> = ALL.iter().map(|c| c.id).filter(|i| !known.contains(i)).collect();
        for (title, ids) in SUBJECTS.iter().map(|s| (s.0, s.1.to_vec())).chain([("More", others)]) {
            let rows: Vec<_> = ids
                .iter()
                .filter_map(|i| find(i))
                .filter(|c| text.is_empty() || tr(c.label).to_lowercase().contains(&text) || app.keymap.shown(c.id).to_lowercase().contains(&text))
                .collect();
            if rows.is_empty() {
                continue;
            }
            ui.add_space(6.0);
            ui.label(RichText::new(tr(title)).strong().color(th().bright));
            egui::Grid::new(title).num_columns(2).min_col_width(250.0).spacing([16.0, 3.0]).striped(true).show(ui, |ui| {
                for c in rows {
                    ui.label(tr(c.label));
                    let mine = app.prefs.own_keys.contains_key(c.id);
                    let keys: Vec<String> = app.keymap.keys(c.id).iter().map(|k| k.shown()).collect();
                    let shown = if waiting == Some(c.id) { tr("Press the keys…").to_string() } else { keys.join("   ") };
                    let color = if waiting == Some(c.id) { th().selected } else if mine { th().good } else { th().accent };
                    let b = egui::Button::new(RichText::new(if shown.is_empty() { "—".into() } else { shown }).color(color)).frame(false);
                    let r = ui.add_sized([200.0, 18.0], b).named(&format!("Shortcut of {}", c.label));
                    if r.clicked() {
                        waiting = Some(c.id);
                    }
                    ui.end_row();
                }
            });
        }
    });
    ui.data_mut(|d| d.insert_temp(id, waiting));
}

/// Whether the dialog waits for keys, so that Esc and Enter do not close it.
pub fn is_waiting(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<Option<&'static str>>(egui::Id::unique("record-shortcut"))).flatten().is_some()
}
