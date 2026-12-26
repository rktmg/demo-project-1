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

/// Everything that decides what a frame looks like. The parts are kept, so equal addresses mean
/// equal content.
#[derive(Clone, Debug, Default)]
pub struct Print {
    clips: Vec<Arc<Clip>>,
    media: Vec<Arc<MediaItem>>,
    rest: Vec<u8>,
}

impl PartialEq for Print {
    fn eq(&self, o: &Self) -> bool {
        fn same<T>(a: &[Arc<T>], b: &[Arc<T>]) -> bool {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| Arc::ptr_eq(a, b))
        }
        same(&self.clips, &o.clips) && same(&self.media, &o.media) && self.rest == o.rest
    }
}

/// The print of a timeline's frame. Prints of the same frame are equal only when its picture is.
pub fn print(p: &Project, t: &Timeline, frame: i64) -> Print {
    let mut out = Print::default();
    add_print(&mut out, p, t, frame, None, 0);
    out
}

fn add_print(out: &mut Print, p: &Project, t: &Timeline, frame: i64, only: Option<usize>, depth: usize) {
    out.rest.extend(frame.to_le_bytes());
    out.rest.extend([t.width as i64, t.height as i64, t.fps.num, t.fps.den, t.blanking.to_bits() as i64].iter().flat_map(|v| v.to_le_bytes()));
    if !t.grade.is_neutral() {
        out.rest.extend(serde_json::to_vec(&t.grade).unwrap_or_default());
        out.rest.extend(t.grade.nodes.iter().map(|n| n.show.map_or(9, |s| s as u8)));
    }
    let tracks = t.video.iter().enumerate().filter(|(i, t)| only.map_or(t.enabled, |o| o == *i)).map(|t| t.1);
    let titles = t.subtitle.iter().filter(|t| t.enabled && depth == 0);
    for track in tracks.chain(titles) {
        if let Some(style) = &track.style {
            out.rest.extend(format!("{style:?}").into_bytes());
        }
        let shots = match track_layer(track, frame) {
            Some(Layer::Clip(s)) => [Some(s), None],
            Some(Layer::Transition { from, to, .. }) => [from, to],
            None => [None, None],
        };
        for s in shots {
            // An empty side counts too: it tells a transition's halves apart.
            let Some(s) = s else {
                out.rest.push(0);
                continue;
            };
            let named = s.clip.comp.iter().flat_map(|c| c.media()).chain(s.clip.media_id());
            out.media.extend(named.filter_map(|m| p.media_item(m)).cloned());
            if let Some(n) = s.clip.nested_id().and_then(|n| p.timeline_by_id(n)).filter(|_| depth < 8) {
                let inner = n.fps.us_to_frames(s.clip.source_us(s.local, t.fps) + 50);
                let only = s.clip.angle.filter(|_| n.kind == TimelineKind::Multicam);
                add_print(out, p, n, inner, only, depth + 1);
            }
            out.clips.push(s.clip);
        }
    }
}

/// The ways out of a track that are open.
#[derive(Clone, Debug, PartialEq)]
pub struct Heard {
    /// Into its bus or the main mix.
    pub main: bool,
    pub sends: Vec<bool>,
}

/// What of every audio track is heard: solo wins over everything that is not soloed, mute
/// always wins. A soloed bus lets through what goes into it.
pub fn heard(t: &Timeline) -> Vec<Heard> {
    let solo = t.audio.iter().any(|t| t.solo) || t.buses.iter().any(|b| b.solo);
    let bus = |id: Id, alone: bool| t.bus(id).is_some_and(|b| !b.muted && (alone || b.solo));
    t.audio
        .iter()
        .map(|x| {
            let alone = !solo || x.solo;
            let main = !x.muted && x.output.filter(|o| t.bus(*o).is_some()).map_or(alone, |o| bus(o, alone));
            Heard { main, sends: x.sends.iter().map(|s| !x.muted && bus(s.bus, alone)).collect() }
        })
        .collect()
}

/// Tracks that sound.
pub fn audible(t: &Timeline) -> Vec<bool> {
    heard(t).into_iter().map(|h| h.main || h.sends.contains(&true)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prints_change_with_what_is_seen_and_only_then() {
        let mut p = Project::new("t");
        let t = p.timeline_mut();
        let v = |i| TrackRef::video(i);
        let ids = t
            .overwrite(vec![
                (v(0), Clip::new(ClipKind::Solid([1, 2, 3]), "a", 0, 50)),
                (v(0), Clip::new(ClipKind::Solid([1, 2, 3]), "b", 50, 50)),
            ])
            .unwrap();
        let (a, b) = (print(&p, p.timeline(), 10), print(&p, p.timeline(), 70));
        assert_ne!(a, print(&p, p.timeline(), 11));
        let mut q = p.clone();
        q.timeline_mut().clip_mut(ids[1]).unwrap().effects.push(crate::Effect::new(crate::EffectKind::Invert));
        assert_eq!(a, print(&q, q.timeline(), 10));
        assert_ne!(b, print(&q, q.timeline(), 70));
        q.timeline_mut().grade.node_mut(0).params.set(crate::ParamId::GainY, 0, 2.0);
        assert_ne!(a, print(&q, q.timeline(), 10));
        // Inside a compound clip as well.
        p.make_compound(&ids).unwrap();
        let a = print(&p, p.timeline(), 10);
        let inner = p.timelines.iter().position(|t| t.kind == TimelineKind::Compound).unwrap();
        let mut q = p.clone();
        let first = q.timelines[inner].clips().next().unwrap().id;
        q.timelines[inner].clip_mut(first).unwrap().blend = BlendMode::Add;
        assert_ne!(a, print(&q, q.timeline(), 10));
    }
}
