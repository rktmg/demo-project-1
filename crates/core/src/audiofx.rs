// SPDX-License-Identifier: GPL-3.0-or-later
//! The catalogue of sound effects, and the routing of tracks into buses. The samples are made
//! in `yc-render`.

use crate::anim::Anim;
use crate::effects::{defaults, list, n, on, pick, repair_values, EffectParam};
use crate::model::{Id, Timeline};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Kinds of a band of the equalizer.
pub const BAND_KINDS: &[&str] = &["Off", "Bell", "Low Shelf", "High Shelf", "Low Cut", "High Cut", "Notch"];

macro_rules! audio_effects {
    ($($id:ident $label:literal [$($p:tt)*];)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
        pub enum AudioFxKind { $($id),* }
        impl AudioFxKind {
            pub const ALL: &'static [AudioFxKind] = &[$(AudioFxKind::$id),*];
            pub fn label(self) -> &'static str { match self { $(AudioFxKind::$id => $label),* } }
            pub fn params(self) -> &'static [EffectParam] {
                match self { $(AudioFxKind::$id => { const P: &[EffectParam] = list!($($p)*); P }),* }
            }
        }
    };
}

const fn band(kind: f64) -> EffectParam {
    EffectParam { default: kind, ..pick("Band", BAND_KINDS) }
}

audio_effects! {
    Equalizer "Equalizer" [
        band(4.0), n("Frequency", 20.0, 20000.0, 30.0), n("Gain", -24.0, 24.0, 0.0), n("Q", 0.1, 18.0, 0.71),
        band(2.0), n("Frequency", 20.0, 20000.0, 120.0), n("Gain", -24.0, 24.0, 0.0), n("Q", 0.1, 18.0, 0.71),
        band(1.0), n("Frequency", 20.0, 20000.0, 500.0), n("Gain", -24.0, 24.0, 0.0), n("Q", 0.1, 18.0, 1.0),
        band(1.0), n("Frequency", 20.0, 20000.0, 2500.0), n("Gain", -24.0, 24.0, 0.0), n("Q", 0.1, 18.0, 1.0),
        band(3.0), n("Frequency", 20.0, 20000.0, 8000.0), n("Gain", -24.0, 24.0, 0.0), n("Q", 0.1, 18.0, 0.71),
        band(0.0), n("Frequency", 20.0, 20000.0, 18000.0), n("Gain", -24.0, 24.0, 0.0), n("Q", 0.1, 18.0, 0.71),
        n("Output", -24.0, 24.0, 0.0),
    ];
    Compressor "Compressor" [n("Threshold", -60.0, 0.0, -18.0), n("Ratio", 1.0, 20.0, 3.0), n("Attack", 0.1, 200.0, 10.0), n("Release", 5.0, 2000.0, 120.0), n("Knee", 0.0, 24.0, 6.0), n("Make-up", -12.0, 24.0, 0.0), n("Mix", 0.0, 1.0, 1.0),];
    Limiter "Limiter" [n("Gain", 0.0, 24.0, 0.0), n("Ceiling", -24.0, 0.0, -1.0), n("Release", 5.0, 1000.0, 80.0),];
    Gate "Gate" [n("Threshold", -90.0, 0.0, -45.0), n("Range", -90.0, 0.0, -60.0), n("Attack", 0.1, 100.0, 1.0), n("Hold", 0.0, 1000.0, 60.0), n("Release", 5.0, 2000.0, 150.0),];
    DeEsser "De-Esser" [n("Frequency", 2000.0, 12000.0, 6000.0), n("Threshold", -60.0, 0.0, -28.0), n("Amount", 0.0, 24.0, 8.0),];
    Ducker "Ducker" [n("Threshold", -60.0, 0.0, -35.0), n("Amount", 0.0, 60.0, 12.0), n("Attack", 1.0, 1000.0, 80.0), n("Hold", 0.0, 3000.0, 250.0), n("Release", 10.0, 5000.0, 600.0),];
    NoiseReduction "Noise Reduction" [n("Amount", 0.0, 1.0, 0.8), n("Sensitivity", 0.0, 1.0, 0.5),];
    VoiceIsolation "Voice Isolation" [n("Amount", 0.0, 1.0, 1.0),];
    DeHum "De-Hummer" [pick("Mains", &["50 Hz", "60 Hz"]), n("Harmonics", 1.0, 12.0, 6.0), n("Amount", 0.0, 1.0, 1.0),];
    Reverb "Reverb" [n("Mix", 0.0, 1.0, 0.2), n("Size", 0.0, 1.0, 0.5), n("Decay", 0.1, 20.0, 1.8), n("Pre-delay", 0.0, 250.0, 12.0), n("Damping", 0.0, 1.0, 0.4), n("Width", 0.0, 1.0, 1.0),];
    Delay "Delay" [n("Mix", 0.0, 1.0, 0.25), n("Time", 1.0, 2000.0, 375.0), n("Feedback", 0.0, 0.95, 0.35), n("Tone", 200.0, 20000.0, 6000.0), on("Ping-Pong", true),];
    Chorus "Chorus" [n("Mix", 0.0, 1.0, 0.4), n("Rate", 0.02, 10.0, 0.8), n("Depth", 0.0, 20.0, 5.0),];
    Flanger "Flanger" [n("Mix", 0.0, 1.0, 0.5), n("Rate", 0.02, 10.0, 0.25), n("Depth", 0.0, 10.0, 2.5), n("Feedback", -0.95, 0.95, 0.5),];
    Distortion "Distortion" [pick("Type", &["Soft", "Hard", "Tube", "Bit Crush"]), n("Drive", 0.0, 48.0, 12.0), n("Tone", 200.0, 20000.0, 9000.0), n("Mix", 0.0, 1.0, 1.0), n("Output", -24.0, 12.0, -3.0),];
    StereoWidth "Stereo Width" [n("Width", 0.0, 2.0, 1.2), n("Mono Below", 0.0, 500.0, 0.0),];
    PitchShift "Pitch" [n("Semitones", -24.0, 24.0, 0.0), n("Cents", -100.0, 100.0, 0.0),];
    Utility "Channel Tools" [n("Gain", -60.0, 24.0, 0.0), on("Invert Left", false), on("Invert Right", false), on("Swap Sides", false), on("Mono", false),];
    Plugin "Plug-in" [];
}

