// SPDX-License-Identifier: GPL-3.0-or-later
//! Titles. Text is shaped as whole lines, so Devanagari, Arabic and emoji come out right with
//! any font that has them.

use crate::image::*;
use cosmic_text::{Attrs, Buffer, Color, Family, FontSystem, Metrics, Shaping, Style, SwashCache, Weight, Wrap};
use rayon::prelude::*;
use std::sync::Arc;
use yc_core::{Align, BlendMode, Title, TitleMotion};

/// A small picture and the place of its top left corner on the canvas.
#[derive(Clone)]
pub struct Sprite {
    pub img: Arc<Image>,
    pub x: i64,
    pub y: i64,
}

impl Sprite {
    pub fn on_canvas(&self, w: usize, h: usize) -> Image {
        let mut out = Image::new(w, h, [0.0; 4]);
        for y in 0..self.img.h {
            let to = y as i64 + self.y;
            if !(0..h as i64).contains(&to) {
                continue;
            }
            for x in 0..self.img.w {
                let tx = x as i64 + self.x;
                if (0..w as i64).contains(&tx) {
                    out.px[to as usize * w + tx as usize] = self.img.at(x, y);
                }
            }
        }
        out
    }
}

/// One letter, or a cluster that cannot be parted, as drawn.
struct Glyph {
    key: cosmic_text::CacheKey,
    /// The font size is part of the key; growing letters need the glyph again.
    glyph: cosmic_text::LayoutGlyph,
    /// Pen position from the block's top left.
    x: f32,
    y: f32,
    line: usize,
}

struct Layout {
    glyphs: Vec<Glyph>,
    width: f32,
    height: f32,
    lines: usize,
}

/// Moment of a title: local frame and length of its clip. Still titles ignore it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct At {
    pub frame: i64,
    pub length: i64,
}

type Key = (Title, usize, usize, At);

pub struct TextEngine {
    fonts: FontSystem,
    cache: SwashCache,
    done: Vec<(Key, Sprite)>,
    layouts: Vec<((Title, usize, usize), Arc<Layout>)>,
}

impl Default for TextEngine {
    fn default() -> Self {
        let mut fonts = FontSystem::new();
        if fonts.db().is_empty() {
            own_font(fonts.db_mut());
        }
        own_devanagari(fonts.db_mut());
        Self::with(fonts)
    }
}

/// A computer without any font still gets titles: the one of the interface is always here.
fn own_font(db: &mut cosmic_text::fontdb::Database) {
    db.load_font_data(epaint_default_fonts::UBUNTU_LIGHT.to_vec());
    let name = db.faces().next().and_then(|f| f.families.first()).map(|f| f.0.clone());
    if let Some(name) = name {
        db.set_sans_serif_family(name);
    }
}

/// The Devanagari letters that come along, regular and bold: Nepali titles look the same
/// everywhere, also where the system has no font for them.
pub const DEVANAGARI: [&[u8]; 2] =
    [include_bytes!("../fonts/NotoSansDevanagari-Regular.ttf"), include_bytes!("../fonts/NotoSansDevanagari-Bold.ttf")];

fn own_devanagari(db: &mut cosmic_text::fontdb::Database) {
    if !db.faces().any(|f| f.families.iter().any(|n| n.0 == "Noto Sans Devanagari")) {
        DEVANAGARI.iter().for_each(|d| db.load_font_data(d.to_vec()));
    }
}

impl TextEngine {
    fn with(fonts: FontSystem) -> Self {
        Self { fonts, cache: SwashCache::new(), done: Vec::new(), layouts: Vec::new() }
    }
}

