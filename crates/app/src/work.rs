// SPDX-License-Identifier: GPL-3.0-or-later
//! Slow work on media, started from menus: proxies, finding cuts, steadying the camera.

use crate::app::*;
use std::sync::Arc;
use yc_core::*;

impl App {
    /// Makes small copies of the given media; they are used from then on when proxies are on.
    pub fn make_proxies(&mut self, ids: &[Id]) {
        let height = self.prefs.proxy_height;
        let dir = yc_media::cache_dir().join("proxies");
        let project = self.doc.project().clone();
        let mut n = 0;
        for m in ids.iter().filter_map(|i| project.media_item(*i)).filter(|m| m.kind == MediaKind::Video && m.height > height).cloned() {
            let target = yc_media::proxy_file(&dir, &m, height);
            n += 1;
            self.run_job(format!("Proxy of {}", m.name), target.clone(), Lane::Proxy, move |c| {
                if !target.exists() {
                    yc_media::make_proxy(&m, &target, height, &c.cancel, |k| c.part(k))?;
                }
                Ok(Box::new(move |a: &mut App| {
                    a.edit_project("Create Proxy", |p| {
                        if let Some(x) = p.media.iter_mut().find(|x| x.id == m.id) {
                            Arc::make_mut(x).proxy = Some(target);
                        }
                        Ok(())
                    });
                    a.player.forget_media();
                }))
            });
        }
        if n == 0 {
            self.complain(format!("These files are not larger than the proxies ({height} lines)"));
        }
    }

    pub fn forget_proxies(&mut self, ids: &[Id]) {
        self.edit_project("Remove Proxies", |p| {
            for m in p.media.iter_mut().filter(|m| ids.contains(&m.id) && m.proxy.is_some()) {
                Arc::make_mut(m).proxy = None;
            }
            Ok(())
        });
        self.player.forget_media();
    }

    /// Finds the cuts inside the selected clip and splits it there.
    pub fn find_cuts(&mut self) {
        let Some((_, c)) = self.primary().filter(|c| c.0.kind == TrackKind::Video) else { return self.complain("Select a video clip first") };
        let Some(m) = c.media_id().and_then(|m| self.doc.project().media_item(m)).cloned().filter(|m| m.kind == MediaKind::Video) else {
            return self.complain("Select a video clip first");
        };
        let fps = self.t().fps;
        let (from, to) = (c.source_in_us, c.source_in_us + c.span_us(c.duration, fps));
        let id = c.id;
        self.run_job("Find cuts", Default::default(), Lane::Analysis, move |_| {
            let cuts = yc_media::scene_cuts(&m, from, to, 0.3)?;
            Ok(Box::new(move |a: &mut App| {
                let n = a.edit("Split at Cuts", |t| {
                    let c = t.clip(id).ok_or(EditError::NoSuchClip)?.clone();
                    // From source time to frames of the timeline, whatever the speed.
                    let mut at: Vec<i64> = cuts.iter().filter_map(|us| (1..c.duration).find(|f| if c.reverse { c.source_us(*f, t.fps) < *us } else { c.source_us(*f, t.fps) >= *us - 100 })).collect();
                    at.sort_unstable();
                    at.dedup();
                    // From the back, so the first part keeps its number.
                    for f in at.iter().rev() {
                        let group = t.with_linked(&[id]);
                        t.split(&group, c.start + f)?;
                    }
                    Ok(at.len())
                });
                match n {
                    Some(0) => a.say("No cuts found"),
                    Some(n) => a.say(format!("Split at {n} cuts")),
                    None => {}
                }
            }))
        });
    }

    /// Measures how the camera moved in the selected clip, so the movement can be smoothed.
    pub fn steady(&mut self) {
        let Some((_, c)) = self.primary().filter(|c| c.0.kind == TrackKind::Video) else { return self.complain("Select a video clip first") };
        let Some(m) = c.media_id().and_then(|m| self.doc.project().media_item(m)).cloned().filter(|m| m.kind == MediaKind::Video) else {
            return self.complain("Select a video clip first");
        };
        let (from, to) = (c.source_in_us, c.source_in_us + c.span_us(c.duration, self.t().fps));
        let id = c.id;
        self.run_job("Measure camera movement", Default::default(), Lane::Analysis, move |c| {
            let path = Arc::new(yc_render::flow::camera_path(&m, from, to, &c.cancel, |k| c.part(k))?);
            Ok(Box::new(move |a: &mut App| {
                a.edit("Stabilize", |t| {
                    let c = t.clip_mut(id).ok_or(EditError::NoSuchClip)?;
                    let old = c.stabilize.take();
                    c.stabilize = Some(match old {
                        Some(s) => Stabilize { path, ..s },
                        None => Stabilize { path, strength: 1.0, smooth: 1.0, lock: false, fill: true },
                    });
                    Ok(())
                });
            }))
        });
    }

    /// Splits the clip and holds the picture under the playhead for two seconds between.
    pub fn freeze_frame(&mut self) {
        let at = self.playhead();
        let hold = self.second() * 2;
        let Some((r, c)) = self.primary().filter(|c| c.0.kind == TrackKind::Video && c.1.contains(at)) else {
            return self.complain("Select a video clip under the playhead first");
        };
        let us = c.source_us(at - c.start, self.t().fps);
        let ids = self.with_links(&[c.id]);
        self.edit("Freeze Frame", |t| {
            // The still shows one picture of the media: a clip that hardly moves.
            let mut still = (*c).clone();
            (still.id, still.link, still.start, still.duration) = (0, 0, at, hold);
            (still.source_in_us, still.speed, still.reverse) = (us, 1e-6, false);
            still.params.modify(ParamId::Speed, |a| *a = Anim::new(100.0));
            (still.fade_in, still.fade_out, still.transition_in, still.transition_out) = (0, 0, None, None);
            still.name = format!("{} (still)", c.name);
            if at > c.start {
                t.split(&ids, at)?;
            }
            t.source_edit(vec![(r.kind, still)], edit::SourceEdit::Insert, Some(r.index), None, at)?;
            Ok(())
        });
    }
}
