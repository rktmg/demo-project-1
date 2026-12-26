// SPDX-License-Identifier: GPL-3.0-or-later
//! One name for every keyframable number of a clip, wherever it is kept. The keyframe editor
//! and the parameter rows work through these.

use crate::anim::Anim;
use crate::effects::{Control, EffectParam};
use crate::grade::WindowValue;
use crate::model::{Clip, ClipKind, Id};
use crate::params::ParamId;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Slot {
    Param(ParamId),
    /// Effect and value.
    Effect(usize, usize),
    Generator(usize),
    /// Node and parameter.
    Grade(usize, ParamId),
    /// Node, window and value.
    Window(usize, usize, usize),
    /// Node of the clip's graph, and value.
    Comp(Id, usize),
    AudioFx(usize, usize),
}

/// Range, default and the step of a dragged pixel.
#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    pub min: f64,
    pub max: f64,
    pub default: f64,
    pub step: f64,
    pub unit: &'static str,
}

impl EffectParam {
    pub fn bounds(&self) -> Bounds {
        let wide = self.max - self.min;
        let step = match self.control {
            Control::Point => 0.002,
            Control::Part => 0.002,
            Control::Color => 0.004,
            Control::Angle => 0.5,
            _ => (wide / 400.0).min(wide.max(1.0) / 100.0).clamp(0.0005, 2.0),
        };
        Bounds { min: self.min, max: self.max, default: self.default, step, unit: if self.control == Control::Angle { "°" } else { "" } }
    }
}

impl Slot {
    pub fn get(self, c: &Clip) -> Option<Anim> {
        match self {
            Slot::Param(p) => Some(c.params.get(p)),
            Slot::Effect(i, k) => c.effects.get(i)?.values.get(k).cloned(),
            Slot::Generator(k) => match &c.kind {
                ClipKind::Generator(g) => g.values.get(k).cloned(),
                _ => None,
            },
            Slot::Grade(n, p) => match c.grade.nodes.get(n) {
                Some(n) => Some(n.params.get(p)),
                None => Some(Anim::new(p.info().default)),
            },
            Slot::Window(n, w, k) => c.grade.nodes.get(n)?.windows.get(w)?.values.get(k).cloned(),
            Slot::Comp(n, k) => c.comp.as_ref()?.node(n)?.values.get(k).cloned(),
            Slot::AudioFx(i, k) => c.audio_fx.get(i)?.values.get(k).cloned(),
        }
    }

    pub fn modify(self, c: &mut Clip, f: impl FnOnce(&mut Anim)) {
        let at = match self {
            Slot::Param(p) => return c.params.modify(p, f),
            Slot::Grade(n, p) => return c.grade.node_mut(n).params.modify(p, f),
            Slot::Effect(i, k) => c.effects.get_mut(i).and_then(|e| e.values.get_mut(k)),
            Slot::Generator(k) => match &mut c.kind {
                ClipKind::Generator(g) => g.values.get_mut(k),
                _ => None,
            },
            Slot::Window(n, w, k) => {
                c.grade.nodes.get_mut(n).and_then(|n| n.windows.get_mut(w)).and_then(|w| w.values.get_mut(k))
            }
            Slot::Comp(n, k) => {
                c.comp.as_mut().and_then(|g| Arc::make_mut(g).node_mut(n)).and_then(|n| n.values.get_mut(k))
            }
            Slot::AudioFx(i, k) => c.audio_fx.get_mut(i).and_then(|e| e.values.get_mut(k)),
        };
        if let Some(a) = at {
            f(a);
        }
    }

    pub fn bounds(self, c: &Clip) -> Option<Bounds> {
        let param = |p: ParamId| {
            let i = p.info();
            Bounds { min: i.min, max: i.max, default: i.default, step: i.step, unit: i.unit }
        };
        Some(match self {
            Slot::Param(p) | Slot::Grade(_, p) => param(p),
            Slot::Effect(i, k) => c.effects.get(i)?.kind.params().get(k)?.bounds(),
            Slot::Generator(k) => match &c.kind {
                ClipKind::Generator(g) => g.kind.params().get(k)?.bounds(),
                _ => return None,
            },
            Slot::Window(_, _, k) => {
                let v = WindowValue::ALL.get(k)?;
                let step = if v.0 == WindowValue::Angle { 0.5 } else { 0.002 };
                Bounds { min: v.2, max: v.3, default: v.4, step, unit: if v.0 == WindowValue::Angle { "°" } else { "" } }
            }
            Slot::Comp(n, k) => c.comp.as_ref()?.node(n)?.kind.params().get(k)?.bounds(),
            Slot::AudioFx(i, k) => c.audio_fx.get(i)?.kind.params().get(k)?.bounds(),
        })
    }

