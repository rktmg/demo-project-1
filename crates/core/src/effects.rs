// SPDX-License-Identifier: GPL-3.0-or-later
//! The catalogue of picture effects. The pixels are made in `yc-render`.

use crate::anim::Anim;
use serde::{Deserialize, Serialize};

pub struct EffectParam {
    pub label: &'static str,
    pub min: f64,
    pub max: f64,
    pub default: f64,
}

const fn p(label: &'static str, min: f64, max: f64, default: f64) -> EffectParam {
    EffectParam { label, min, max, default }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum EffectKind {
    GaussianBlur,
    Sharpen,
    Vignette,
    Mosaic,
    FilmGrain,
    ChromaKey,
    Invert,
    Posterize,
}

impl EffectKind {
    pub const ALL: [EffectKind; 8] = [
        EffectKind::GaussianBlur,
        EffectKind::Sharpen,
        EffectKind::Vignette,
        EffectKind::Mosaic,
        EffectKind::FilmGrain,
        EffectKind::ChromaKey,
        EffectKind::Invert,
        EffectKind::Posterize,
    ];

    pub fn label(self) -> &'static str {
        match self {
            EffectKind::GaussianBlur => "Gaussian Blur",
            EffectKind::Sharpen => "Sharpen",
            EffectKind::Vignette => "Vignette",
            EffectKind::Mosaic => "Mosaic",
            EffectKind::FilmGrain => "Film Grain",
            EffectKind::ChromaKey => "Chroma Key",
            EffectKind::Invert => "Invert",
            EffectKind::Posterize => "Posterize",
        }
    }

    /// Lengths are pixels of a 1080-line picture, so an effect looks the same at every
    /// preview and export size.
    pub fn params(self) -> &'static [EffectParam] {
        const BLUR: &[EffectParam] = &[p("Radius", 0.0, 200.0, 12.0)];
        const SHARPEN: &[EffectParam] = &[p("Amount", 0.0, 5.0, 0.6), p("Radius", 0.5, 20.0, 1.5)];
        const VIGNETTE: &[EffectParam] =
            &[p("Amount", 0.0, 1.0, 0.6), p("Size", 0.0, 1.5, 0.75), p("Softness", 0.01, 1.0, 0.5)];
        const MOSAIC: &[EffectParam] = &[p("Block Size", 1.0, 400.0, 24.0)];
        const GRAIN: &[EffectParam] = &[p("Amount", 0.0, 1.0, 0.15)];
        const KEY: &[EffectParam] = &[
            p("Key Hue", 0.0, 360.0, 120.0),
            p("Tolerance", 0.0, 180.0, 45.0),
            p("Softness", 0.0, 90.0, 20.0),
            p("Despill", 0.0, 1.0, 0.8),
        ];
        const INVERT: &[EffectParam] = &[p("Mix", 0.0, 1.0, 1.0)];
        const POSTER: &[EffectParam] = &[p("Levels", 2.0, 32.0, 6.0)];
        match self {
            EffectKind::GaussianBlur => BLUR,
            EffectKind::Sharpen => SHARPEN,
            EffectKind::Vignette => VIGNETTE,
            EffectKind::Mosaic => MOSAIC,
            EffectKind::FilmGrain => GRAIN,
            EffectKind::ChromaKey => KEY,
            EffectKind::Invert => INVERT,
            EffectKind::Posterize => POSTER,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Effect {
    pub kind: EffectKind,
    pub enabled: bool,
    pub values: Vec<Anim>,
}

impl Effect {
    pub fn new(kind: EffectKind) -> Self {
        Self {
            kind,
            enabled: true,
            values: kind.params().iter().map(|p| Anim::new(p.default)).collect(),
        }
    }

    pub fn at(&self, i: usize, frame: i64) -> f64 {
        self.values.get(i).map_or_else(|| self.kind.params()[i].default, |a| a.at(frame))
    }

    /// Fills in values a project written by another version does not have.
    pub fn repair(&mut self) {
        let p = self.kind.params();
        self.values.truncate(p.len());
        while self.values.len() < p.len() {
            self.values.push(Anim::new(p[self.values.len()].default));
        }
    }
}
