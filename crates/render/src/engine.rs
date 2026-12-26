// SPDX-License-Identifier: GPL-3.0-or-later
//! The operations every picture is made of. Each runs on the graphics card when there is one
//! and it knows how, else on the processor; pictures move between the two when they have to.

use crate::effects::{self, Moment};
use crate::gpu::{Depth, Gpu, Reading, Tex};
use crate::grade::{self, Program};
use crate::image::*;
use crate::transitions;
use std::sync::Arc;
use yc_core::{BlendMode, Effect, EffectKind, Generator, TransitionKind};
use yc_media::Frame;

#[derive(Clone)]
pub enum Pic {
    Cpu(Arc<Image>),
    Gpu(Tex),
}

impl From<Image> for Pic {
    fn from(i: Image) -> Self {
        Pic::Cpu(Arc::new(i))
    }
}

impl Pic {
    pub fn size(&self) -> (usize, usize) {
        match self {
            Pic::Cpu(i) => (i.w, i.h),
            Pic::Gpu(t) => t.size(),
        }
    }
}

/// Takes the picture out, copying it only when someone else still needs it.
fn own(i: Arc<Image>) -> Image {
    Arc::try_unwrap(i).unwrap_or_else(|i| (*i).clone())
}

/// What a finished picture is wanted as.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    /// RGBA with 8 bits on black.
    Eight,
    /// RGBA with 16 bits, little endian, on black.
    Sixteen,
    /// The same with straight colour and alpha.
    SixteenAlpha,
}

/// A finished picture that may still be on its way from the graphics card.
pub enum Pending {
    Ready(Vec<u8>),
    Reading(Reading, usize),
}

/// Makes pictures on the graphics card or, without one, on the processor.
#[derive(Default)]
pub struct Engine {
    gpu: Option<Gpu>,
}

impl Engine {
    /// Works on the processor alone.
    pub fn processor() -> Self {
        Self::default()
    }

    /// Uses the graphics card when there is a good one. `precise` takes 32 bits per channel
    /// there. Set `YAMAARCUT_GPU` to `off` to do without, or to `any` to accept software ones.
    pub fn best(precise: bool) -> Self {
        let wish = std::env::var("YAMAARCUT_GPU").unwrap_or_default();
        if wish == "off" {
            return Self::processor();
        }
        Self { gpu: Gpu::new(wish == "any", precise).ok() }
    }

    #[cfg(test)]
    pub fn with(gpu: Gpu) -> Self {
        Self { gpu: Some(gpu) }
    }

    /// The card, unless it failed or a picture is too large for it.
    fn card(&self, w: usize, h: usize) -> Option<&Gpu> {
        self.gpu.as_ref().filter(|g| g.works() && g.fits(w, h))
    }

    pub fn name(&self) -> &str {
        self.gpu.as_ref().filter(|g| g.works()).map_or("Processor", |g| g.name())
    }

    pub fn is_accelerated(&self) -> bool {
        self.gpu.as_ref().is_some_and(|g| g.works())
    }

    pub fn cpu(&self, p: &Pic) -> Arc<Image> {
        match p {
            Pic::Cpu(i) => i.clone(),
            Pic::Gpu(t) => {
                let (w, h) = t.size();
                let got = self.gpu.as_ref().and_then(|g| g.download(t));
                Arc::new(got.unwrap_or_else(|| Image::new(w, h, [0.0, 0.0, 0.0, 1.0])))
            }
        }
    }

    fn take(&self, p: Pic) -> Image {
        match p {
            Pic::Cpu(i) => own(i),
            p => own(self.cpu(&p)),
        }
    }

    fn up(g: &Gpu, p: &Pic) -> Tex {
        match p {
            Pic::Gpu(t) => t.clone(),
            Pic::Cpu(i) => g.upload(i),
        }
    }

    pub fn solid(&self, w: usize, h: usize, c: Px) -> Pic {
        match self.card(w, h) {
            Some(g) => Pic::Gpu(g.solid(w, h, c)),
            None => Image::new(w, h, c).into(),
        }
    }

    pub fn frame(&self, f: &Frame) -> Pic {
        match self.card(f.w, f.h) {
            Some(g) => Pic::Gpu(g.frame(f)),
            None => Image::from_frame(f).into(),
        }
    }

    /// The card, when it can take every one of these pictures.
    fn both(&self, all: &[&Pic]) -> Option<&Gpu> {
        all.iter().all(|p| self.card(p.size().0, p.size().1).is_some()).then_some(self.gpu.as_ref()).flatten()
    }