    /// Where it belongs, and its own name.
    pub fn label(self, c: &Clip) -> (String, String) {
        let list = |p: &[EffectParam], k: usize| {
            // A part of a colour or point says of what.
            let own = p.get(k).map_or("", |p| p.label);
            let mut at = k;
            while at > 0 && p.get(at).is_some_and(|p| p.control == Control::Part) {
                at -= 1;
            }
            if at == k { own.to_string() } else { format!("{} {own}", p[at].label) }
        };
        let group = |p: ParamId| format!("{:?}", p.info().group);
        match self {
            Slot::Param(p) => (group(p), p.info().label.into()),
            Slot::Effect(i, k) => {
                c.effects.get(i).map_or_else(Default::default, |e| (e.kind.label().into(), list(e.kind.params(), k)))
            }
            Slot::Generator(k) => match &c.kind {
                ClipKind::Generator(g) => (g.kind.label().into(), list(g.kind.params(), k)),
                _ => Default::default(),
            },
            Slot::Grade(n, p) => (format!("Node {}", n + 1), p.info().label.into()),
            Slot::Window(n, w, k) => {
                (format!("Node {}, Window {}", n + 1, w + 1), WindowValue::ALL.get(k).map_or("", |v| v.1).into())
            }
            Slot::Comp(n, k) => match c.comp.as_ref().and_then(|g| g.node(n)) {
                Some(n) => (n.name.clone(), list(n.kind.params(), k)),
                None => Default::default(),
            },
            Slot::AudioFx(i, k) => {
                c.audio_fx.get(i).map_or_else(Default::default, |e| (e.kind.label().into(), list(e.kind.params(), k)))
            }
        }
    }
}

impl Clip {
    /// Everything of the clip that has keyframes.
    pub fn animated(&self) -> Vec<Slot> {
        let mut out: Vec<Slot> = self.params.iter().filter(|p| p.1.is_animated()).map(|p| Slot::Param(p.0)).collect();
        let mut all = |values: &[Anim], make: &dyn Fn(usize) -> Slot| {
            out.extend(values.iter().enumerate().filter(|v| v.1.is_animated()).map(|v| make(v.0)));
        };
        if let ClipKind::Generator(g) = &self.kind {
            all(&g.values, &Slot::Generator);
        }
        for (i, e) in self.effects.iter().enumerate() {
            all(&e.values, &|k| Slot::Effect(i, k));
        }
        for (i, e) in self.audio_fx.iter().enumerate() {
            all(&e.values, &|k| Slot::AudioFx(i, k));
        }
        for (i, n) in self.grade.nodes.iter().enumerate() {
            for (w, x) in n.windows.iter().enumerate() {
                all(&x.values, &|k| Slot::Window(i, w, k));
            }
        }
        for n in self.comp.iter().flat_map(|c| &c.nodes) {
            all(&n.values, &|k| Slot::Comp(n.id, k));
        }
        for (i, n) in self.grade.nodes.iter().enumerate() {
            out.extend(n.params.iter().filter(|p| p.1.is_animated()).map(|p| Slot::Grade(i, p.0)));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::comp::{Comp, NodeKind};
    use crate::effects::{Effect, EffectKind, Generator, GeneratorKind};
    use crate::grade::WindowShape;

    #[test]
    fn every_place_can_be_read_changed_and_named() {
        let mut c = Clip::new(ClipKind::Generator(Generator::new(GeneratorKind::Grid)), "x", 0, 10);
        c.effects.push(Effect::new(EffectKind::Glow));
        c.grade.node_mut(0).new_window(WindowShape::Ellipse);
        let mut g = Comp::for_clip(true);
        let t = g.add(NodeKind::Transform, 0.0, 0.0);
        c.comp = Some(Arc::new(g));
        assert!(c.animated().is_empty());
        let all = [
            Slot::Param(ParamId::ZoomX),
            Slot::Generator(3),
            Slot::Effect(0, 1),
            Slot::Window(0, 0, 2),
            Slot::Comp(t, 1),
            Slot::Grade(0, ParamId::GainY),
        ];
        for s in all {
            s.modify(&mut c, |a| a.set_key(3, 0.25));
            assert_eq!(s.get(&c).unwrap().at(3), 0.25, "{s:?}");
            assert!(s.bounds(&c).is_some() && !s.label(&c).1.is_empty(), "{s:?}");
        }
        assert_eq!(c.animated().len(), all.len());
        assert_eq!(Slot::Generator(3).label(&c), ("Grid".to_string(), "Lines G".to_string()));
        assert_eq!(Slot::Effect(7, 0).get(&c), None);
    }
}
