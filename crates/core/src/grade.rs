// SPDX-License-Identifier: GPL-3.0-or-later
//! The grade of a clip or timeline: a chain of nodes. A node works on the whole picture or, with
//! a qualifier or power windows, on a part of it.

use crate::anim::Anim;
use crate::curve::Curve;
use crate::model::{BlendMode, Curves, Id};
use crate::params::{ParamId, Params};
use crate::path::{AnimPath, Motion, PathPoint};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::Arc;

fn yes() -> bool {
    true
}
fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

/// How a node is wired to the ones before it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Join {
    /// Works on the result of everything before it.
    #[default]
    Serial,
    /// Gets the same picture as the node before it; the changes of all of them add up.
    Parallel,
    /// Gets the same picture as the node before it and lies on top of its result.
    Layer,
}

impl Join {
    pub const ALL: [Join; 3] = [Join::Serial, Join::Parallel, Join::Layer];
    pub fn label(self) -> &'static str {
        match self {
            Join::Serial => "Serial",
            Join::Parallel => "Parallel",
            Join::Layer => "Layer",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WindowShape {
    Ellipse,
    Rectangle,
    Gradient,
    Path,
}

impl WindowShape {
    pub const ALL: [WindowShape; 4] =
        [WindowShape::Ellipse, WindowShape::Rectangle, WindowShape::Gradient, WindowShape::Path];
    pub fn label(self) -> &'static str {
        match self {
            WindowShape::Ellipse => "Circle",
            WindowShape::Rectangle => "Linear",
            WindowShape::Gradient => "Gradient",
            WindowShape::Path => "Curve",
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Combine {
    #[default]
    Add,
    Subtract,
    Intersect,
}

/// Values of a window, in the order of [`Window::values`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum WindowValue {
    /// Centre, as a fraction of the picture from its top left.
    X,
    Y,
    /// Full size, in picture heights.
    Width,
    Height,
    Angle,
    /// Width of the soft edge, in picture heights.
    Softness,
    Opacity,
    /// Corners of a rectangle, 0 to 1.
    Round,
}

impl WindowValue {
    pub const ALL: [(WindowValue, &'static str, f64, f64, f64); 8] = [
        (WindowValue::X, "X", -1.0, 2.0, 0.5),
        (WindowValue::Y, "Y", -1.0, 2.0, 0.5),
        (WindowValue::Width, "Width", 0.0, 6.0, 0.6),
        (WindowValue::Height, "Height", 0.0, 6.0, 0.6),
        (WindowValue::Angle, "Angle", -360.0, 360.0, 0.0),
        (WindowValue::Softness, "Softness", 0.0, 2.0, 0.08),
        (WindowValue::Opacity, "Opacity", 0.0, 1.0, 1.0),
        (WindowValue::Round, "Roundness", 0.0, 1.0, 0.0),
    ];
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Window {
    pub id: Id,
    pub shape: WindowShape,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub invert: bool,
    #[serde(default)]
    pub combine: Combine,
    pub values: Vec<Anim>,
    /// Outline of a `Path` window, around the centre.
    #[serde(default, skip_serializing_if = "is_default")]
    pub path: AnimPath,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<Arc<Motion>>,
}

impl Window {
    pub fn new(id: Id, shape: WindowShape) -> Self {
        let mut w = Self {
            id,
            shape,
            enabled: true,
            invert: false,
            combine: Combine::Add,
            values: WindowValue::ALL.iter().map(|v| Anim::new(v.4)).collect(),
            path: AnimPath::default(),
            track: None,
        };
        if shape == WindowShape::Path {
            // A starting form to pull at.
            let (r, k) = (0.28, 0.155);
            let p = |x: f32, y: f32, dx: f32, dy: f32| PathPoint { x, y, before: (-dx, -dy), after: (dx, dy) };
            w.path.points = vec![p(0.0, -r, k, 0.0), p(r, 0.0, 0.0, k), p(0.0, r, -k, 0.0), p(-r, 0.0, 0.0, -k)];
            w.values[WindowValue::Width as usize].base = 1.0;
            w.values[WindowValue::Height as usize].base = 1.0;
        }
        w
    }

    pub fn at(&self, v: WindowValue, frame: i64) -> f64 {
        self.values.get(v as usize).map_or(WindowValue::ALL[v as usize].4, |a| a.at(frame))
    }

    pub fn repair(&mut self) {
        self.values.truncate(WindowValue::ALL.len());
        while self.values.len() < WindowValue::ALL.len() {
            self.values.push(Anim::new(WindowValue::ALL[self.values.len()].4));
        }
    }

    fn shift(&mut self, by: i64) {
        self.values.iter_mut().for_each(|a| a.shift(by));
        self.path.shift(by);
        if let Some(t) = &mut self.track {
            Arc::make_mut(t).first += by;
        }
    }
}

/// Selects a colour range. Hue is in turns, the rest runs from 0 to 1.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Qualifier {
    pub enabled: bool,
    pub hue: f32,
    pub hue_width: f32,
    pub hue_soft: f32,
    pub sat_low: f32,
    pub sat_high: f32,
    pub sat_soft: f32,
    pub lum_low: f32,
    pub lum_high: f32,
    pub lum_soft: f32,
    pub clean_black: f32,
    pub clean_white: f32,
    /// Pixels of a 1080-line picture.
    pub blur: f32,
    pub invert: bool,
}

impl Default for Qualifier {
    fn default() -> Self {
        Self {
            enabled: true,
            hue: 0.06,
            hue_width: 1.0,
            hue_soft: 0.03,
            sat_low: 0.0,
            sat_high: 1.0,
            sat_soft: 0.05,
            lum_low: 0.0,
            lum_high: 1.0,
            lum_soft: 0.05,
            clean_black: 0.0,
            clean_white: 0.0,
            blur: 0.0,
            invert: false,
        }
    }
}

impl Qualifier {
    /// A range around one colour, as the eyedropper sets it.
    pub fn around(hue: f32, sat: f32, lum: f32) -> Self {
        Self {
            hue,
            hue_width: 0.08,
            hue_soft: 0.04,
            sat_low: (sat - 0.25).max(0.0),
            sat_high: (sat + 0.25).min(1.0),
            sat_soft: 0.1,
            lum_low: (lum - 0.3).max(0.0),
            lum_high: (lum + 0.3).min(1.0),
            lum_soft: 0.1,
            ..Self::default()
        }
    }

    /// How much a colour belongs to the range.
    pub fn key(&self, hue: f32, sat: f32, lum: f32) -> f32 {
        let edge = |d: f32, soft: f32| if d <= 0.0 { 1.0 } else if d >= soft { 0.0 } else { 1.0 - d / soft };
        let band = |v: f32, lo: f32, hi: f32, soft: f32| edge((lo - v).max(v - hi), soft.max(1e-4));
        let h = if self.hue_width >= 1.0 {
            1.0
        } else {
            let d = ((hue - self.hue + 1.5).rem_euclid(1.0) - 0.5).abs() - self.hue_width / 2.0;
            // A grey has no hue; what is nearly grey counts only as far as it has colour.
            edge(d, self.hue_soft.max(1e-4)) * (sat / 0.04).min(1.0)
        };
        let k = h
            * band(sat, self.sat_low, self.sat_high, self.sat_soft)
            * band(lum, self.lum_low, self.lum_high, self.lum_soft);
        ((k - self.clean_black) / (1.0 - self.clean_black - self.clean_white).max(1e-3)).clamp(0.0, 1.0)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lut {
    pub path: PathBuf,
    pub mix: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(usize)]
pub enum HueCurve {
    HueVsHue,
    HueVsSat,
    HueVsLum,
    LumVsSat,
    SatVsSat,
}

impl HueCurve {
    pub const ALL: [HueCurve; 5] =
        [HueCurve::HueVsHue, HueCurve::HueVsSat, HueCurve::HueVsLum, HueCurve::LumVsSat, HueCurve::SatVsSat];
    pub fn label(self) -> &'static str {
        match self {
            HueCurve::HueVsHue => "Hue vs Hue",
            HueCurve::HueVsSat => "Hue vs Sat",
            HueCurve::HueVsLum => "Hue vs Lum",
            HueCurve::LumVsSat => "Lum vs Sat",
            HueCurve::SatVsSat => "Sat vs Sat",
        }
    }
    pub fn is_round(self) -> bool {
        matches!(self, HueCurve::HueVsHue | HueCurve::HueVsSat | HueCurve::HueVsLum)
    }
}

pub type HueCurves = [Curve; 5];

fn flat_curves() -> HueCurves {
    std::array::from_fn(|_| Curve::flat())
}
fn all_flat(c: &HueCurves) -> bool {
    c.iter().all(Curve::is_flat)
}
fn no_curves(c: &Curves) -> bool {
    c.iter().all(Curve::is_identity)
}

/// Shows a node's selection in the viewer instead of its work. Never saved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Show {
    /// The selected part in colour, the rest grey.
    Selection,
    /// The key as a black and white picture.
    Key,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GradeNode {
    pub id: Id,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub label: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub join: Join,
    /// Of a `Layer` node.
    #[serde(default)]
    pub blend: BlendMode,
    #[serde(default)]
    pub params: Params,
    #[serde(default, skip_serializing_if = "no_curves")]
    pub curves: Curves,
    #[serde(default = "flat_curves", skip_serializing_if = "all_flat")]
    pub hue: HueCurves,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qualifier: Option<Qualifier>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub windows: Vec<Window>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lut: Option<Lut>,
    /// The node works on what its key leaves out.
    #[serde(default, skip_serializing_if = "is_default")]
    pub outside: bool,
    #[serde(skip)]
    pub show: Option<Show>,
}

impl GradeNode {
    pub fn new(id: Id) -> Self {
        Self {
            id,
            label: String::new(),
            enabled: true,
            join: Join::Serial,
            blend: BlendMode::Normal,
            params: Params::default(),
            curves: Default::default(),
            hue: flat_curves(),
            qualifier: None,
            windows: Vec::new(),
            lut: None,
            outside: false,
            show: None,
        }
    }

    /// Whether the node leaves every picture as it is. A `Layer` node with a blend mode does
    /// something even without any change of its own.
    pub fn is_neutral(&self) -> bool {
        !self.params.iter().any(|(p, _)| p != ParamId::KeyGain)
            && no_curves(&self.curves)
            && all_flat(&self.hue)
            && self.lut.as_ref().is_none_or(|l| l.mix <= 0.0)
            && (self.join != Join::Layer || self.blend == BlendMode::Normal)
    }

    pub fn has_key(&self) -> bool {
        self.qualifier.as_ref().is_some_and(|q| q.enabled) || self.windows.iter().any(|w| w.enabled)
    }

    pub fn is_animated(&self) -> bool {
        self.params.iter().any(|(_, a)| a.is_animated())
            || self.windows.iter().any(|w| w.values.iter().any(Anim::is_animated) || !w.path.keys.is_empty())
    }

    pub fn new_window(&mut self, shape: WindowShape) -> usize {
        let id = self.windows.iter().map(|w| w.id).max().unwrap_or(0) + 1;
        self.windows.push(Window::new(id, shape));
        self.windows.len() - 1
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Grade {
    pub nodes: Vec<GradeNode>,
}

impl Grade {
    /// Whether nothing is changed.
    pub fn is_neutral(&self) -> bool {
        self.nodes.iter().all(|n| n.show.is_none() && (!n.enabled || n.is_neutral()))
    }

    fn new_id(&self) -> Id {
        self.nodes.iter().map(|n| n.id).max().unwrap_or(0) + 1
    }

    /// The node at an index; an empty grade gets its first node.
    pub fn node_mut(&mut self, i: usize) -> &mut GradeNode {
        if self.nodes.is_empty() {
            self.nodes.push(GradeNode::new(1));
        }
        let last = self.nodes.len() - 1;
        &mut self.nodes[i.min(last)]
    }

    /// Adds a node after another one and returns its index.
    pub fn add(&mut self, after: usize, join: Join) -> usize {
        self.node_mut(0);
        let mut node = GradeNode::new(self.new_id());
        node.join = join;
        let mut i = after.min(self.nodes.len() - 1) + 1;
        if join == Join::Serial {
            // Behind the whole group the node is in.
            while self.nodes.get(i).is_some_and(|n| n.join != Join::Serial) {
                i += 1;
            }
        }
        self.nodes.insert(i, node);
        i
    }

    pub fn duplicate(&mut self, i: usize) -> Option<usize> {
        let mut n = self.nodes.get(i)?.clone();
        n.id = self.new_id();
        n.join = Join::Serial;
        let at = self.add(i, Join::Serial);
        self.nodes[at] = n;
        Some(at)
    }

    pub fn remove(&mut self, i: usize) {
        if i < self.nodes.len() {
            self.nodes.remove(i);
        }
        // What stood beside the first node now is the first.
        if let Some(n) = self.nodes.first_mut() {
            n.join = Join::Serial;
        }
    }

    pub fn swap(&mut self, a: usize, b: usize) {
        if a < self.nodes.len() && b < self.nodes.len() {
            self.nodes.swap(a, b);
            self.nodes[0].join = Join::Serial;
        }
    }

    /// Indices of the nodes that work side by side, group after group.
    pub fn stages(&self) -> Vec<Vec<usize>> {
        let mut out: Vec<Vec<usize>> = Vec::new();
        for (i, n) in self.nodes.iter().enumerate() {
            match out.last_mut() {
                Some(g) if n.join != Join::Serial => g.push(i),
                _ => out.push(vec![i]),
            }
        }
        out
    }

    pub fn shift(&mut self, by: i64) {
        for n in &mut self.nodes {
            n.params.shift_keys(by);
            n.windows.iter_mut().for_each(|w| w.shift(by));
        }
    }

    pub fn is_animated(&self) -> bool {
        self.nodes.iter().any(GradeNode::is_animated)
    }

    pub fn repair(&mut self) {
        let mut seen = std::collections::HashSet::new();
        let mut next = self.new_id();
        for (i, n) in self.nodes.iter_mut().enumerate() {
            if !seen.insert(n.id) {
                n.id = next;
                next += 1;
            }
            if i == 0 {
                n.join = Join::Serial;
            }
            n.windows.iter_mut().for_each(Window::repair);
        }
    }
}

/// A saved look in the gallery.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Still {
    pub id: Id,
    pub name: String,
    pub grade: Grade,
    /// The frame it was taken from: timeline and frame.
    #[serde(default)]
    pub from: (Id, i64),
    /// A small picture: width, then rows of RGB, as text.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub picture: String,
}

impl Still {
    /// Width, height and RGBA of the small picture.
    pub fn small(&self) -> Option<(usize, usize, Vec<u8>)> {
        let d = crate::base64::decode(&self.picture)?;
        let w = *d.first()? as usize;
        let rgb = &d[1..];
        if w == 0 || rgb.len() < w * 3 {
            return None;
        }
        let h = rgb.len() / (w * 3);
        Some((w, h, rgb[..w * h * 3].chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect()))
    }

    /// Makes the small picture from RGBA, at most 160 pixels wide.
    pub fn shrink(w: usize, h: usize, rgba: &[u8]) -> String {
        let k = (w as f32 / 160.0).max(1.0);
        let (nw, nh) = (((w as f32 / k) as usize).max(1), ((h as f32 / k) as usize).max(1));
        let mut d = vec![nw as u8];
        for y in 0..nh {
            for x in 0..nw {
                let i = (((y as f32 + 0.5) * k) as usize).min(h - 1) * w + (((x as f32 + 0.5) * k) as usize).min(w - 1);
                d.extend(&rgba[i * 4..i * 4 + 3]);
            }
        }
        crate::base64::encode(&d)
    }
}

/// Ready-made looks for the gallery.
pub fn looks() -> Vec<(&'static str, Grade)> {
    use ParamId::*;
    let make = |set: &[(ParamId, f64)], curve: &[(f32, f32)]| {
        let mut g = Grade::default();
        let n = g.node_mut(0);
        set.iter().for_each(|(p, v)| n.params.set(*p, 0, *v));
        if !curve.is_empty() {
            n.curves[0] = Curve { points: curve.to_vec() };
        }
        g
    };
    vec![
        ("Warm Film", make(&[(Temperature, 18.0), (Saturation, 0.92), (LiftB, 0.02), (GainR, 1.04), (Highlights, -18.0)], &[(0.0, 0.03), (0.25, 0.22), (0.75, 0.79), (1.0, 0.97)])),
        ("Teal and Orange", make(&[(ShadowB, 0.05), (ShadowG, 0.02), (ShadowR, -0.04), (HighR, 0.05), (HighB, -0.05), (Saturation, 1.15), (Contrast, 1.08)], &[])),
        ("Cool Night", make(&[(Temperature, -34.0), (GammaY, -0.08), (Saturation, 0.8), (Contrast, 1.1), (Tint, -4.0)], &[])),
        ("Bleach Bypass", make(&[(Saturation, 0.42), (Contrast, 1.32), (Highlights, 12.0), (MidDetail, 30.0)], &[])),
        ("Faded", make(&[(Saturation, 0.78), (Contrast, 0.9)], &[(0.0, 0.1), (0.5, 0.52), (1.0, 0.92)])),
        ("Noir", make(&[(Saturation, 0.0), (Contrast, 1.35), (Shadows, -20.0)], &[(0.0, 0.0), (0.3, 0.22), (0.7, 0.78), (1.0, 1.0)])),
        ("Golden Hour", make(&[(Temperature, 30.0), (Tint, 5.0), (Boost, 30.0), (Shadows, 15.0), (GainB, 0.94)], &[])),
        ("Vivid", make(&[(Boost, 60.0), (Contrast, 1.12), (MidDetail, 18.0)], &[])),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nodes_group_by_their_wires() {
        let mut g = Grade::default();
        assert!(g.is_neutral());
        let a = g.add(0, Join::Parallel);
        let b = g.add(a, Join::Layer);
        let c = g.add(0, Join::Serial);
        assert_eq!((a, b, c), (1, 2, 3));
        assert_eq!(g.stages(), [vec![0, 1, 2], vec![3]]);
        g.remove(0);
        assert_eq!(g.stages(), [vec![0, 1], vec![2]]);
        assert_eq!(g.nodes[0].join, Join::Serial);
        g.duplicate(0);
        assert_eq!(g.nodes.len(), 4);
        let ids: std::collections::HashSet<_> = g.nodes.iter().map(|n| n.id).collect();
        assert_eq!(ids.len(), 4);
    }

    #[test]
    fn a_qualifier_picks_its_colour() {
        let q = Qualifier::around(0.98, 0.6, 0.4);
        assert_eq!(q.key(0.98, 0.6, 0.4), 1.0);
        assert_eq!(q.key(0.01, 0.6, 0.4), 1.0, "hue goes round");
        assert_eq!(q.key(0.5, 0.6, 0.4), 0.0);
        assert_eq!(q.key(0.98, 0.0, 0.4), 0.0, "grey has no hue");
        assert_eq!(Qualifier::default().key(0.3, 0.5, 0.5), 1.0);
    }
}