/// Exact distance to the nearest point where `inside` holds, for each pixel (Felzenszwalb).
fn distance(w: usize, h: usize, inside: impl Fn(usize) -> bool + Sync) -> Vec<f32> {
    const FAR: f32 = 1e12;
    fn line(f: &[f32], out: &mut [f32]) {
        let n = f.len();
        let (mut v, mut z) = (vec![0usize; n], vec![0.0f32; n + 1]);
        let mut k = 0;
        (z[0], z[1]) = (-FAR, FAR);
        for q in 1..n {
            loop {
                let r = v[k];
                let s = ((f[q] + (q * q) as f32) - (f[r] + (r * r) as f32)) / (2.0 * (q as f32 - r as f32));
                if s <= z[k] && k > 0 {
                    k -= 1;
                    continue;
                }
                k += 1;
                v[k] = q;
                z[k] = s;
                z[k + 1] = FAR;
                break;
            }
        }
        k = 0;
        for (q, o) in out.iter_mut().enumerate() {
            while z[k + 1] < q as f32 {
                k += 1;
            }
            let d = q as f32 - v[k] as f32;
            *o = d * d + f[v[k]];
        }
    }
    let mut cols = vec![0.0f32; w * h];
    cols.par_chunks_mut(h.max(1)).enumerate().for_each(|(x, col)| {
        let f: Vec<f32> = (0..h).map(|y| if inside(y * w + x) { 0.0 } else { FAR }).collect();
        line(&f, col);
    });
    let mut out = vec![0.0f32; w * h];
    out.par_chunks_mut(w.max(1)).enumerate().for_each(|(y, row)| {
        let f: Vec<f32> = (0..w).map(|x| cols[x * h + y]).collect();
        line(&f, row);
        row.iter_mut().for_each(|v| *v = v.min(FAR).sqrt());
    });
    out
}

fn rgba(c: [u8; 4], k: f32) -> Px {
    let a = c[3] as f32 / 255.0 * k;
    [c[0] as f32 / 255.0 * a, c[1] as f32 / 255.0 * a, c[2] as f32 / 255.0 * a, a]
}

/// How a letter stands at a moment of the title's motion.
#[derive(Clone, Copy, PartialEq)]
struct Pose {
    alpha: f32,
    dy: f32,
    zoom: f32,
}

const STILL: Pose = Pose { alpha: 1.0, dy: 0.0, zoom: 1.0 };

fn pose(t: &Title, at: At, index: usize, count: usize, line: usize, lines: usize) -> Pose {
    let n = t.motion_frames.max(1) as f32;
    // 0 to 1 while it comes, and 1 to 0 while it goes.
    let come = (at.frame as f32 + 1.0) / n;
    let go = (at.length - at.frame) as f32 / n;
    let ordered = |p: f32, i: usize, of: usize, overlap: f32| {
        let of = of.max(1) as f32;
        let start = i as f32 / of * (1.0 - overlap);
        ((p - start) / overlap.max(1e-3)).clamp(0.0, 1.0)
    };
    let out = |k: f32| 1.0 - (1.0 - k).powi(3);
    match t.motion {
        TitleMotion::WriteOn => Pose { alpha: if come * count as f32 >= index as f32 + 1.0 || come >= 1.0 { 1.0 } else { 0.0 }, ..STILL },
        TitleMotion::FadeLetters => Pose { alpha: ordered(come, index, count, 0.4).min(ordered(go, 0, 1, 1.0)), ..STILL },
        TitleMotion::Rise => {
            let (a, b) = (out(ordered(come, line, lines, 0.6)), ordered(go, 0, 1, 1.0));
            Pose { alpha: a.min(b), dy: (1.0 - a) * 0.8, zoom: 1.0 }
        }
        TitleMotion::Pop => {
            let k = ordered(come, index, count, 0.45);
            // A little too large before it settles.
            let z = if k >= 1.0 { 1.0 } else { k * (1.0 + 1.3 * (1.0 - k) * k * 2.0) };
            Pose { alpha: (k * 3.0).min(1.0).min(ordered(go, 0, 1, 1.0)), dy: 0.0, zoom: z.max(0.02) }
        }
        _ => STILL,
    }
}

