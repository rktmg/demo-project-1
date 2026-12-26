// SPDX-License-Identifier: GPL-3.0-or-later
use crate::effects;
use crate::grade::Grade;
use crate::image::{draw, draw_layer, Image, Placement};
use crate::text::TextEngine;
use std::borrow::Cow;
use yc_core::eval::{video_layers, Layer, Shot};
use yc_core::{BlendMode, Clip, ClipKind, ParamId, Project, Timeline, TransitionKind};
use yc_media::FramePool;

/// Shown for media that cannot be read.
const OFFLINE: [u8; 4] = [110, 18, 22, 255];

pub struct Renderer {
    frames: FramePool,
    text: Option<TextEngine>,
}

impl Renderer {
    /// `memory` bounds the decoded frames that are kept.
    pub fn new(memory: usize) -> Self {
        Self { frames: FramePool::new(6, memory), text: None }
    }

    pub fn forget_media(&mut self) {
        self.frames.forget_all();
    }

    /// The timeline's picture at a frame, on black.
    pub fn render(&mut self, p: &Project, t: &Timeline, frame: i64, w: usize, h: usize) -> Image {
        let mut canvas = Image::new(w, h, [0, 0, 0, 255]);
        for layer in video_layers(t, frame) {
            match layer {
                Layer::Clip(s) => {
                    let level = s.clip.fade_at(s.local as f64 + 0.5) as f32;
                    self.shot(p, t, &s, level, s.clip.blend, &mut canvas);
                }
                Layer::Transition { kind, progress, from, to } => {
                    let mut side = |s: &Option<Shot>| {
                        let mut layer = Image::new(w, h, [0; 4]);
                        if let Some(s) = s {
                            self.shot(p, t, s, 1.0, BlendMode::Normal, &mut layer);
                        }
                        layer
                    };
                    let (a, b) = (side(&from), side(&to));
                    let mode = to.or(from).map_or(BlendMode::Normal, |s| s.clip.blend);
                    draw_layer(&mut canvas, &mix(kind, progress as f32, &a, &b), mode);
                }
            }
        }
        canvas
    }

    fn shot(&mut self, p: &Project, t: &Timeline, s: &Shot, level: f32, mode: BlendMode, dst: &mut Image) {
        let (clip, local) = (&*s.clip, s.local);
        let v = |id| clip.params.at(id, local);
        let opacity = level * v(ParamId::Opacity) as f32 / 100.0;
        if opacity <= 0.0 {
            return;
        }
        if clip.kind == ClipKind::Adjustment {
            let mut top = dst.clone();
            finish(&mut top, clip, local);
            let full = canvas_placement(dst.w, dst.h);
            draw(dst, &top, &full, opacity, mode);
            return;
        }
        let scale = dst.w as f64 / t.width as f64;
        let Some((mut img, size)) = self.source(p, t, s, dst.w, dst.h, scale) else { return };
        if needs_finish(clip, local) {
            finish(img.to_mut(), clip, local);
        }
        let place = Placement {
            size,
            centre: (
                dst.w as f64 / 2.0 + v(ParamId::PosX) * scale,
                dst.h as f64 / 2.0 + v(ParamId::PosY) * scale,
            ),
            zoom: (v(ParamId::ZoomX), v(ParamId::ZoomY)),
            degrees: v(ParamId::Rotation),
            anchor: (v(ParamId::AnchorX) * scale, v(ParamId::AnchorY) * scale),
            crop: [ParamId::CropL, ParamId::CropR, ParamId::CropT, ParamId::CropB].map(|c| v(c) / 100.0),
            flip: (clip.flip_h, clip.flip_v),
        };
        draw(dst, &img, &place, opacity, mode);
    }

