// SPDX-License-Identifier: GPL-3.0-or-later
//! The operations every picture is made of. Each runs on the graphics card when there is one
//! and it knows how, else on the processor; pictures move between the two when they have to.

use crate::effects::{self, Moment};
use crate::grade::{self, Program};
use crate::image::*;
use crate::transitions;
use std::sync::Arc;
use yc_core::{BlendMode, Effect, TransitionKind};
use yc_media::Frame;

#[derive(Clone)]
pub enum Pic {
    Cpu(Arc<Image>),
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
        }
    }
}

/// Takes the picture out, copying it only when someone else still needs it.
fn own(i: Arc<Image>) -> Image {
    Arc::try_unwrap(i).unwrap_or_else(|i| (*i).clone())
}

#[derive(Default)]
pub struct Engine {}

impl Engine {
    pub fn cpu(&self, p: &Pic) -> Arc<Image> {
        match p {
            Pic::Cpu(i) => i.clone(),
        }
    }

    fn take(&self, p: Pic) -> Image {
        match p {
            Pic::Cpu(i) => own(i),
        }
    }

    pub fn solid(&self, w: usize, h: usize, c: Px) -> Pic {
        Image::new(w, h, c).into()
    }

    pub fn frame(&self, f: &Frame) -> Pic {
        Image::from_frame(f).into()
    }

    pub fn draw(&self, dst: Pic, src: &Pic, place: &Placement, opacity: f32, mode: BlendMode) -> Pic {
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
        let (mut a, b) = (self.take(a), self.cpu(b));
        let w = a.w;
        a.map(|x, y, p| mix_px(p, b.px[y * w + x], t));
        a.into()
    }

    pub fn blur(&self, p: Pic, sx: f64, sy: f64) -> Pic {
        if sx < 0.05 && sy < 0.05 {
            return p;
        }
        let mut i = self.take(p);
        blur_xy(&mut i, sx, sy);
        i.into()
    }

    pub fn effect(&self, p: Pic, e: &Effect, m: &mut Moment) -> Pic {
        effects::apply(&self.cpu(&p), e, m).into()
    }

    pub fn grade(&self, p: Pic, g: &Program) -> Pic {
        let mut i = self.take(p);
        grade::apply(&mut i, g);
        i.into()
    }

    /// A camera's colours to Rec.709.
    pub fn colour_space(&self, p: Pic, space: usize, tone: usize) -> Pic {
        let t = effects::SpaceTable::new(space, tone, 0.0);
        let mut i = self.take(p);
        i.map_color(|c| t.apply(c));
        i.into()
    }

    pub fn transition(&self, kind: TransitionKind, t: f32, a: Pic, b: Pic) -> Pic {
        let r = transitions::blur_of(kind, t, a.size().1);
        let (a, b) = (self.blur(a, r, r), self.blur(b, r, r));
        transitions::mix(kind, t, &self.cpu(&a), &self.cpu(&b)).into()
    }

    /// Darkens everything outside an aspect.
    pub fn blanking(&self, p: Pic, aspect: f32) -> Pic {
        let mut i = self.take(p);
        let (w, h) = (i.w as f32, i.h as f32);
        let (bx, by) = effects::bars(w, h, aspect);
        i.map(|x, y, p| {
            let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
            let k = ((x - bx).min(w - bx - x) + 0.5).clamp(0.0, 1.0) * ((y - by).min(h - by - y) + 0.5).clamp(0.0, 1.0);
            [p[0] * k, p[1] * k, p[2] * k, p[3].max(1.0 - k)]
        });
        i.into()
    }

    /// 8 bits for the screen.
    pub fn picture(&self, p: &Pic) -> Picture {
        self.cpu(p).to_picture()
    }

    pub fn name(&self) -> &str {
        "Processor"
    }
}