impl TextEngine {
    fn layout(&mut self, t: &Title, w: usize, h: usize, scale: f32) -> Arc<Layout> {
        let still = Title { x: 0.0, y: 0.0, color: [0; 4], ..t.clone() };
        if let Some(l) = self.layouts.iter().find(|l| l.0 .0 == still && (l.0 .1, l.0 .2) == (w, h)) {
            return l.1.clone();
        }
        let size = (t.size * scale).max(1.0);
        let attrs = Attrs::new()
            .weight(if t.bold { Weight::BOLD } else { Weight::NORMAL })
            .style(if t.italic { Style::Italic } else { Style::Normal })
            .letter_spacing(t.tracking / 1000.0)
            .family(if t.font.is_empty() { Family::SansSerif } else { Family::Name(&t.font) });
        let mut buf = Buffer::new(&mut self.fonts, Metrics::new(size, size * t.line_height.clamp(0.3, 5.0)));
        if t.motion == TitleMotion::Crawl {
            buf.set_wrap(Wrap::None);
            buf.set_size(None, None);
        } else {
            buf.set_size(Some(w as f32 * 0.92), None);
        }
        buf.set_text(&t.text, &attrs, Shaping::Advanced, None);
        buf.shape_until_scroll(&mut self.fonts, false);
        // Extent of every line that has something in it.
        let lines: Vec<(f32, f32)> = buf
            .layout_runs()
            .map(|r| {
                let a = r.glyphs.iter().map(|g| g.x).fold(f32::MAX, f32::min);
                let b = r.glyphs.iter().map(|g| g.x + g.w).fold(f32::MIN, f32::max);
                if a < b { (a, b) } else { (0.0, 0.0) }
            })
            .collect();
        let width = lines.iter().map(|l| l.1 - l.0).fold(0.0, f32::max);
        let part = part(t.align);
        let mut glyphs = Vec::new();
        for (n, (run, line)) in buf.layout_runs().zip(&lines).enumerate() {
            let x0 = (width - (line.1 - line.0)) * part - line.0;
            for g in run.glyphs {
                let key = g.physical((0.0, 0.0), 1.0).cache_key;
                glyphs.push(Glyph { key, glyph: g.clone(), x: x0, y: run.line_y, line: n });
            }
        }
        let height = lines.len() as f32 * size * t.line_height.clamp(0.3, 5.0);
        let l = Arc::new(Layout { glyphs, width, height, lines: lines.len() });
        self.layouts.push(((still, w, h), l.clone()));
        if self.layouts.len() > 12 {
            self.layouts.remove(0);
        }
        l
    }

    /// The title for a canvas of `w` x `h`; `scale` is canvas pixels per timeline pixel.
    pub fn title(&mut self, t: &Title, w: usize, h: usize, scale: f32, at: At) -> Sprite {
        let moving = match t.motion {
            TitleMotion::None => false,
            TitleMotion::Roll | TitleMotion::Crawl => true,
            // Between coming and going it stands still.
            TitleMotion::WriteOn => at.frame < t.motion_frames,
            _ => at.frame < t.motion_frames || at.length - at.frame < t.motion_frames,
        };
        let at = if moving { at } else { At { frame: i64::MAX / 4, length: i64::MAX / 2 } };
        let key = (t.clone(), w, h, at);
        if let Some(i) = self.done.iter().position(|d| d.0 == key) {
            let hit = self.done.remove(i);
            self.done.push(hit);
            return self.done.last().unwrap().1.clone();
        }
        let s = self.draw(t, w, h, scale, at);
        self.done.push((key, s.clone()));
        let mut held: usize = self.done.iter().map(|d| d.1.img.px.len() * 16).sum();
        while self.done.len() > 1 && (held > 96 << 20 || self.done.len() > 48) {
            held -= self.done.remove(0).1.img.px.len() * 16;
        }
        s
    }

