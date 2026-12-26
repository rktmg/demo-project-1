// SPDX-License-Identifier: GPL-3.0-or-later
//! What a timeline shows at one frame. Renderer, mixer and tests all ask here.

use crate::model::*;
use std::sync::Arc;

/// One clip at one of its local frames; outside `0..duration` while its handle shows.
#[derive(Clone, Debug)]
pub struct Shot {
    pub clip: Arc<Clip>,
    pub local: i64,
}

#[derive(Clone, Debug)]
pub enum Layer {
    Clip(Shot),
    /// `progress` runs from just above 0 to just below 1. A missing side is empty.
    Transition { kind: TransitionKind, reverse: bool, progress: f64, from: Option<Shot>, to: Option<Shot> },
}

fn shot(clip: &Arc<Clip>, frame: i64) -> Option<Shot> {
    clip.enabled.then(|| Shot { clip: clip.clone(), local: frame - clip.start })
}

pub fn track_layer(track: &Track, frame: i64) -> Option<Layer> {
    let clips = &track.clips;
    // The first clip that ends after `frame`; a transition reaches at most half a clip away
    // from it, so its neighbours are the only other candidates.
    let i = clips.partition_point(|c| c.end() <= frame);
    for j in i.saturating_sub(1)..=(i + 1) {
        let Some(c) = clips.get(j) else { continue };
        let prev = j.checked_sub(1).map(|p| &clips[p]).filter(|p| p.end() == c.start);
        if let Some(t) = c.transition_in {
            let (a, from) = match prev {
                Some(p) => (c.start - t.before_cut(), shot(p, frame)),
                None => (c.start, None),
            };
            if frame >= a && frame < a + t.duration {
                let progress = ((frame - a) as f64 + 0.5) / t.duration as f64;
                return Some(Layer::Transition { kind: t.kind, reverse: t.reverse, progress, from, to: shot(c, frame) });
            }
        }
        if let Some(t) = c.transition_out {
            let a = c.end() - t.duration;
            if frame >= a && frame < c.end() {
                let progress = ((frame - a) as f64 + 0.5) / t.duration as f64;
                return Some(Layer::Transition { kind: t.kind, reverse: t.reverse, progress, from: shot(c, frame), to: None });
            }
        }
    }
    clips.get(i).filter(|c| c.contains(frame)).and_then(|c| shot(c, frame)).map(Layer::Clip)
}

/// Bottom to top.
pub fn video_layers(t: &Timeline, frame: i64) -> Vec<Layer> {
    t.video.iter().filter(|t| t.enabled).filter_map(|t| track_layer(t, frame)).collect()
}

/// Tracks that sound: solo wins over everything that is not soloed, mute always wins.
pub fn audible(t: &Timeline) -> Vec<bool> {
    let solo = t.audio.iter().any(|t| t.solo);
    t.audio.iter().map(|t| !t.muted && (!solo || t.solo)).collect()
}
