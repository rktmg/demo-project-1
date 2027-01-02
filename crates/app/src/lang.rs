// SPDX-License-Identifier: GPL-3.0-or-later
//! The interface in other languages. Texts are written in English where they are used; `tr`
//! looks them up. What is missing in a table stays English.

use crate::prefs::Language;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

#[cfg(not(test))]
static NOW: AtomicU8 = AtomicU8::new(0);

// Tests run side by side, each with a window of its own.
#[cfg(test)]
thread_local! {
    static NOW: AtomicU8 = const { AtomicU8::new(0) };
}

fn with_now<R>(f: impl FnOnce(&AtomicU8) -> R) -> R {
    #[cfg(not(test))]
    return f(&NOW);
    #[cfg(test)]
    NOW.with(f)
}

pub fn choose(l: Language) {
    with_now(|n| n.store(l as u8, Ordering::Relaxed));
}

type Table = HashMap<&'static str, &'static str>;

fn table(text: &'static str) -> Table {
    text.lines().filter_map(|l| l.split_once('\t')).filter(|l| !l.1.is_empty()).collect()
}

/// Whether a text is one of the interface's own, in either language.
#[cfg(test)]
pub fn is_own(text: &str) -> bool {
    table(include_str!("lang/ne.tsv")).iter().any(|(a, b)| *a == text || *b == text)
}

/// The text in the chosen language.
pub fn tr(text: &str) -> &str {
    static NEPALI: OnceLock<Table> = OnceLock::new();
    let t = match with_now(|n| n.load(Ordering::Relaxed)) {
        0 => return text,
        _ => NEPALI.get_or_init(|| table(include_str!("lang/ne.tsv"))),
    };
    t.get(text).copied().unwrap_or(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Messages without numbers or names in them are in the table.
    #[test]
    fn messages_are_translated() {
        let t = table(include_str!("lang/ne.tsv"));
        let sources = [include_str!("app.rs"), include_str!("tools.rs"), include_str!("work.rs"), include_str!("nested.rs"), include_str!("sound.rs"), include_str!("exchange.rs")];
        let mut missing = Vec::new();
        for s in sources {
            for call in ["say(\"", "complain(\""] {
                for rest in s.split(call).skip(1) {
                    let text = rest.split('"').next().unwrap();
                    if !t.contains_key(text) {
                        missing.push(text);
                    }
                }
            }
        }
        assert!(missing.is_empty(), "{missing:#?}");
    }
}