    fn draw(&mut self, t: &Title, w: usize, h: usize, scale: f32, at: At) -> Sprite {
        let l = self.layout(t, w, h, scale);
        let size = (t.size * scale).max(1.0);
        let (wf, hf) = (w as f32, h as f32);
        let mut left = t.x * wf - l.width * part(t.align);
        let mut top = t.y * hf - l.height / 2.0;
        let done = (at.frame as f64 + 0.5) / at.length.max(1) as f64;
        match t.motion {
            TitleMotion::Roll => top = hf - done as f32 * (hf + l.height),
            TitleMotion::Crawl => left = wf - done as f32 * (wf + l.width),
            _ => {}
        }
        let outline = t.outline * scale;
        let box_pad = if t.background[3] > 0 { size * 0.35 } else { 0.0 };
        let reach = size * 0.5 + outline + if t.shadow { size * 0.3 } else { 0.0 } + box_pad;
        // The part of the canvas that is drawn at all.
        let low = |v: f32, n: usize| ((v - reach).floor().max(0.0) as usize).min(n);
        let high = |v: f32, n: usize| ((v + reach).ceil().max(0.0) as usize).min(n);
        let (x0, x1, y0, y1) = (low(left, w), high(left + l.width, w), low(top, h), high(top + l.height, h));
        if x0 >= x1 || y0 >= y1 || l.glyphs.is_empty() {
            return Sprite { img: Arc::new(Image::new(1, 1, [0.0; 4])), x: 0, y: 0 };
        }
        let (cw, ch) = (x1 - x0, y1 - y0);
        let mut img = Image::new(cw, ch, [0.0; 4]);

        let count = l.glyphs.len();
        let whole = pose(t, at, count - 1, count, l.lines - 1, l.lines);
        if t.background[3] > 0 && l.width > 0.0 {
            let (bx0, bx1) = (left - box_pad, left + l.width + box_pad);
            let (by0, by1) = (top - box_pad * 0.6, top + l.height + box_pad * 0.6);
            let k = if t.motion == TitleMotion::WriteOn { 1.0 } else { pose(t, at, 0, count, 0, l.lines).alpha };
            let c = rgba(t.background, k);
            img.map(|x, y, _| {
                let (x, y) = ((x + x0) as f32 + 0.5, (y + y0) as f32 + 0.5);
                let cx = ((x - bx0).min(bx1 - x) + 0.5).clamp(0.0, 1.0);
                let cy = ((y - by0).min(by1 - y) + 0.5).clamp(0.0, 1.0);
                c.map(|v| v * cx * cy)
            });
        }

        let mut mask = vec![0f32; cw * ch];
        let mut colored: Vec<(usize, Px)> = Vec::new();
        for (i, g) in l.glyphs.iter().enumerate() {
            let p = pose(t, at, i, count, g.line, l.lines);
            if p.alpha <= 0.0 {
                continue;
            }
            // Glyphs drawn from outlines come in the base colour; emoji bring their own.
            let base = Color::rgb(1, 2, 3);
            let (ox, oy) = (left - x0 as f32, top - y0 as f32 + p.dy * size);
            let place = if p.zoom == 1.0 {
                let mut at = g.glyph.physical((ox + g.x, oy + g.y), 1.0);
                at.cache_key.font_id = g.key.font_id;
                at
            } else {
                // Grown from the letter's middle.
                let mut small = g.glyph.clone();
                let mid = (g.glyph.x + g.glyph.w / 2.0, -size * 0.35);
                small.font_size *= p.zoom;
                small.physical((ox + g.x + mid.0 * (1.0 - p.zoom) + g.glyph.x * (p.zoom - 1.0), oy + g.y + mid.1 * (1.0 - p.zoom)), 1.0)
            };
            self.cache.with_pixels(&mut self.fonts, place.cache_key, base, |dx, dy, c| {
                let (x, y) = (place.x + dx, place.y + dy);
                if x < 0 || y < 0 || x >= cw as i32 || y >= ch as i32 || c.a() == 0 {
                    return;
                }
                let i = y as usize * cw + x as usize;
                let a = c.a() as f32 / 255.0 * p.alpha;
                if (c.r(), c.g(), c.b()) == (1, 2, 3) {
                    mask[i] = mask[i].max(a);
                } else {
                    colored.push((i, rgba([c.r(), c.g(), c.b(), c.a()], p.alpha)));
                }
            });
        }
        let wide = (outline > 0.2).then(|| {
            let d = distance(cw, ch, |i| mask[i] > 0.5);
            let alpha = whole.alpha.max(0.0);
            d.iter()
                .zip(&mask)
                .map(|(d, m)| ((outline - d + 0.5).clamp(0.0, 1.0) * if whole == STILL { 1.0 } else { alpha }).max(*m))
                .collect::<Vec<f32>>()
        });
        let put = |img: &mut Image, mask: &[f32], c: Px, (dx, dy): (i64, i64)| {
            img.map(|x, y, p| {
                let (sx, sy) = (x as i64 - dx, y as i64 - dy);
                if (0..cw as i64).contains(&sx) && (0..ch as i64).contains(&sy) {
                    over(p, c.map(|v| v * mask[sy as usize * cw + sx as usize]), BlendMode::Normal)
                } else {
                    p
                }
            });
        };
        if t.shadow {
            let from = wide.as_ref().unwrap_or(&mask);
            let mut soft = Image::from_fn(cw, ch, |x, y| [from[y * cw + x]; 4]);
            blur(&mut soft, size as f64 * 0.05);
            let soft: Vec<f32> = soft.px.iter().map(|p| p[0]).collect();
            let d = (size * 0.06).round() as i64;
            put(&mut img, &soft, [0.0, 0.0, 0.0, 0.75], (d, d));
        }
        if let Some(wide) = &wide {
            put(&mut img, wide, rgba(t.outline_color, 1.0), (0, 0));
        }
        put(&mut img, &mask, rgba(t.color, 1.0), (0, 0));
        for (i, c) in colored {
            img.px[i] = over(img.px[i], c, BlendMode::Normal);
        }
        if t.motion == TitleMotion::Roll {
            // Credits come and go softly at the frame's edges.
            let soft = hf * 0.06;
            img.map(|_, y, p| {
                let y = (y + y0) as f32 + 0.5;
                let k = (y.min(hf - y) / soft).clamp(0.0, 1.0);
                p.map(|v| v * k)
            });
        }
        Sprite { img: Arc::new(img), x: x0 as i64, y: y0 as i64 }
    }

