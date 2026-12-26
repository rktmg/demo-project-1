// SPDX-License-Identifier: GPL-3.0-or-later
//! `speed PROJECT [WIDTH HEIGHT]`: how long the pictures of a project take, on the graphics
//! card (when there is one) and on the processor.
use std::sync::Arc;
use std::time::Instant;
use yc_render::{Engine, Renderer};

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let d = yc_core::Document::load(std::path::Path::new(&a[1])).unwrap();
    let p = d.project();
    let t = p.timeline();
    let size = |i: usize, d: u32| a.get(i).and_then(|v| v.parse().ok()).unwrap_or(d as usize);
    let (w, h) = (size(2, t.width), size(3, t.height));
    for e in [Engine::best(false), Engine::processor()] {
        let e = Arc::new(e);
        let mut r = Renderer::new(256 << 20, e.clone());
        // Everything is read and compiled once before the clock starts.
        let frames: Vec<i64> = (0..t.duration()).step_by(5).collect();
        frames.iter().for_each(|f| drop(r.render(p, t, *f, w, h)));
        let start = Instant::now();
        let n = t.duration().min(120);
        (0..n).for_each(|f| drop(r.render(p, t, f, w, h)));
        println!("{}: {:.1} pictures a second at {w} x {h}", e.name(), n as f64 / start.elapsed().as_secs_f64());
    }
}