impl AudioFxKind {
    /// Families for menus.
    pub const GROUPS: &'static [(&'static str, &'static [AudioFxKind])] = &[
        ("Tone", &[AudioFxKind::Equalizer, AudioFxKind::Distortion]),
        (
            "Dynamics",
            &[AudioFxKind::Compressor, AudioFxKind::Limiter, AudioFxKind::Gate, AudioFxKind::Ducker],
        ),
        (
            "Repair",
            &[AudioFxKind::VoiceIsolation, AudioFxKind::NoiseReduction, AudioFxKind::DeEsser, AudioFxKind::DeHum],
        ),
        ("Space", &[AudioFxKind::Reverb, AudioFxKind::Delay, AudioFxKind::Chorus, AudioFxKind::Flanger]),
        ("Tools", &[AudioFxKind::StereoWidth, AudioFxKind::PitchShift, AudioFxKind::Utility]),
    ];

    /// Whether the effect can listen to another track.
    pub fn takes_key(self) -> bool {
        matches!(self, AudioFxKind::Ducker | AudioFxKind::Compressor)
    }
}

/// A plug-in file and the plug-in inside it.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PluginRef {
    pub path: PathBuf,
    pub id: String,
    pub name: String,
    /// Parameters by the plug-in's own number.
    #[serde(default)]
    pub values: BTreeMap<u32, f64>,
    /// The plug-in's own data, as text.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub state: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AudioFx {
    pub kind: AudioFxKind,
    pub enabled: bool,
    #[serde(default)]
    pub values: Vec<Anim>,
    /// The track a ducker or compressor listens to instead of its own sound.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key: Option<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plugin: Option<Box<PluginRef>>,
}

impl AudioFx {
    pub fn new(kind: AudioFxKind) -> Self {
        Self { kind, enabled: true, values: defaults(kind.params()), key: None, plugin: None }
    }

    pub fn plugin(p: PluginRef) -> Self {
        Self { plugin: Some(Box::new(p)), ..Self::new(AudioFxKind::Plugin) }
    }

    pub fn name(&self) -> &str {
        self.plugin.as_ref().map_or(self.kind.label(), |p| &p.name)
    }

    pub fn at(&self, i: usize, frame: i64) -> f64 {
        self.values.get(i).map_or_else(|| self.kind.params()[i].default, |a| a.at(frame))
    }

    pub fn set(&mut self, i: usize, v: f64) {
        self.values[i] = Anim::new(v);
    }

    /// An effect with some values changed.
    pub fn with(kind: AudioFxKind, set: &[(usize, f64)]) -> Self {
        let mut f = Self::new(kind);
        set.iter().for_each(|(i, v)| f.set(*i, *v));
        f
    }

    pub fn repair(&mut self) {
        repair_values(self.kind.params(), &mut self.values);
    }
}