    /// The clip's own picture and the size it has on the canvas before its transform.
    fn source(
        &mut self,
        p: &Project,
        t: &Timeline,
        s: &Shot,
        w: usize,
        h: usize,
        scale: f64,
    ) -> Option<(Cow<'static, Image>, (f64, f64))> {
        let full = (w as f64, h as f64);
        let flat = |c: [u8; 4]| {
            // A plain colour needs no pixels unless an effect draws on it.
            let size = if s.clip.effects.is_empty() { (2, 2) } else { (w, h) };
            Some((Cow::Owned(Image::new(size.0, size.1, c)), full))
        };
        match &s.clip.kind {
            ClipKind::Adjustment => None,
            ClipKind::Solid(c) => flat([c[0], c[1], c[2], 255]),
            ClipKind::Title(title) => {
                let img = self.text.get_or_insert_default().title(title, w, h, scale as f32);
                Some((Cow::Owned((*img).clone()), full))
            }
            ClipKind::Media { media } => {
                let Some(item) = p.media_item(*media) else { return flat(OFFLINE) };
                let (iw, ih) = (item.width.max(1) as f64, item.height.max(1) as f64);
                let fit = (full.0 / iw).min(full.1 / ih);
                let size = (iw * fit, ih * fit);
                // Decode at the size it is shown, in steps of two so a zoom keeps its decoder.
                let zoom = [ParamId::ZoomX, ParamId::ZoomY]
                    .iter()
                    .flat_map(|z| {
                        let a = s.clip.params.get(*z);
                        a.keys.iter().map(|k| k.value).chain([a.base]).collect::<Vec<_>>()
                    })
                    .fold(0.0, f64::max);
                let step = zoom.max(0.125).log2().ceil().exp2();
                let k = (fit * step).min(1.0);
                let (dw, dh) = ((iw * k).round() as usize, (ih * k).round() as usize);
                let us = s.clip.source_us(s.local, t.fps);
                match self.frames.get(item, us, dw, dh) {
                    Some(f) => {
                        Some((Cow::Owned(Image { w: f.w, h: f.h, data: f.data.clone() }), size))
                    }
                    None => Some((Cow::Owned(Image::new(2, 2, OFFLINE)), size)),
                }
            }
        }
    }
}

fn canvas_placement(w: usize, h: usize) -> Placement {
    Placement {
        size: (w as f64, h as f64),
        centre: (w as f64 / 2.0, h as f64 / 2.0),
        zoom: (1.0, 1.0),
        degrees: 0.0,
        anchor: (0.0, 0.0),
        crop: [0.0; 4],
        flip: (false, false),
    }
}

fn needs_finish(clip: &Clip, local: i64) -> bool {
    clip.effects.iter().any(|e| e.enabled) || Grade::of(clip, local).is_some()
}

/// Effects in their order, then the grade.
fn finish(img: &mut Image, clip: &Clip, local: i64) {
    for e in clip.effects.iter().filter(|e| e.enabled) {
        effects::apply(img, e, local);
    }
    if let Some(g) = Grade::of(clip, local) {
        g.apply(img);
    }
}

/// Combines the two sides of a transition; both and the result are premultiplied.
fn mix(kind: TransitionKind, t: f32, a: &Image, b: &Image) -> Image {
    use TransitionKind::*;
    let (w, h) = (a.w, a.h);
    let mut out = a.clone();
    let lerp = |a: u8, b: u8, t: f32| (a as f32 + (b as f32 - a as f32) * t + 0.5) as u8;
    let blend = |p: &mut [u8], q: &[u8], t: f32| (0..4).for_each(|c| p[c] = lerp(p[c], q[c], t));
    match kind {
        CrossDissolve | CrossFade => {
            out.map(|x, y, p| blend(p, &b.data[(y * w + x) * 4..], t));
        }
        DipToBlack | DipToWhite => {
            let v = if kind == DipToWhite { 255 } else { 0 };
            out.map(|x, y, p| {
                if t >= 0.5 {
                    let i = (y * w + x) * 4;
                    p.copy_from_slice(&b.data[i..i + 4]);
                }
                blend(p, &[v, v, v, 255], 1.0 - (2.0 * t - 1.0).abs());
            });
        }
        WipeLeft | WipeRight | WipeDown => {
            // A soft edge of 2 % of the way.
            const EDGE: f32 = 0.02;
            let at = t * (1.0 + EDGE);
            out.map(|x, y, p| {
                let pos = match kind {
                    WipeLeft => 1.0 - (x as f32 + 0.5) / w as f32,
                    WipeRight => (x as f32 + 0.5) / w as f32,
                    _ => (y as f32 + 0.5) / h as f32,
                };
                let k = ((at - pos) / EDGE).clamp(0.0, 1.0);
                if k > 0.0 {
                    blend(p, &b.data[(y * w + x) * 4..], k);
                }
            });
        }
        Slide | Push => {
            // The incoming picture comes from the right, slowing down.
            let eased = t * t * (3.0 - 2.0 * t);
            let shift = ((1.0 - eased) * w as f32).round() as usize;
            out.map(|x, y, p| {
                if x >= shift {
                    let q = &b.data[(y * w + x - shift) * 4..];
                    if kind == Slide {
                        let k = (255 - q[3]) as u32;
                        (0..4).for_each(|c| p[c] = (q[c] as u32 + (p[c] as u32 * k + 127) / 255) as u8);
                    } else {
                        p.copy_from_slice(&q[..4]);
                    }
                } else if kind == Push {
                    let i = (y * w + x + w - shift) * 4;
                    p.copy_from_slice(&a.data[i..i + 4]);
                }
            });
        }
    }
    out
}
