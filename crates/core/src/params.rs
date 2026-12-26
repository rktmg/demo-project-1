// SPDX-License-Identifier: GPL-3.0-or-later
//! Every numeric, keyframable property a clip has. One table describes them all; the
//! inspector, the renderer and the mixer read the same defaults and ranges.

use crate::anim::Anim;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamGroup {
    Transform,
    Crop,
    Composite,
    Audio,
    Primaries,
    Adjust,
}

macro_rules! params {
    ($($id:ident $group:ident $label:literal $min:literal $max:literal $def:literal $step:literal $unit:literal;)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        pub enum ParamId { $($id),* }
        impl ParamId {
            pub const ALL: &'static [ParamId] = &[$(ParamId::$id),*];
            pub fn info(self) -> ParamInfo {
                match self { $(ParamId::$id => ParamInfo {
                    group: ParamGroup::$group, label: $label, min: $min, max: $max,
                    default: $def, step: $step, unit: $unit }),* }
            }
        }
    };
}

pub struct ParamInfo {
    pub group: ParamGroup,
    pub label: &'static str,
    pub min: f64,
    pub max: f64,
    pub default: f64,
    /// Change per dragged pixel.
    pub step: f64,
    pub unit: &'static str,
}

params! {
    ZoomX Transform "Zoom X" 0.0 20.0 1.0 0.005 "";
    ZoomY Transform "Zoom Y" 0.0 20.0 1.0 0.005 "";
    PosX Transform "Position X" -16000.0 16000.0 0.0 1.0 "px";
    PosY Transform "Position Y" -16000.0 16000.0 0.0 1.0 "px";
    Rotation Transform "Rotation" -3600.0 3600.0 0.0 0.25 "°";
    AnchorX Transform "Anchor X" -16000.0 16000.0 0.0 1.0 "px";
    AnchorY Transform "Anchor Y" -16000.0 16000.0 0.0 1.0 "px";
    CropL Crop "Left" 0.0 100.0 0.0 0.1 "%";
    CropR Crop "Right" 0.0 100.0 0.0 0.1 "%";
    CropT Crop "Top" 0.0 100.0 0.0 0.1 "%";
    CropB Crop "Bottom" 0.0 100.0 0.0 0.1 "%";
    Opacity Composite "Opacity" 0.0 100.0 100.0 0.5 "%";
    Volume Audio "Volume" -96.0 24.0 0.0 0.1 "dB";
    Pan Audio "Pan" -1.0 1.0 0.0 0.01 "";
    LiftR Primaries "Lift R" -1.0 1.0 0.0 0.002 "";
    LiftG Primaries "Lift G" -1.0 1.0 0.0 0.002 "";
    LiftB Primaries "Lift B" -1.0 1.0 0.0 0.002 "";
    LiftY Primaries "Lift" -1.0 1.0 0.0 0.002 "";
    GammaR Primaries "Gamma R" -1.0 1.0 0.0 0.002 "";
    GammaG Primaries "Gamma G" -1.0 1.0 0.0 0.002 "";
    GammaB Primaries "Gamma B" -1.0 1.0 0.0 0.002 "";
    GammaY Primaries "Gamma" -1.0 1.0 0.0 0.002 "";
    GainR Primaries "Gain R" 0.0 4.0 1.0 0.004 "";
    GainG Primaries "Gain G" 0.0 4.0 1.0 0.004 "";
    GainB Primaries "Gain B" 0.0 4.0 1.0 0.004 "";
    GainY Primaries "Gain" 0.0 4.0 1.0 0.004 "";
    OffsetR Primaries "Offset R" -1.0 1.0 0.0 0.002 "";
    OffsetG Primaries "Offset G" -1.0 1.0 0.0 0.002 "";
    OffsetB Primaries "Offset B" -1.0 1.0 0.0 0.002 "";
    OffsetY Primaries "Offset" -1.0 1.0 0.0 0.002 "";
    Temperature Adjust "Temperature" -100.0 100.0 0.0 0.5 "";
    Tint Adjust "Tint" -100.0 100.0 0.0 0.5 "";
    Contrast Adjust "Contrast" 0.0 3.0 1.0 0.005 "";
    Pivot Adjust "Pivot" 0.0 1.0 0.435 0.002 "";
    Saturation Adjust "Saturation" 0.0 4.0 1.0 0.005 "";
    Hue Adjust "Hue" -180.0 180.0 0.0 0.5 "°";
    Shadows Adjust "Shadows" -100.0 100.0 0.0 0.5 "";
    Highlights Adjust "Highlights" -100.0 100.0 0.0 0.5 "";
}

impl ParamId {
    pub fn is_grade(self) -> bool {
        matches!(self.info().group, ParamGroup::Primaries | ParamGroup::Adjust)
    }
}

/// The parameters that differ from their defaults.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Params(BTreeMap<ParamId, Anim>);

impl Params {
    pub fn at(&self, id: ParamId, frame: i64) -> f64 {
        self.0.get(&id).map_or_else(|| id.info().default, |a| a.at(frame))
    }

    pub fn at_f(&self, id: ParamId, frame: f64) -> f64 {
        self.0.get(&id).map_or_else(|| id.info().default, |a| a.at_f(frame))
    }

    pub fn get(&self, id: ParamId) -> Anim {
        self.0.get(&id).cloned().unwrap_or_else(|| Anim::new(id.info().default))
    }

    pub fn anim(&self, id: ParamId) -> Option<&Anim> {
        self.0.get(&id)
    }

    pub fn put(&mut self, id: ParamId, anim: Anim) {
        if anim == Anim::new(id.info().default) {
            self.0.remove(&id);
        } else {
            self.0.insert(id, anim);
        }
    }

    pub fn modify(&mut self, id: ParamId, f: impl FnOnce(&mut Anim)) {
        let mut a = self.get(id);
        f(&mut a);
        self.put(id, a);
    }

    pub fn set(&mut self, id: ParamId, frame: i64, value: f64) {
        let i = id.info();
        self.modify(id, |a| a.set_value(frame, value.clamp(i.min, i.max)));
    }

    pub fn reset(&mut self, id: ParamId) {
        self.0.remove(&id);
    }

    pub fn iter(&self) -> impl Iterator<Item = (ParamId, &Anim)> {
        self.0.iter().map(|(k, v)| (*k, v))
    }

    pub fn shift_keys(&mut self, by: i64) {
        self.0.values_mut().for_each(|a| a.shift(by));
    }

    /// Takes over every parameter `pick` accepts, resetting those `from` leaves at default.
    pub fn copy_from(&mut self, from: &Params, pick: impl Fn(ParamId) -> bool) {
        for id in ParamId::ALL.iter().copied().filter(|p| pick(*p)) {
            self.put(id, from.get(id));
        }
    }
}