/// Ready-made settings: name and values that differ from the defaults.
pub fn presets(kind: AudioFxKind) -> &'static [(&'static str, &'static [(usize, f64)])] {
    match kind {
        AudioFxKind::Equalizer => &[
            ("Voice Clarity", &[(1, 80.0), (4, 1.0), (5, 250.0), (6, -3.0), (12, 1.0), (13, 3500.0), (14, 3.5), (18, 2.5)]),
            ("Podcast Warmth", &[(1, 70.0), (6, 2.5), (9, 400.0), (10, -2.5), (13, 4500.0), (14, 2.0)]),
            ("Telephone", &[(1, 400.0), (20, 5.0), (21, 3400.0), (13, 1500.0), (14, 5.0)]),
            ("Bass Boost", &[(5, 90.0), (6, 6.0)]),
            ("Air", &[(17, 11000.0), (18, 5.0)]),
            ("Reduce Rumble", &[(1, 110.0)]),
        ],
        AudioFxKind::Compressor => &[
            ("Voice", &[(0, -22.0), (1, 3.0), (2, 8.0), (3, 120.0), (5, 5.0)]),
            ("Gentle Glue", &[(0, -14.0), (1, 1.8), (2, 30.0), (3, 220.0), (4, 10.0), (5, 1.5)]),
            ("Hard", &[(0, -28.0), (1, 8.0), (2, 2.0), (3, 80.0), (4, 2.0), (5, 9.0)]),
        ],
        AudioFxKind::Reverb => &[
            ("Small Room", &[(0, 0.18), (1, 0.2), (2, 0.5), (3, 4.0), (4, 0.6)]),
            ("Hall", &[(0, 0.28), (1, 0.75), (2, 2.8), (3, 25.0), (4, 0.35)]),
            ("Cathedral", &[(0, 0.4), (1, 1.0), (2, 7.0), (3, 45.0), (4, 0.25)]),
            ("Plate", &[(0, 0.25), (1, 0.4), (2, 1.6), (3, 0.0), (4, 0.15)]),
        ],
        AudioFxKind::Delay => &[
            ("Slapback", &[(1, 95.0), (2, 0.1), (4, 0.0)]),
            ("Echo", &[(0, 0.35), (1, 450.0), (2, 0.5)]),
        ],
        _ => &[],
    }
}

/// A copy of a track's sound into a bus.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BusSend {
    pub bus: Id,
    pub db: f64,
    /// Before the track's fader.
    #[serde(default)]
    pub pre: bool,
}

/// What a mixer strip can automate over the timeline.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Auto {
    Volume,
    Pan,
}

impl Auto {
    pub fn default(self) -> f64 {
        0.0
    }
    pub fn range(self) -> (f64, f64) {
        match self {
            Auto::Volume => (-96.0, 12.0),
            Auto::Pan => (-1.0, 1.0),
        }
    }
}

/// Curves over timeline frames. Volume adds to the fader, pan to the pan control.
pub type Automation = BTreeMap<Auto, Anim>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bus {
    pub id: Id,
    pub name: String,
    #[serde(default)]
    pub gain_db: f64,
    #[serde(default)]
    pub pan: f64,
    #[serde(default)]
    pub muted: bool,
    #[serde(default)]
    pub solo: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fx: Vec<AudioFx>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub automation: Automation,
}

impl Bus {
    pub fn new(id: Id, name: impl Into<String>) -> Self {
        Self {
            id,
            name: name.into(),
            gain_db: 0.0,
            pan: 0.0,
            muted: false,
            solo: false,
            fx: Vec::new(),
            automation: Automation::new(),
        }
    }
}

impl Timeline {
    pub fn add_bus(&mut self, name: impl Into<String>) -> Id {
        let id = self.new_id();
        self.buses.push(Bus::new(id, name));
        id
    }

    /// Removes a bus; what went into it goes to the main mix.
    pub fn remove_bus(&mut self, id: Id) {
        self.buses.retain(|b| b.id != id);
        for t in &mut self.audio {
            t.output = t.output.filter(|o| *o != id);
            t.sends.retain(|s| s.bus != id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_effect_is_in_one_group() {
        for k in AudioFxKind::ALL.iter().filter(|k| **k != AudioFxKind::Plugin) {
            assert_eq!(AudioFxKind::GROUPS.iter().filter(|g| g.1.contains(k)).count(), 1, "{k:?}");
        }
    }

    #[test]
    fn presets_name_values_that_exist() {
        for k in AudioFxKind::ALL {
            for (name, set) in presets(*k) {
                for (i, v) in *set {
                    let p = k.params().get(*i).unwrap_or_else(|| panic!("{name}: {i}"));
                    assert!((p.min..=p.max).contains(v), "{name} {}: {v}", p.label);
                }
            }
        }
        // Six bands of four values and the output.
        assert_eq!(AudioFxKind::Equalizer.params().len(), 25);
        assert_eq!(AudioFxKind::Equalizer.params()[20].control, crate::Control::Choice(BAND_KINDS));
    }
}