    /// Outlines of the letters in ems, the first baseline at 0, for solid 3D text: closed lines per letter.
    pub fn outlines(&mut self, t: &Title) -> Vec<Vec<Vec<(f32, f32)>>> {
        use cosmic_text::Command;
        // Laid out large, so rounding to pixels does not show.
        const SIZE: f32 = 256.0;
        let t = Title { size: SIZE, motion: TitleMotion::Crawl, ..t.clone() };
        let l = self.layout(&t, 100_000, 1080, 1.0);
        let mut out = Vec::new();
        for g in &l.glyphs {
            let p = g.glyph.physical((g.x, 0.0), 1.0);
            let Some(commands) = self.cache.get_outline_commands(&mut self.fonts, p.cache_key) else { continue };
            let base = (p.x as f32 - l.width / 2.0, g.y - l.height / 2.0);
            let mut lines: Vec<Vec<(f32, f32)>> = Vec::new();
            let mut now: Vec<(f32, f32)> = Vec::new();
            let at = |x: f32, y: f32| ((base.0 + x) / SIZE, (y - base.1) / SIZE);
            for c in commands {
                match *c {
                    Command::MoveTo(p) => {
                        if now.len() > 2 {
                            lines.push(std::mem::take(&mut now));
                        }
                        now.clear();
                        now.push(at(p.x, p.y));
                    }
                    Command::LineTo(p) => now.push(at(p.x, p.y)),
                    Command::QuadTo(c, p) => {
                        let (a, c, p) = (*now.last().unwrap_or(&(0.0, 0.0)), at(c.x, c.y), at(p.x, p.y));
                        for i in 1..=6 {
                            let t = i as f32 / 6.0;
                            let u = 1.0 - t;
                            let q = |a: f32, c: f32, p: f32| u * u * a + 2.0 * u * t * c + t * t * p;
                            now.push((q(a.0, c.0, p.0), q(a.1, c.1, p.1)));
                        }
                    }
                    Command::CurveTo(c, d, p) => {
                        let (a, c, d, p) = (*now.last().unwrap_or(&(0.0, 0.0)), at(c.x, c.y), at(d.x, d.y), at(p.x, p.y));
                        for i in 1..=8 {
                            let t = i as f32 / 8.0;
                            let u = 1.0 - t;
                            let q = |a: f32, c: f32, d: f32, p: f32| {
                                u * u * u * a + 3.0 * u * u * t * c + 3.0 * u * t * t * d + t * t * t * p
                            };
                            now.push((q(a.0, c.0, d.0, p.0), q(a.1, c.1, d.1, p.1)));
                        }
                    }
                    Command::Close => {}
                }
            }
            if now.len() > 2 {
                lines.push(now);
            }
            if !lines.is_empty() {
                out.push(lines);
            }
        }
        out
    }
}

