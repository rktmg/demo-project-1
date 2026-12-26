// SPDX-License-Identifier: GPL-3.0-or-later
//! The interface in other languages. Texts are written in English where they are used; `tr`
//! looks them up. What is missing in a table stays English.

use crate::prefs::Language;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

static NOW: AtomicU8 = AtomicU8::new(0);

pub fn choose(l: Language) {
    NOW.store(l as u8, Ordering::Relaxed);
}

type Table = HashMap<&'static str, &'static str>;

fn table(text: &'static str) -> Table {
    text.lines().filter_map(|l| l.split_once('\t')).filter(|l| !l.1.is_empty()).collect()
}

/// The text in the chosen language.
pub fn tr(text: &str) -> &str {
    static NEPALI: OnceLock<Table> = OnceLock::new();
    static JAPANESE: OnceLock<Table> = OnceLock::new();
    let t = match NOW.load(Ordering::Relaxed) {
        0 => return text,
        1 => NEPALI.get_or_init(|| table(include_str!("lang/ne.tsv"))),
        _ => JAPANESE.get_or_init(|| table(include_str!("lang/ja.tsv"))),
    };
    t.get(text).copied().unwrap_or(text)
}