    pub fn draw(&self, dst: Pic, src: &Pic, place: &Placement, opacity: f32, mode: BlendMode) -> Pic {
        if let Some(g) = self.both(&[&dst, src]) {
            return Pic::Gpu(g.draw(&Self::up(g, &dst), &Self::up(g, src), place, opacity, mode));
        }
        let mut d = self.take(dst);
        draw(&mut d, &self.cpu(src), place, opacity, mode);
        d.into()
    }

    /// A layer of the canvas's size.
    pub fn layer(&self, dst: Pic, src: &Pic, opacity: f32, mode: BlendMode) -> Pic {
        let (w, h) = dst.size();
        self.draw(dst, src, &Placement::full(w, h), opacity, mode)
    }

    /// Between two pictures of the same size, alpha included.
    pub fn lerp(&self, a: Pic, b: &Pic, t: f32) -> Pic {
        if t <= 0.0 {
            return a;
        }
        if let Some(g) = self.both(&[&a, b]) {
            return Pic::Gpu(g.lerp(&Self::up(g, &a), &Self::up(g, b), t));
        }
        let (mut a, b) = (self.take(a), self.cpu(b));
        let w = a.w;
        a.map(|x, y, p| mix_px(p, b.px[y * w + x], t));
        a.into()
    }

    /// `b` where a mask is, `a` elsewhere.
    pub fn through(&self, a: Pic, b: &Pic, mask: &Pic) -> Pic {
        let size = a.size();
        self.node("through", &[&a, b, mask], &[], size, |i| {
            let mut out = (*i[0]).clone();
            let w = out.w;
            out.map(|x, y, p| mix_px(p, i[1].px[y * w + x], i[2].px[y * w + x][3].clamp(0.0, 1.0)));
            out
        })
    }

    /// A step of a node: a kernel on the card, or `cpu`, which does the same.
    pub fn node(&self, name: &'static str, inputs: &[&Pic], params: &[f32], size: (usize, usize), cpu: impl FnOnce(&[Arc<Image>]) -> Image) -> Pic {
        if let Some(g) = self.card(size.0, size.1).filter(|_| inputs.is_empty() || self.both(inputs).is_some()) {
            let t: Vec<Tex> = inputs.iter().map(|p| Self::up(g, p)).collect();
            return Pic::Gpu(g.node(name, &t.iter().collect::<Vec<_>>(), params, size));
        }
        let i: Vec<Arc<Image>> = inputs.iter().map(|p| self.cpu(p)).collect();
        cpu(&i).into()
    }

    pub fn blur(&self, p: Pic, sx: f64, sy: f64) -> Pic {
        if sx < 0.05 && sy < 0.05 {
            return p;
        }
        if let Some(g) = self.both(&[&p]) {
            return Pic::Gpu(g.blur(&Self::up(g, &p), sx, sy));
        }
        let mut i = self.take(p);
        blur_xy(&mut i, sx, sy);
        i.into()
    }

    pub fn effect(&self, p: Pic, e: &Effect, frame: i64, fps: f64, other: &mut dyn FnMut(i64) -> Option<Pic>) -> Pic {
        let Some(g) = self.both(&[&p]) else {
            let mut other = |d: i64| other(d).map(|p| self.take(p));
            return effects::apply(&self.cpu(&p), e, &mut Moment { frame, fps, other: &mut other }).into();
        };
        let t = Self::up(g, &p);
        if let Some(done) = g.effect(&t, e, frame, fps) {
            return Pic::Gpu(done);
        }
        // Effects over time: other frames added up, as `effects::apply` does it.
        let v = |i: usize| e.at(i, frame);
        let mut more = |d: i64| other(d).filter(|o| o.size() == t.size()).map(|o| Self::up(g, &o));
        Pic::Gpu(match e.kind {
            EffectKind::Echo => {
                let (n, apart, decay, how) = (v(0).round() as i64, v(1).round() as i64, v(2) as f32, v(3) as i32);
                let (mut sum, mut total, mut k) = (t.clone(), 1.0, 1.0);
                for i in 1..=n {
                    k *= decay;
                    let Some(o) = more(-i * apart) else { break };
                    total += k;
                    sum = g.add(&sum, &o, 1.0, k, how == 1);
                }
                if how == 0 { g.scale(&sum, 1.0 / total) } else { sum }
            }
            EffectKind::FrameBlend => {
                let (mut sum, mut count) = (t.clone(), 1.0);
                for i in 1..v(0).round() as i64 {
                    let Some(o) = more(-i) else { break };
                    sum = g.add(&sum, &o, 1.0, 1.0, false);
                    count += 1.0;
                }
                g.scale(&sum, 1.0 / count)
            }
            EffectKind::Stutter => {
                let back = frame.rem_euclid((v(0).round() as i64).max(1));
                if back > 0 { more(-back).unwrap_or(t) } else { t }
            }
            _ => t,
        })
    }