fn part(a: Align) -> f32 {
    match a {
        Align::Left => 0.0,
        Align::Center => 0.5,
        Align::Right => 1.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ink(e: &mut TextEngine, t: &Title, frame: i64) -> (f32, f32) {
        let s = e.title(t, 640, 360, 1.0 / 3.0, At { frame, length: 100 }).on_canvas(640, 360);
        let sum: f32 = s.px.iter().map(|p| p[3]).sum();
        let y: f32 = s.px.iter().enumerate().map(|(i, p)| (i / 640) as f32 * p[3]).sum();
        (sum, y / sum.max(1e-6))
    }

    #[test]
    fn a_computer_without_fonts_still_writes() {
        let mut db = cosmic_text::fontdb::Database::new();
        own_font(&mut db);
        own_devanagari(&mut db);
        let mut e = TextEngine::with(FontSystem::new_with_locale_and_db("en-US".into(), db));
        assert!(ink(&mut e, &Title { text: "Hello World".into(), ..Title::default() }, 50).0 > 500.0);
        assert!(ink(&mut e, &Title { text: "Hello".into(), font: "Not Here".into(), bold: true, ..Title::default() }, 50).0 > 200.0);
        // Missing letters are boxes of one width; real ones differ.
        let mut width = |s: &str| {
            let t = Title { text: s.into(), ..Title::default() };
            e.outlines(&t).iter().flatten().flatten().map(|p| p.0).fold(f32::MIN, f32::max)
        };
        assert!((width("ककक") - width("ररर")).abs() > 1e-3);
    }

    #[test]
    fn motions_come_and_settle() {
        let mut e = TextEngine::default();
        let still = ink(&mut e, &Title { text: "Hello World".into(), ..Title::default() }, 50);
        assert!(still.0 > 500.0 && (still.1 - 180.0).abs() < 12.0, "{still:?}");
        for m in [TitleMotion::WriteOn, TitleMotion::FadeLetters, TitleMotion::Rise, TitleMotion::Pop] {
            let t = Title { text: "Hello World".into(), motion: m, ..Title::default() };
            let (a, b) = (ink(&mut e, &t, 1), ink(&mut e, &t, 50));
            assert!(a.0 < still.0 * 0.7, "{m:?} begins with little: {a:?}");
            assert!((b.0 - still.0).abs() < still.0 * 0.01, "{m:?} ends whole: {b:?} {still:?}");
        }
        let roll = Title { text: "a\nb\nc".into(), motion: TitleMotion::Roll, ..Title::default() };
        let (a, b) = (ink(&mut e, &roll, 40).1, ink(&mut e, &roll, 60).1);
        assert!(b < a - 20.0, "it moves up: {a} {b}");
    }

    #[test]
    fn outlines_have_an_even_width() {
        let mut e = TextEngine::default();
        let t = Title { text: "I".into(), size: 300.0, ..Title::default() };
        let plain = ink(&mut e, &t, 0).0;
        let wide = ink(&mut e, &Title { outline: 12.0, ..t.clone() }, 0).0;
        assert!(wide > plain * 1.2, "{plain} {wide}");
        // And exact distances.
        let d = distance(20, 10, |i| i == 5 * 20 + 7);
        assert!((d[5 * 20 + 10] - 3.0).abs() < 1e-4 && (d[2 * 20 + 11] - 5.0).abs() < 1e-4);
    }

    #[test]
    fn letters_give_closed_lines() {
        let mut e = TextEngine::default();
        let o = e.outlines(&Title { text: "O".into(), ..Title::default() });
        assert!(o.len() == 1 && o[0].len() == 2, "an O has an outer and an inner line: {}", o.len());
        let x: Vec<f32> = o[0].iter().flatten().map(|p| p.0).collect();
        let (a, b) = (x.iter().copied().fold(f32::MAX, f32::min), x.iter().copied().fold(f32::MIN, f32::max));
        assert!(b - a > 0.4 && b - a < 1.2 && (a + b).abs() < 0.2, "{a} {b}");
    }
}