    pub fn corner_pin(&self, p: &Pic, q: [(f32, f32); 4]) -> Pic {
        match self.both(&[p]) {
            Some(g) => Pic::Gpu(g.corner_pin(&Self::up(g, p), q)),
            None => effects::corner_pin(&self.cpu(p), q).into(),
        }
    }

    pub fn generate(&self, g: &Generator, w: usize, h: usize, frame: i64, fps: f64) -> Pic {
        match self.card(w, h).and_then(|c| c.generate(g, w, h, frame, fps)) {
            Some(t) => Pic::Gpu(t),
            None => effects::generate(g, w, h, frame, fps).into(),
        }
    }

    pub fn grade(&self, p: Pic, program: &Program) -> Pic {
        if let Some(g) = self.both(&[&p]) {
            return Pic::Gpu(g.grade(&Self::up(g, &p), program));
        }
        let mut i = self.take(p);
        grade::apply(&mut i, program);
        i.into()
    }

    /// A camera's colours to Rec.709.
    pub fn colour_space(&self, p: Pic, space: usize, tone: usize) -> Pic {
        let t = effects::SpaceTable::new(space, tone, 0.0);
        if let Some(g) = self.both(&[&p]) {
            return Pic::Gpu(g.space(&Self::up(g, &p), &t));
        }
        let mut i = self.take(p);
        i.map_color(|c| t.apply(c));
        i.into()
    }

    pub fn transition(&self, kind: TransitionKind, t: f32, a: Pic, b: Pic) -> Pic {
        let r = transitions::blur_of(kind, t, a.size().1);
        let (a, b) = (self.blur(a, r, r), self.blur(b, r, r));
        if let Some(g) = self.both(&[&a, &b]) {
            return Pic::Gpu(g.transition(kind, t, &Self::up(g, &a), &Self::up(g, &b)));
        }
        transitions::mix(kind, t, &self.cpu(&a), &self.cpu(&b)).into()
    }

    /// Darkens everything outside an aspect.
    pub fn blanking(&self, p: Pic, aspect: f32) -> Pic {
        let (w, h) = (p.size().0 as f32, p.size().1 as f32);
        let (bx, by) = effects::bars(w, h, aspect);
        if let Some(g) = self.both(&[&p]) {
            return Pic::Gpu(g.blanking(&Self::up(g, &p), (bx, by)));
        }
        let mut i = self.take(p);
        i.map(|x, y, p| {
            let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
            let k = ((x - bx).min(w - bx - x) + 0.5).clamp(0.0, 1.0) * ((y - by).min(h - by - y) + 0.5).clamp(0.0, 1.0);
            [p[0] * k, p[1] * k, p[2] * k, p[3].max(1.0 - k)]
        });
        i.into()
    }

    /// Starts turning a picture into bytes. With several on their way at a time the graphics
    /// card and the processor work side by side.
    pub fn begin(&self, p: &Pic, what: Output) -> Pending {
        match p {
            Pic::Gpu(t) => {
                let (depth, per) = match what {
                    Output::Eight => (Depth::Eight, 4),
                    Output::Sixteen => (Depth::Sixteen, 8),
                    Output::SixteenAlpha => (Depth::SixteenAlpha, 8),
                };
                let g = self.gpu.as_ref().expect("the picture came from there");
                Pending::Reading(g.read(t, depth), t.size().0 * t.size().1 * per)
            }
            Pic::Cpu(i) => Pending::Ready(match what {
                Output::Eight => i.to_picture().data,
                Output::Sixteen => i.to_bytes16(false),
                Output::SixteenAlpha => i.to_bytes16(true),
            }),
        }
    }

    /// The bytes; zeros when the graphics card failed on the way.
    pub fn end(&self, p: Pending) -> Vec<u8> {
        match p {
            Pending::Ready(v) => v,
            Pending::Reading(r, size) => self.gpu.as_ref().and_then(|g| g.finish(r)).unwrap_or_else(|| vec![0; size]),
        }
    }

    /// 8 bits for the screen.
    pub fn picture(&self, p: &Pic) -> Picture {
        let (w, h) = p.size();
        Picture { w, h, data: self.end(self.begin(p, Output::Eight)) }
    }
}
