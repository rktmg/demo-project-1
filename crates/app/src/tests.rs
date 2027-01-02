// SPDX-License-Identifier: GPL-3.0-or-later
//! The window driven like a user drives it: real pointer and key events go in, and the project
//! is checked afterwards.

use crate::app::*;
use crate::audio_out::AudioOut;
use eframe::egui::{pos2, vec2, Event, Key, Modifiers, PointerButton, Pos2, Rect};
use egui_kittest::kittest::Queryable;
use egui_kittest::Harness;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use yc_core::*;
use yc_media::{command, Tool as Program};

struct Ui {
    h: Harness<'static, Option<App>>,
}

fn dir() -> PathBuf {
    let d = std::env::temp_dir().join("yc-app-tests");
    std::fs::create_dir_all(&d).unwrap();
    std::env::set_var("YAMAARCUT_CACHE", d.join("cache"));
    d
}

/// Ten seconds of a moving pattern with a tone.
fn media() -> PathBuf {
    let p = dir().join("pattern.mp4");
    if !p.exists() {
        let tmp = dir().join(format!("{}-{:?}.mp4", std::process::id(), std::thread::current().id()));
        let ok = command(Program::Ffmpeg)
            .args(["-v", "error", "-y", "-f", "lavfi", "-i", "testsrc2=s=320x180:r=25:d=10", "-f", "lavfi", "-i"])
            .args(["sine=440:r=48000:d=10", "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac"])
            .arg(&tmp)
            .status()
            .unwrap();
        assert!(ok.success());
        // Another test may have been quicker, and Windows does not replace a file in use.
        assert!(std::fs::rename(tmp, &p).is_ok() || p.exists());
    }
    p
}

impl Ui {
    fn new() -> Self {
        dir();
        let h = Harness::builder().with_size(vec2(1400.0, 860.0)).allow_missing_glyphs().build_ui_state(
            |ui, app: &mut Option<App>| {
                let app = app.get_or_insert_with(|| App::new(ui.ctx(), AudioOut::silent(), false));
                crate::ui::show(app, ui);
            },
            None,
        );
        let mut u = Self { h };
        u.steps(3);
        u
    }

    /// With two clips on V1/A1: frames 0..100 and 100..200, both with handles.
    fn edited() -> Self {
        let mut u = Self::new();
        u.import();
        let id = u.app().doc.project().media[0].id;
        let fps = Rational::new(25, 1);
        let r = |a, b| Some((fps.frames_to_us(a), fps.frames_to_us(b)));
        u.app().place(vec![(id, r(50, 150))], edit::SourceEdit::Append, None);
        u.app().place(vec![(id, r(80, 180))], edit::SourceEdit::Append, None);
        u.app().pick = Pick::None;
        u.steps(2);
        u.app().view.zoom = 4.0;
        u.app().view.scroll = 0.0;
        u.app().go(0);
        u.steps(2);
        u
    }

    fn app(&mut self) -> &mut App {
        self.h.state_mut().as_mut().unwrap()
    }

    fn steps(&mut self, n: usize) {
        (0..n).for_each(|_| self.h.step());
    }

    fn import(&mut self) {
        let m = media();
        self.app().import(vec![m]);
        self.wait("import", |a| !a.doc.project().media.is_empty());
    }

    fn wait(&mut self, what: &str, f: impl Fn(&mut App) -> bool) {
        let start = Instant::now();
        loop {
            self.h.step();
            if f(self.app()) {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(60), "waited too long for {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn key(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.h.event_modifiers(Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }, modifiers);
            self.h.step();
        }
        self.h.step();
    }

    fn tracks(&self) -> Rect {
        self.h.get_by_label("Timeline tracks").rect()
    }

    /// The point on a track at a frame; `down` is the part of the row from its top.
    fn at(&mut self, r: TrackRef, frame: f64, down: f32) -> Pos2 {
        let area = self.tracks();
        let a = self.app();
        let (mut y, heights) = (area.top(), [58.0, 52.0]);
        let videos = a.t().video.len();
        y += match r.kind {
            TrackKind::Video => (videos - 1 - r.index) as f32 * heights[0] + down * heights[0],
            TrackKind::Subtitle => down * 30.0,
            TrackKind::Audio => videos as f32 * heights[0] + 8.0 + r.index as f32 * heights[1] + down * heights[1],
        };
        pos2(area.left() + ((frame - a.view.scroll) * a.view.zoom) as f32, y)
    }

    fn button(&mut self, pos: Pos2, pressed: bool, modifiers: Modifiers) {
        self.h.event_modifiers(Event::PointerButton { pos, button: PointerButton::Primary, pressed, modifiers }, modifiers);
        self.h.step();
    }

    fn drag_with(&mut self, path: &[Pos2], m: Modifiers) {
        self.h.hover_at(path[0]);
        self.h.step();
        self.button(path[0], true, m);
        for w in path.windows(2) {
            for i in 1..=6 {
                self.h.event_modifiers(Event::PointerMoved(w[0] + (w[1] - w[0]) * (i as f32 / 6.0)), m);
                self.h.step();
            }
        }
        self.button(*path.last().unwrap(), false, m);
        // Long enough that the next click is not a double click.
        self.steps(30);
    }

    fn drag(&mut self, a: Pos2, b: Pos2) {
        self.drag_with(&[a, b], Modifiers::NONE);
    }

    fn click(&mut self, p: Pos2, m: Modifiers) {
        self.drag_with(&[p], m);
    }

    fn layout(&mut self, r: TrackRef) -> Vec<(i64, i64)> {
        let t = self.app().t();
        t.check().unwrap();
        t.track(r).unwrap().clips.iter().map(|c| (c.start, c.end())).collect()
    }
}

const V1: TrackRef = TrackRef { kind: TrackKind::Video, index: 0 };
const V2: TrackRef = TrackRef { kind: TrackKind::Video, index: 1 };
const A1: TrackRef = TrackRef { kind: TrackKind::Audio, index: 0 };
const NO: Modifiers = Modifiers::NONE;

#[test]
fn a_drag_moves_the_pair_and_is_one_step() {
    let mut u = Ui::edited();
    assert_eq!(u.layout(V1), [(0, 100), (100, 200)]);
    let steps = u.app().doc.undo_name().map(String::from);
    // Over the first clip and back, then to the right: nothing in between leaves a mark.
    let (a, b, c) = (u.at(V1, 150.0, 0.5), u.at(V1, 60.0, 0.5), u.at(V1, 180.0, 0.5));
    u.drag_with(&[a, b, c], NO);
    assert_eq!(u.layout(V1), [(0, 100), (130, 230)]);
    assert_eq!(u.layout(A1), [(0, 100), (130, 230)]);
    assert_eq!(u.app().doc.undo_name(), Some("Move Clips"));
    u.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(u.layout(V1), [(0, 100), (100, 200)]);
    assert_eq!(u.app().doc.undo_name().map(String::from), steps);
    // Up to V2 the sound stays where it is.
    let (a, b) = (u.at(V1, 150.0, 0.5), u.at(V2, 150.0, 0.5));
    u.drag(a, b);
    assert_eq!((u.layout(V2), u.layout(A1)), (vec![(100, 200)], vec![(0, 100), (100, 200)]));
}

#[test]
fn moves_snap_and_escape_takes_them_back() {
    let mut u = Ui::edited();
    let (a, b) = (u.at(V1, 150.0, 0.5), u.at(V1, 190.0, 0.5));
    u.drag(a, b);
    assert_eq!(u.layout(V1)[1], (140, 240));
    // One pixel and a half away from the cut it jumps there; without snapping it does not.
    let (a, b) = (u.at(V1, 180.0, 0.5), u.at(V1, 141.0, 0.5));
    u.drag(a, b);
    assert_eq!(u.layout(V1)[1], (100, 200));
    u.key(Key::N, NO);
    let (a, b) = (u.at(V1, 180.0, 0.5), u.at(V1, 181.0, 0.5));
    u.drag(a, b);
    assert_eq!(u.layout(V1)[1], (101, 201));
    // Escape in the middle of a drag.
    let before = u.app().doc.project().clone();
    let (a, b) = (u.at(V1, 150.0, 0.5), u.at(V1, 250.0, 0.5));
    u.h.hover_at(a);
    u.button(a, true, NO);
    for i in 1..=5 {
        u.h.event(Event::PointerMoved(a + (b - a) * i as f32 / 5.0));
        u.h.step();
    }
    assert_ne!(u.layout(V1)[1], (101, 201));
    u.key(Key::Escape, NO);
    u.button(b, false, NO);
    assert_eq!(*u.app().doc.project(), before);
}

#[test]
fn edges_trim_roll_and_ripple() {
    let mut u = Ui::edited();
    // The end of the last clip has 70 frames of media left.
    let (a, b) = (u.at(V1, 199.2, 0.5), u.at(V1, 219.2, 0.5));
    u.drag(a, b);
    assert_eq!((u.layout(V1)[1], u.layout(A1)[1]), ((100, 220), (100, 220)));
    // The middle of a cut rolls.
    let (a, b) = (u.at(V1, 100.2, 0.5), u.at(V1, 110.2, 0.5));
    u.drag(a, b);
    assert_eq!(u.layout(V1), [(0, 110), (110, 220)]);
    // The viewer showed the cut meanwhile; the playhead is back where it was.
    assert_eq!(u.app().playhead(), 0);
    // The trim tool ripples.
    u.key(Key::T, NO);
    let (a, b) = (u.at(V1, 109.0, 0.5), u.at(V1, 89.0, 0.5));
    u.drag(a, b);
    assert_eq!(u.layout(V1), [(0, 90), (90, 200)]);
    assert_eq!(u.layout(A1), [(0, 90), (90, 200)]);
    // On the picture it slips: nothing moves, the source does.
    let before = u.app().t().video[0].clips[0].source_in_us;
    let (a, b) = (u.at(V1, 40.0, 0.3), u.at(V1, 50.0, 0.3));
    u.drag(a, b);
    assert_eq!(u.layout(V1), [(0, 90), (90, 200)]);
    assert_eq!(u.app().t().video[0].clips[0].source_in_us, before - 400_000);
}

#[test]
fn blade_split_join_and_deletes() {
    let mut u = Ui::edited();
    u.key(Key::B, NO);
    let p = u.at(V1, 40.0, 0.5);
    u.click(p, NO);
    assert_eq!(u.layout(V1), [(0, 40), (40, 100), (100, 200)]);
    assert_eq!(u.layout(A1), [(0, 40), (40, 100), (100, 200)]);
    u.key(Key::A, NO);
    // Select the middle piece; Delete closes the hole on both tracks.
    let p = u.at(V1, 70.0, 0.5);
    u.click(p, NO);
    assert_eq!(u.app().selected().len(), 2);
    u.key(Key::Delete, NO);
    assert_eq!((u.layout(V1), u.layout(A1)), (vec![(0, 40), (40, 140)], vec![(0, 40), (40, 140)]));
    // Backspace leaves a gap, a click selects it, Delete closes it.
    let p = u.at(V1, 20.0, 0.5);
    u.click(p, NO);
    u.key(Key::Backspace, NO);
    assert_eq!(u.layout(V1), [(40, 140)]);
    let p = u.at(V1, 10.0, 0.5);
    u.click(p, NO);
    assert_eq!(u.app().pick, Pick::Gap(V1, 10));
    u.key(Key::Delete, NO);
    assert_eq!((u.layout(V1), u.layout(A1)), (vec![(0, 100)], vec![(0, 100)]));
    // Split at the playhead and join again.
    u.app().go(30);
    u.key(Key::Backslash, Modifiers::COMMAND);
    assert_eq!(u.layout(V1), [(0, 30), (30, 100)]);
    u.key(Key::A, Modifiers::COMMAND);
    u.key(Key::Backslash, Modifiers::ALT);
    assert_eq!((u.layout(V1), u.layout(A1)), (vec![(0, 100)], vec![(0, 100)]));
}

#[test]
fn marks_copies_and_locked_tracks() {
    let mut u = Ui::edited();
    u.app().go(50);
    u.key(Key::I, NO);
    u.app().go(69);
    u.key(Key::O, NO);
    assert_eq!(u.app().t().marked_range(), Some((50, 70)));
    u.key(Key::Delete, NO);
    assert_eq!(u.layout(V1), [(0, 50), (50, 80), (80, 180)]);
    // Copy and paste at the end.
    let p = u.at(V1, 60.0, 0.5);
    u.click(p, NO);
    u.h.event(Event::Copy);
    u.steps(2);
    u.key(Key::End, NO);
    u.h.event(Event::Paste("x".into()));
    u.steps(2);
    assert_eq!(u.layout(V1).last(), Some(&(180, 210)));
    assert_eq!(u.layout(A1).last(), Some(&(180, 210)));
    // Alt+drag duplicates, and the copies are a pair of their own.
    let (a, b) = (u.at(V1, 195.0, 0.5), u.at(V1, 240.0, 0.5));
    u.drag_with(&[a, b], Modifiers::ALT);
    assert_eq!(u.layout(V1).len(), 5);
    // Nothing on a locked track can be picked up.
    u.app().edit("Lock", |t| {
        t.video[0].locked = true;
        Ok(())
    });
    let before = u.layout(V1);
    let (a, b) = (u.at(V1, 20.0, 0.5), u.at(V1, 90.0, 0.5));
    u.drag(a, b);
    assert_eq!(u.layout(V1), before);
}

#[test]
fn transitions_fades_and_volume_with_the_mouse() {
    let mut u = Ui::edited();
    u.app().go(100);
    u.key(Key::T, Modifiers::COMMAND);
    let t = u.app().t();
    let (v, a) = (t.video[0].clips[1].transition_in, t.audio[0].clips[1].transition_in);
    assert_eq!(v.map(|x| x.duration), Some(25));
    assert_eq!(a.map(|x| x.kind), Some(TransitionKind::CrossFade));
    u.key(Key::Backspace, NO);
    assert_eq!(u.app().t().video[0].clips[1].transition_in, None);
    // The fade handle rests 12 pixels inside the corner.
    let (a, b) = (u.at(A1, 3.0, 0.1), u.at(A1, 25.0, 0.1));
    u.drag(a, b);
    assert_eq!(u.app().t().audio[0].clips[0].fade_in, 25);
    // The volume line, a third of the way down, pulled lower.
    let line = |u: &mut Ui| {
        let area = u.at(A1, 60.0, 0.0);
        pos2(area.x, area.y + 15.0 + (51.0 - 18.0) * 0.33)
    };
    let a = line(&mut u);
    u.drag(a, a + vec2(0.0, 12.0));
    let db = u.app().t().audio[0].clips[0].params.at(ParamId::Volume, 0);
    assert!(db < -6.0 && db > -30.0, "{db}");
    assert_eq!(u.app().doc.undo_name(), Some("Clip Volume"));
}

#[test]
fn rubber_band_and_zoom() {
    let mut u = Ui::edited();
    let (a, b) = (u.at(V1, 230.0, 0.9), u.at(V1, 120.0, 0.2));
    u.drag(a, b);
    assert_eq!(u.app().selected().len(), 2);
    let zoom = u.app().view.zoom;
    u.key(Key::Z, Modifiers::SHIFT);
    assert_ne!(u.app().view.zoom, zoom);
    u.key(Key::Z, Modifiers::SHIFT);
    assert_eq!(u.app().view.zoom, zoom);
}

#[test]
fn pages_menus_and_inspector_open() {
    let mut u = Ui::edited();
    for page in ["Composite page", "Color page", "Audio page", "Export page", "Edit page"] {
        u.h.get_by_label(page).click();
        u.steps(4);
    }
    assert_eq!(u.app().page, Page::Edit);
    let p = u.at(V1, 20.0, 0.5);
    u.click(p, NO);
    u.steps(2);
    for tab in ["Effects", "Audio", "Video"] {
        u.h.get_by_label(tab).click();
        u.steps(3);
    }
    // A keyframe from the inspector.
    u.h.get_by_label("Keyframe Position X").click();
    u.steps(3);
    let c = u.app().t().video[0].clips[0].clone();
    assert!(c.params.get(ParamId::PosX).is_animated());
    u.key(Key::F1, NO);
    assert_eq!(u.app().dialog, Some(Dialog::Shortcuts));
    u.key(Key::Escape, NO);
    assert_eq!(u.app().dialog, None);
}

#[test]
fn grading_with_nodes_windows_tracker_and_stills() {
    let mut u = Ui::edited();
    u.app().go(10);
    u.h.get_by_label("Color page").click();
    u.steps(6);
    // Two serial nodes, the second with a window around the middle.
    u.key(Key::S, Modifiers::ALT);
    assert_eq!(u.app().color.node, 1);
    u.app().color.palette = crate::ui::color::Palette::Window;
    u.steps(2);
    u.h.get_by_label("Add a circle").click();
    u.steps(4);
    let node = |u: &mut Ui, i: usize| u.app().t().video[0].clips[0].grade.nodes[i].clone();
    assert_eq!(node(&mut u, 1).windows.len(), 1);
    // The right handle makes it wider: the mouse goes 40 pixels, both sides follow.
    let before = node(&mut u, 1).windows[0].at(WindowValue::Width, 10);
    let from = u.h.get_by_label("Window handle 1").rect().center();
    u.drag(from, from + vec2(40.0, 0.0));
    let after = node(&mut u, 1).windows[0].at(WindowValue::Width, 10);
    assert!(after > before + 0.05, "{before} {after}");
    assert_eq!(u.app().doc.undo_name(), Some("Shape Window"));
    // Follow the pattern under it.
    u.app().color.palette = crate::ui::color::Palette::Tracker;
    u.steps(2);
    u.h.get_by_label("Track forward").click();
    u.steps(2);
    u.wait("the tracker", |a| a.jobs.is_empty());
    let track = node(&mut u, 1).windows[0].track.clone().expect("a track");
    assert!(track.first == 10 && track.steps.len() > 5, "{} steps", track.steps.len());
    // A still keeps the grade; the wheel and the reset work on the chosen node.
    u.key(Key::G, Modifiers::COMMAND | Modifiers::ALT);
    assert_eq!(u.app().doc.project().stills.len(), 1);
    assert_eq!(u.app().doc.project().stills[0].grade.nodes.len(), 2);
    let wheel = u.h.get_by_label("Lift wheel").rect().center();
    u.drag(wheel, wheel + vec2(-20.0, -20.0));
    assert!(node(&mut u, 1).params.at(ParamId::LiftR, 0) > 0.0);
    u.key(Key::D, Modifiers::COMMAND);
    assert!(!node(&mut u, 1).enabled && node(&mut u, 0).enabled);
    // The next click in the picture sets the qualifier.
    u.app().color.palette = crate::ui::color::Palette::Qualifier;
    u.app().color.picking = true;
    u.steps(3);
    let p = pos2(560.0, 200.0);
    u.click(p, NO);
    u.wait("the eyedropper", |a| a.jobs.is_empty());
    assert!(node(&mut u, 1).qualifier.is_some_and(|q| q.enabled));
    for (_, _, name) in crate::ui::color::PALETTES {
        u.h.get_by_label(name).click();
        u.steps(3);
    }
}

/// The graph of the first clip.
fn graph(u: &mut Ui) -> Comp {
    let c = u.app().t().video[0].clips[0].clone();
    c.comp.as_deref().cloned().unwrap_or_default()
}

fn find(c: &Comp, k: NodeKind) -> CompNode {
    c.nodes.iter().find(|n| n.kind == k).unwrap_or_else(|| panic!("no {k:?}")).clone()
}

/// Waits until the node viewer shows a node at the playhead, and returns its picture.
fn viewed(u: &mut Ui, node: Id) -> std::sync::Arc<yc_render::Picture> {
    let frame = u.app().playhead();
    u.steps(3);
    u.wait("the node's picture", |a| {
        let ready = a.comp.maker.as_ref().and_then(|m| m.ready());
        ready.is_some_and(|r| r.0 == node && r.1 == frame)
    });
    u.app().comp.maker.as_ref().and_then(|m| m.ready()).and_then(|r| r.2).expect("a picture")
}

#[test]
fn a_picture_is_built_from_nodes() {
    let mut u = Ui::edited();
    u.app().go(10);
    u.h.get_by_label("Composite page").click();
    u.steps(8);
    // Looking at it changes nothing.
    assert!(u.app().t().video[0].clips[0].comp.is_none());
    u.h.get_by_label("New Gaussian Blur").click();
    u.steps(4);
    let blur = NodeKind::Fx(EffectKind::GaussianBlur);
    let c = graph(&mut u);
    assert_eq!(find(&c, NodeKind::MediaOut).inputs, [Some(find(&c, blur).id)]);
    assert_eq!(u.app().comp.picked, [find(&c, blur).id]);
    // The list of all nodes, by name.
    u.key(Key::Space, Modifiers::SHIFT);
    u.steps(3);
    u.h.event(Event::Text("glo".into()));
    u.steps(2);
    u.key(Key::Enter, NO);
    let glow = NodeKind::Fx(EffectKind::Glow);
    let c = graph(&mut u);
    assert_eq!(find(&c, glow).inputs[0], Some(find(&c, blur).id));
    assert_eq!(c.last(), Some(find(&c, glow).id));
    // A wire from the first node past the blur.
    u.key(Key::F, NO);
    let from = u.h.get_by_label("Media In node").rect().right_center();
    let to = u.h.get_by_label("Glow node").rect();
    let input = to.left_center() - vec2(0.0, 6.5 * u.app().comp.zoom);
    u.drag(from, input);
    let c = graph(&mut u);
    assert_eq!(find(&c, glow).inputs, [Some(find(&c, NodeKind::MediaIn).id), None]);
    assert_eq!(u.app().doc.undo_name(), Some("Connect Nodes"));
    // The blur is not needed any more, but undo brings it back.
    let p = u.h.get_by_label("Gaussian Blur node").rect().center();
    u.click(p, NO);
    u.key(Key::Delete, NO);
    assert!(graph(&mut u).nodes.iter().all(|n| n.kind != blur));
    u.key(Key::Z, Modifiers::COMMAND);
    assert!(graph(&mut u).nodes.iter().any(|n| n.kind == blur));
    // Dropped into a wire, it is part of it again.
    let glow_at = u.h.get_by_label("Glow node").rect();
    let p = u.h.get_by_label("Gaussian Blur node").rect().center();
    let (a, b) = (u.h.get_by_label("Media In node").rect().right_center(), glow_at.left_center());
    u.drag(p, a + (b - a) * 0.5 + vec2(0.0, 60.0));
    u.key(Key::F, NO);
    let (a, b) = (u.h.get_by_label("Media In node").rect().right_center(), u.h.get_by_label("Glow node").rect().left_center());
    let p = u.h.get_by_label("Gaussian Blur node").rect().center();
    u.drag(p, a + (b - a) * 0.5);
    let c = graph(&mut u);
    assert_eq!(find(&c, glow).inputs[0], Some(find(&c, blur).id), "{c:#?}");
    // Copies.
    let n = c.nodes.len();
    u.key(Key::D, Modifiers::COMMAND);
    assert_eq!(graph(&mut u).nodes.len(), n + 1);
    u.key(Key::P, Modifiers::COMMAND);
    let last = u.app().comp.picked[0];
    assert!(!graph(&mut u).node(last).unwrap().enabled);
}

#[test]
fn shapes_brushes_tracks_and_scenes_in_the_node_viewer() {
    let mut u = Ui::edited();
    u.app().go(10);
    u.h.get_by_label("Composite page").click();
    u.steps(8);
    u.h.get_by_label("New Color Corrector").click();
    u.steps(3);
    u.h.get_by_label("New Ellipse").click();
    u.steps(4);
    let c = graph(&mut u);
    let ring = find(&c, NodeKind::Ellipse);
    assert_eq!(find(&c, NodeKind::Corrector).inputs[1], Some(ring.id));
    let pic = viewed(&mut u, ring.id);
    let w = pic.w;
    assert!(pic.pixel(w / 2, pic.h / 2)[0] > 250 && pic.pixel(2, 2)[0] < 5);
    // The right handle makes it wider, on both sides.
    let from = u.h.get_by_label("Node handle 0").rect().center();
    u.drag(from, from + vec2(30.0, 0.0));
    let wide = find(&graph(&mut u), NodeKind::Ellipse).get("Width", 10);
    assert!(wide > 0.62, "{wide}");
    assert_eq!(u.app().doc.undo_name(), Some("Shape Node"));
    // Painting over the result.
    u.app().comp.picked.clear();
    u.h.get_by_label("New Paint").click();
    u.steps(4);
    let paint = find(&graph(&mut u), NodeKind::Paint).id;
    viewed(&mut u, paint);
    let mid = u.h.get_by_label("Node viewer").rect().center();
    u.drag(mid - vec2(60.0, 0.0), mid + vec2(60.0, 10.0));
    let n = find(&graph(&mut u), NodeKind::Paint);
    assert!(n.strokes.len() == 1 && n.strokes[0].points.len() > 3);
    // The viewer draws on its own thread: the picture from before the stroke may still be there.
    u.wait("the painted stroke", |a| {
        let pic = a.comp.maker.as_ref().and_then(|m| m.ready()).filter(|r| r.0 == paint).and_then(|r| r.2);
        pic.is_some_and(|p| p.pixel(p.w / 2, p.h / 2 + 1).iter().all(|v| *v > 240))
    });
    // The tracker follows the picture.
    u.h.get_by_label("New Tracker").click();
    u.steps(4);
    let t = find(&graph(&mut u), NodeKind::MatchMove).id;
    crate::ui::composite::edit_node(u.app(), t, "Box", false, |n| {
        let i = n.index_of("Pattern Size").unwrap();
        n.values[i].base = 0.4;
    });
    u.steps(2);
    u.h.get_by_label("Track forward").click();
    u.steps(2);
    u.wait("the tracker", |a| a.jobs.is_empty());
    let n = find(&graph(&mut u), NodeKind::MatchMove);
    assert!(n.track.is_some_and(|t| t.first == 10 && t.steps.len() > 5));
    // A scene, walked around with the mouse; the arrows move the chosen plane.
    u.h.get_by_label("3D Scene").click();
    u.steps(4);
    let plane = find(&graph(&mut u), NodeKind::Picture3D).id;
    assert_eq!(u.app().comp.picked, [plane]);
    let join = find(&graph(&mut u), NodeKind::Merge3D).id;
    u.app().comp.shown = Some(join);
    viewed(&mut u, join);
    let before = u.app().comp.looking.orbit;
    let mid = u.h.get_by_label("Node viewer").rect().left_top() + vec2(30.0, 30.0);
    u.drag(mid, mid + vec2(40.0, 10.0));
    assert!(u.app().comp.looking.orbit.yaw < before.yaw - 5.0);
    let end = graph(&mut u).last().unwrap();
    u.app().comp.shown = Some(end);
    let pic = viewed(&mut u, end);
    assert!(pic.data.chunks_exact(4).any(|p| p[0].abs_diff(p[2]) > 60), "the plane shows the picture");
    // What leaves the graph is what the timeline shows.
    u.app().comp.shown = None;
    u.steps(4);
    u.h.get_by_label("Edit page").click();
    u.steps(4);
    assert!(u.app().comp.maker.is_none());
}

#[test]
fn library_items_land_on_the_timeline() {
    let mut u = Ui::edited();
    u.app().go(10);
    u.app().add_library(LibraryItem::Title(0));
    u.steps(2);
    assert_eq!(u.layout(V2), [(10, 135)]);
    // The Text tab shows and typing changes the title in one step.
    let id = u.app().selected()[0];
    let ids = [id];
    u.app().add_effect(&ids, EffectKind::GaussianBlur);
    u.steps(3);
    assert_eq!(u.app().t().clip(id).unwrap().effects.len(), 1);
    assert_eq!(u.app().inspector_tab, 2);
}

#[test]
fn playback_keeps_time_and_stops_at_the_end() {
    let mut u = Ui::edited();
    u.app().go(120);
    u.key(Key::Space, NO);
    assert!(u.app().player.is_playing());
    let (start, f0) = (Instant::now(), u.app().playhead());
    std::thread::sleep(Duration::from_millis(1200));
    let (f1, t) = (u.app().playhead(), start.elapsed().as_secs_f64());
    assert!(((f1 - f0) as f64 - t * 25.0).abs() <= 6.0, "{f0} to {f1} in {t}");
    // The picture on screen follows, and the meters move.
    let shown = u.app().player.with_shown(|s| s.frame).unwrap();
    // How far it lags depends on how busy the computer is; a test machine draws without a card.
    assert!((shown - f1).abs() < 30, "{shown} at {f1}");
    assert!(u.app().player.levels().master[0] > 0.01);
    u.wait("the end", |a| !a.player.is_playing());
    assert_eq!(u.app().playhead(), 199);
    // Play from the last frame starts over; J plays backwards.
    u.key(Key::Space, NO);
    assert!(u.app().playhead() < 20);
    u.key(Key::K, NO);
    u.app().go(100);
    u.key(Key::J, NO);
    u.key(Key::J, NO);
    assert_eq!(u.app().player.rate(), -2.0);
    u.key(Key::K, NO);
    assert!(u.app().playhead() <= 100);
}

#[test]
fn export_from_the_deliver_page() {
    let mut u = Ui::edited();
    u.app().page = Page::Deliver;
    let out = dir().join(format!("out-{}", std::process::id()));
    std::fs::create_dir_all(&out).unwrap();
    u.app().deliver.folder = out.clone();
    u.app().deliver.name = "film".into();
    u.steps(3);
    // Twice: the second export must not replace the first.
    for _ in 0..2 {
        u.h.get_by_label("Export").click();
        u.steps(3);
    }
    assert_eq!(u.app().jobs.len(), 2);
    u.wait("the export", |a| a.busy_jobs() == 0);
    for j in &u.app().jobs {
        assert!(matches!(j.state.lock().result, Some((Ok(()), _))), "{:?}", j.state.lock().result);
    }
    let m = yc_media::probe(&out.join("film.mp4")).unwrap();
    assert_eq!((m.width, m.height, m.has_audio, m.fps), (320, 180, true, Rational::new(25, 1)));
    assert!((m.duration_us - 8_000_000).abs() < 60_000);
    assert!(out.join("film 2.mp4").exists());
    std::fs::remove_dir_all(out).unwrap();
}

#[test]
fn unsaved_work_is_asked_about() {
    let mut u = Ui::edited();
    u.key(Key::N, Modifiers::COMMAND);
    assert_eq!(u.app().dialog, Some(Dialog::Unsaved(After::New)));
    u.h.get_by_label("Cancel").click();
    u.steps(3);
    assert!(u.app().t().duration() > 0 && u.app().dialog.is_none());
    let file = dir().join(format!("p{}.yacut", std::process::id()));
    u.app().save_to(&file, None);
    assert!(!u.app().doc.is_modified());
    u.key(Key::N, Modifiers::COMMAND);
    assert_eq!(u.app().t().duration(), 0);
    u.app().open(&file);
    u.steps(2);
    assert_eq!(u.layout(V1), [(0, 100), (100, 200)]);
    std::fs::remove_file(file).unwrap();
}

/// Needs a sound device, so it only runs when asked for: `cargo test -- --ignored sound_device`.
#[test]
#[ignore]
fn the_sound_device_is_the_clock() {
    dir();
    let audio = AudioOut::new();
    let mut u = Ui::edited();
    let start = Instant::now();
    while !audio.is_working() {
        assert!(start.elapsed() < Duration::from_secs(12), "no sound device");
        std::thread::sleep(Duration::from_millis(20));
    }
    let store = yc_media::PcmStore::new();
    let p = u.app().doc.project().clone();
    let player = crate::player::Player::new(p, audio, yc_render::Mixer::new(store), crate::player::EngineCell::new(false, false), std::sync::Arc::new(|| ()));
    player.play(1.0, None);
    std::thread::sleep(Duration::from_millis(2500));
    let (t0, f0) = (Instant::now(), player.frame());
    let mut last = f0;
    while t0.elapsed() < Duration::from_secs(4) {
        let f = player.frame();
        assert!(f >= last && f <= last + 2, "jumped from {last} to {f}");
        last = f;
        std::thread::sleep(Duration::from_millis(4));
    }
    let want = t0.elapsed().as_secs_f64() * 25.0;
    assert!(((last - f0) as f64 - want).abs() < 2.0, "{} frames in {want}", last - f0);
    let (drawn, skipped) = player.stats();
    println!("drawn {drawn}, skipped {skipped}");
}

#[test]
fn vim_keys_edit_the_timeline() {
    let mut u = Ui::edited();
    u.app().prefs.keys = crate::prefs::KeySet::Vim;
    u.app().apply_prefs();
    // The cursor goes to the first picture track.
    let type_ = |u: &mut Ui, t: &str| {
        for c in t.chars() {
            u.h.event(Event::Text(c.to_string()));
            u.h.step();
        }
        u.steps(2);
    };
    let at = u.app().t().video.len() - 1;
    u.app().vim.track = at;
    type_(&mut u, "30ls");
    assert_eq!(u.layout(V1), [(0, 30), (30, 100), (100, 200)]);
    assert_eq!(u.layout(A1), u.layout(V1));
    // To the next clip and back, then away with the one under the cursor.
    type_(&mut u, "w");
    assert_eq!(u.app().playhead(), 100);
    type_(&mut u, "bdd");
    assert_eq!(u.layout(V1), [(0, 30), (30, 130)]);
    type_(&mut u, "p");
    assert_eq!(u.layout(V1), [(0, 30), (30, 100), (100, 200)]);
    type_(&mut u, "uu");
    assert_eq!(u.layout(V1), [(0, 30), (30, 100), (100, 200)]);
    // An operator over a movement, on part of a clip, and again.
    type_(&mut u, "0d10l");
    assert_eq!(u.layout(V1), [(0, 20), (20, 90), (90, 190)]);
    type_(&mut u, ".");
    assert_eq!(u.layout(V1), [(0, 10), (10, 80), (80, 180)]);
    // A macro, played twice.
    type_(&mut u, "0qad5lq2@a");
    assert_eq!(u.app().t().duration(), 180 - 15);
    // A selection of frames.
    type_(&mut u, "0v4ld");
    assert_eq!(u.app().t().duration(), 160);
    type_(&mut u, ":clip opacity 40");
    u.key(Key::Enter, NO);
    assert_eq!(u.app().t().video[0].clips[0].params.at(ParamId::Opacity, 0), 40.0);
    // The other keys, and back.
    u.key(Key::Backslash, Modifiers::COMMAND);
    u.key(Key::B, NO);
    assert_eq!(u.app().tool, Tool::Blade);
    u.key(Key::Backslash, Modifiers::COMMAND);
    assert_eq!(u.app().vim.mode, crate::vim::Mode::Normal);
}

#[test]
fn keyframes_are_moved_and_shaped() {
    let mut u = Ui::edited();
    let id = u.app().t().video[0].clips[0].id;
    u.app().pick = Pick::Clips(vec![id]);
    crate::ui::inspector::change(u.app(), "Keys", &[id], false, |c| {
        c.params.set(ParamId::PosX, 0, 0.0);
        c.params.modify(ParamId::PosX, |a| [(0, 0.0), (50, 100.0)].iter().for_each(|k| a.set_key(k.0, k.1)));
    });
    u.app().keyframes.open = true;
    u.steps(4);
    let anim = |u: &mut Ui| u.app().t().clip(id).unwrap().params.get(ParamId::PosX);
    let g = u.h.get_by_label("Keyframe graph").rect();
    // One row; the clip's hundred frames fill the width.
    let scale = (g.width() - 16.0) / 102.0;
    let x = |f: f32| g.left() + (f + 1.0) * scale;
    let y = g.top() + 30.0;
    u.drag(pos2(x(50.0), y), pos2(x(70.0), y));
    assert_eq!(anim(&mut u).keys[1].frame, 70);
    assert_eq!(u.app().doc.undo_name(), Some("Move Keyframes"));
    u.h.get_by_label("Ease In and Out").click();
    u.steps(3);
    assert_eq!(anim(&mut u).keys[1].interp, Interp::EaseInOut);
    u.key(Key::Delete, NO);
    assert_eq!(anim(&mut u).keys.len(), 1);
    assert_eq!(u.app().t().video[0].clips.len(), 2, "the clip itself stays");
}

#[test]
fn settings_palette_and_all_pages() {
    let mut u = Ui::edited();
    u.app().run("preferences");
    u.steps(3);
    for p in ["Editing", "Playback", "Media", "Sound", "General"] {
        // The page bar has names like these, but they end in “page”.
        u.h.get_by_label(p).click();
        u.steps(3);
    }
    u.h.get_by_label("Light").click();
    u.steps(3);
    assert_eq!(u.app().prefs.look, crate::prefs::Look::Light);
    u.key(Key::Escape, NO);
    u.app().run("palette");
    u.steps(3);
    let before = u.app().t().video.len();
    u.h.event(Event::Text("add video tr".into()));
    u.steps(2);
    u.key(Key::Enter, NO);
    assert_eq!((u.app().t().video.len(), u.app().dialog.clone()), (before + 1, None));
    // Two layouts of the Edit page are in the layout menu.
    for (id, page) in [("page-media", Page::Media), ("page-cut", Page::Cut)] {
        u.app().run(id);
        u.steps(4);
        assert_eq!(u.app().page, page);
    }
    u.h.get_by_label("Edit page").click();
    u.steps(4);
    assert_eq!(u.app().page, Page::Edit);
    u.app().run("edit-index");
    u.app().run("safe-areas");
    u.steps(4);
    u.app().run("cinema");
    u.steps(4);
    u.key(Key::Escape, NO);
    assert!(!u.app().cinema);
}

// ---- the window around the film -------------------------------------------------------------

/// Sound made here, as a WAV file: `f` gives the sample at a time in seconds.
fn sound(name: &str, seconds: f64, f: impl Fn(f64) -> f64) -> PathBuf {
    let n = (seconds * 48_000.0) as usize;
    let data: Vec<u8> = (0..n).flat_map(|i| ((f(i as f64 / 48_000.0).clamp(-1.0, 1.0) * 32_000.0) as i16).to_le_bytes()).collect();
    let mut w = Vec::new();
    w.extend(b"RIFF");
    w.extend((36 + data.len() as u32).to_le_bytes());
    w.extend(b"WAVEfmt ");
    w.extend(16u32.to_le_bytes());
    for v in [1u16, 1] {
        w.extend(v.to_le_bytes());
    }
    w.extend(48_000u32.to_le_bytes());
    w.extend(96_000u32.to_le_bytes());
    w.extend(2u16.to_le_bytes());
    w.extend(16u16.to_le_bytes());
    w.extend(b"data");
    w.extend((data.len() as u32).to_le_bytes());
    w.extend(data);
    let p = dir().join(format!("{}-{name}.wav", std::process::id()));
    std::fs::write(&p, w).unwrap();
    p
}

impl Ui {
    /// One clip of a sound made here on A1, chosen.
    fn with_sound(p: &std::path::Path) -> Self {
        let mut u = Self::new();
        u.app().import(vec![p.to_path_buf()]);
        u.wait("import", |a| !a.doc.project().media.is_empty());
        let id = u.app().doc.project().media[0].id;
        u.app().place(vec![(id, None)], edit::SourceEdit::Append, None);
        u.app().go(0);
        u.steps(2);
        assert_eq!(u.app().selected().len(), 1);
        u
    }
}

fn tone(t: f64, hz: f64, level: f64) -> f64 {
    (t * hz * std::f64::consts::TAU).sin() * level
}

#[test]
fn the_browser_shows_every_kind_and_finds_things() {
    use crate::prefs::Shelf;
    let mut u = Ui::edited();
    for s in Shelf::ALL {
        if s != Shelf::Media {
            u.h.get_by_label(&format!("{} browser", s.label())).click();
            u.steps(4);
            assert_eq!((u.app().prefs.layout.shelf, u.app().prefs.layout.browser), (s, true));
        }
    }
    // A second click folds it away, a third brings it back.
    u.h.get_by_label("Captions browser").click();
    u.steps(3);
    assert!(!u.app().prefs.layout.browser && u.h.query_by_label("Captions from Speech…").is_none());
    u.h.get_by_label("Effects browser").click();
    u.steps(3);
    // The search finds what stands elsewhere; the plus or a double click puts it on the chosen clip.
    let p = u.at(V1, 20.0, 0.5);
    u.click(p, NO);
    u.app().search = "sepia".into();
    u.steps(2);
    u.app().search = "glow".into();
    u.steps(4);
    let card = u.h.get_by_label("Glow").rect().center();
    u.h.hover_at(card);
    u.steps(3);
    u.h.get_by_label("Put it on the selected clip").click();
    u.steps(3);
    assert_eq!(u.app().t().video[0].clips[0].effects.len(), 1, "the plus");
    u.key(Key::Z, Modifiers::COMMAND);
    u.h.hover_at(card);
    u.steps(2);
    // A step is a quarter of a second, too long for a double click as it is.
    u.app().ctx.options_mut(|o| o.input_options.max_double_click_delay = 2.0);
    for pressed in [true, false, true, false] {
        u.h.event(Event::PointerButton { pos: card, button: PointerButton::Primary, pressed, modifiers: NO });
    }
    u.steps(3);
    assert_eq!(u.app().t().video[0].clips[0].effects.iter().map(|e| e.kind).collect::<Vec<_>>(), [EffectKind::Glow]);
    // The cards get real pictures.
    u.wait("the picture of a card", |a| a.previews.get(LibraryItem::Effect(EffectKind::Glow), 0).is_some());
    // A look goes on as a node, by the command search as well.
    u.key(Key::P, Modifiers::COMMAND | Modifiers::SHIFT);
    u.steps(2);
    u.h.event(Event::Text("noir".into()));
    u.steps(2);
    u.key(Key::Enter, NO);
    assert_eq!(u.app().t().video[0].clips[0].grade.nodes.last().map(|n| n.label.clone()), Some("Noir".into()));
}

#[test]
fn panels_fold_keep_their_size_and_go_back() {
    let mut u = Ui::edited();
    u.h.get_by_label("Inspector");
    u.key(Key::Num4, Modifiers::COMMAND);
    u.steps(2);
    assert!(!u.app().prefs.layout.inspector && u.h.query_by_label("Inspector").is_none());
    u.key(Key::Num4, Modifiers::COMMAND);
    u.steps(2);
    // The edge between browser and viewer, dragged to the right.
    let edge = u.h.get_by_label("Timecode").rect().left() - 12.0;
    let from = pos2(edge, 200.0);
    u.drag(from, from + vec2(60.0, 0.0));
    let w = u.app().prefs.layout.sizes.get("browser").copied().expect("a size that is kept");
    assert!((w - 378.0).abs() < 8.0, "{w}");
    u.app().run("overview");
    u.steps(3);
    u.h.get_by_label("Whole timeline");
    u.app().run("reset-layout");
    u.steps(4);
    assert!(u.app().prefs.layout.sizes.is_empty() && !u.app().prefs.layout.overview);
    let back = u.h.get_by_label("Timecode").rect().left() - 12.0;
    assert!((back - edge).abs() < 2.0, "{back} {edge}");
    // Every workspace by its keys, and the clicks of the smallest window.
    for (k, page) in [(Key::Num5, Page::Composite), (Key::Num6, Page::Color), (Key::Num7, Page::Audio), (Key::Num8, Page::Deliver), (Key::Num4, Page::Edit)] {
        u.key(k, Modifiers::SHIFT);
        u.steps(3);
        assert_eq!(u.app().page, page);
    }
    for size in [vec2(960.0, 600.0), vec2(1920.0, 1080.0), vec2(2560.0, 1400.0)] {
        u.h.set_size(size);
        for page in [Page::Media, Page::Cut, Page::Composite, Page::Color, Page::Audio, Page::Deliver, Page::Edit] {
            u.app().go_page(page);
            u.steps(4);
        }
        let e = u.h.get_by_label("Export page").rect();
        assert!(e.right() <= size.x, "{e:?} in {size:?}");
        assert!(u.tracks().height() > 60.0);
    }
}

#[test]
fn the_picture_is_scaled_and_turned_by_its_handles() {
    let mut u = Ui::edited();
    u.app().go(10);
    let p = u.at(V1, 20.0, 0.5);
    u.click(p, NO);
    let at = |u: &mut Ui, p: ParamId| u.app().t().video[0].clips[0].params.at(p, 10);
    let corner = u.h.get_by_label("Scale the clip 2").rect().center();
    let other = u.h.get_by_label("Scale the clip 0").rect().center();
    let middle = corner + (other - corner) * 0.5;
    u.drag(corner, middle + (corner - middle) * 0.5);
    let z = at(&mut u, ParamId::ZoomX);
    assert!((z - 0.5).abs() < 0.03 && z == at(&mut u, ParamId::ZoomY), "{z}");
    assert_eq!(u.app().doc.undo_name(), Some("Scale Picture"));
    let knob = u.h.get_by_label("Turn the clip").rect().center();
    let r = (knob - middle).length();
    u.drag_with(&[knob, middle + vec2(r * 0.7, -r * 0.7), middle + vec2(r, 1.0)], NO);
    assert_eq!(at(&mut u, ParamId::Rotation), 90.0, "level again by itself");
    u.key(Key::Z, Modifiers::COMMAND);
    u.key(Key::Z, Modifiers::COMMAND);
    assert_eq!((at(&mut u, ParamId::ZoomX), at(&mut u, ParamId::Rotation)), (1.0, 0.0));
}

#[test]
fn pauses_are_found_and_cut_out() {
    // Speech for a second, silence for a second, and so on.
    let f = sound("pauses", 6.0, |t| tone(t, 300.0, if t % 2.0 < 1.0 { 0.5 } else { 0.0005 }));
    let mut u = Ui::with_sound(&f);
    let before = u.app().t().duration();
    assert_eq!(before, 144);
    u.app().run("remove-pauses");
    u.wait("the pauses", |a| a.pauses.is_some());
    let t = u.app().t().clone();
    let cuts = u.app().pauses.as_ref().unwrap().found(&t, true).0;
    // 24 frames a second; three frames are left standing beside the words.
    assert_eq!(cuts[0].1, [(27, 45), (75, 93), (123, 144)]);
    u.steps(3);
    u.h.get_by_label("Cut Them Out").click();
    u.steps(3);
    let gone = 18 + 18 + 21;
    assert_eq!(u.app().t().duration(), before - gone);
    assert_eq!(u.layout(A1).len(), 3);
    assert_eq!(u.app().doc.undo_name(), Some("Remove Pauses"));
    u.key(Key::Z, Modifiers::COMMAND);
    assert_eq!(u.app().t().duration(), before);
    std::fs::remove_file(f).unwrap();
}

#[test]
fn the_beat_becomes_markers_that_things_snap_to() {
    let f = sound("beat", 12.0, |t| {
        let b = t % 0.5;
        tone(t, 90.0, 0.8 * (-b * 18.0).exp()) + tone(t, 2100.0, 0.4 * (-b * 60.0).exp())
    });
    let mut u = Ui::with_sound(&f);
    u.app().run("find-beats");
    u.wait("the beat", |a| a.has_beats());
    let c = u.app().t().audio[0].clips[0].clone();
    assert!((20..=25).contains(&c.markers.len()), "{}", c.markers.len());
    // Twice a second is every twelve frames.
    for m in &c.markers[1..c.markers.len() - 1] {
        assert!(m.frame % 12 <= 1 || m.frame % 12 == 11, "{}", m.frame);
    }
    assert!(u.app().t().snap_points(&[], None).contains(&c.markers[4].frame));
    u.app().run("forget-beats");
    assert!(!u.app().has_beats());
    std::fs::remove_file(f).unwrap();
}

#[test]
fn clips_are_brought_to_the_same_loudness() {
    let f = sound("quiet", 5.0, |t| tone(t, 997.0, 0.05));
    let mut u = Ui::with_sound(&f);
    u.app().even_loudness(-16.0);
    u.wait("the loudness", |a| a.jobs.is_empty());
    // A tone in both channels with a peak of -26 dB has -26 LUFS.
    let db = u.app().t().audio[0].clips[0].params.at(ParamId::Volume, 0);
    assert!((db - 10.0).abs() < 0.7, "{db}");
    std::fs::remove_file(f).unwrap();
}

#[cfg(unix)]
#[test]
fn captions_are_made_from_speech() {
    use std::os::unix::fs::PermissionsExt;
    let f = sound("speech", 4.0, |t| tone(t, 200.0, 0.3));
    let mut u = Ui::with_sound(&f);
    let d = dir().join(format!("speech-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let (program, model) = (d.join("whisper-cli"), d.join("model.bin"));
    std::fs::write(&model, "x").unwrap();
    std::fs::write(&program, "#!/bin/sh\nwhile [ $# -gt 0 ]; do [ \"$1\" = -of ] && o=$2; shift; done\nprintf '1\\n00:00:00,500 --> 00:00:01,500\\nनमस्ते\\n\\n2\\n00:00:02,000 --> 00:00:03,000\\n[Music]\\n\\n' > \"$o.srt\"\n").unwrap();
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
    (u.app().prefs.speech_program, u.app().prefs.speech_model) = (program, model);
    u.app().run("auto-captions");
    u.steps(3);
    u.h.get_by_label("Make Captions").click();
    u.steps(2);
    u.wait("the captions", |a| a.jobs.is_empty());
    let c = &u.app().t().subtitle[0].clips;
    assert_eq!((c.len(), c[0].start, c[0].duration), (1, 12, 24));
    assert_eq!(c[0].kind, ClipKind::Caption("नमस्ते".into()));
    std::fs::remove_dir_all(d).unwrap();
    std::fs::remove_file(f).unwrap();
}

#[test]
fn a_film_gets_another_shape_on_a_copy() {
    let mut u = Ui::edited();
    u.app().run("reframe");
    u.steps(3);
    u.h.get_by_label("Shape 9:16").click();
    u.steps(2);
    u.h.get_by_label("Change").click();
    u.steps(3);
    let p = u.app().doc.project().clone();
    assert_eq!((p.timelines.len(), p.active), (2, 1));
    assert_eq!((p.timeline().width, p.timeline().height), (1080, 1920));
    assert_eq!((p.timelines[0].width, p.timelines[0].height), (320, 180));
    // The picture fills the frame: its corners are not black.
    let mut r = yc_render::Renderer::new(1 << 26, std::sync::Arc::new(yc_render::Engine::processor()));
    let pic = r.render(&p, p.timeline(), 20, 270, 480);
    let lit = |x: usize, y: usize| pic.pixel(x, y)[..3].iter().any(|v| *v > 20);
    assert!((0..27).filter(|i| lit(i * 10, 3)).count() > 9 && (0..27).filter(|i| lit(i * 10, 476)).count() > 9);
}

#[test]
fn several_kinds_are_exported_together() {
    let mut u = Ui::edited();
    u.app().page = Page::Deliver;
    let out = dir().join(format!("kinds-{}", std::process::id()));
    std::fs::create_dir_all(&out).unwrap();
    (u.app().deliver.folder, u.app().deliver.name) = (out.clone(), "film".into());
    u.steps(3);
    u.h.get_by_label("Preset Podcast").click();
    u.steps(2);
    assert_eq!((u.app().deliver.format, u.app().deliver.loudness), (yc_render::Format::Mp3, -16.0));
    for k in ["Small File to Send", "Podcast"] {
        u.h.get_by_label(&format!("Tick {k}")).click();
        u.steps(2);
    }
    u.h.get_by_label("Export the Ticked Ones (2)").click();
    u.steps(3);
    u.wait("the exports", |a| a.busy_jobs() == 0);
    let m = yc_media::probe(&out.join("film - Small File to Send.mp4")).unwrap();
    assert_eq!((m.width, m.height), (1280, 720));
    assert!(out.join("film - Podcast.mp3").exists());
    let d = &u.app().deliver;
    assert_eq!((d.name.as_str(), d.format), ("film", yc_render::Format::Mp3));
    // What was set can be kept as a kind of its own.
    u.h.get_by_label("Keep These Settings").click();
    u.steps(2);
    assert_eq!(u.app().prefs.export_presets.len(), 1);
    std::fs::remove_dir_all(out).unwrap();
}

#[test]
fn folders_stars_and_missing_files() {
    let mut u = Ui::new();
    let d = dir().join(format!("moved-{}", std::process::id()));
    std::fs::create_dir_all(d.join("deep/er")).unwrap();
    let (old, new) = (d.join("take.mp4"), d.join("deep/er/take.mp4"));
    std::fs::copy(media(), &old).unwrap();
    u.app().import(vec![old.clone()]);
    u.wait("import", |a| !a.doc.project().media.is_empty());
    let id = u.app().doc.project().media[0].id;
    u.app().pool_pick = vec![id];
    u.steps(2);
    u.h.get_by_label("New folder").click();
    u.steps(3);
    assert_eq!(u.app().dialog, Some(Dialog::Folder { old: "Folder".into(), new: "Folder".into() }));
    u.app().dialog = Some(Dialog::Folder { old: "Folder".into(), new: "Takes".into() });
    u.steps(2);
    u.h.get_by_label("Rename").click();
    u.steps(3);
    assert_eq!(u.app().doc.project().media[0].bin, "Takes");
    u.h.get_by_label("Folder Takes").click();
    u.steps(3);
    u.h.get_by_label("take.mp4");
    // The file goes somewhere else and is found again, in its folder as before.
    std::fs::rename(&old, &new).unwrap();
    u.app().find_missing(d.clone());
    u.wait("the file", |a| a.jobs.is_empty());
    let m = u.app().doc.project().media[0].clone();
    assert_eq!((m.path.file_name(), m.path.exists(), m.bin.as_str()), (new.file_name(), true, "Takes"));
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn an_empty_film_offers_its_first_steps() {
    let mut u = Ui::new();
    u.h.get_by_label("Import Media");
    u.h.get_by_label("Shape 9:16").click();
    u.steps(3);
    assert_eq!((u.app().t().width, u.app().t().height), (1080, 1920));
    // The first clip brings its rate, and the chosen shape stays.
    u.import();
    let id = u.app().doc.project().media[0].id;
    u.app().place(vec![(id, None)], edit::SourceEdit::Append, None);
    u.steps(3);
    let t = u.app().t();
    assert_eq!((t.width, t.height, t.fps), (1080, 1920, Rational::new(25, 1)));
}

#[test]
fn quick_speed_and_colour_in_the_inspector() {
    let mut u = Ui::edited();
    u.app().go(10);
    let p = u.at(V1, 20.0, 0.5);
    u.click(p, NO);
    u.h.get_by_label("Speed").click();
    u.steps(3);
    u.h.get_by_label("2×").click();
    u.steps(3);
    assert_eq!((u.layout(V1)[0], u.layout(A1)[0]), ((0, 50), (0, 50)));
    u.h.get_by_label("Color").click();
    u.steps(3);
    // A slider pulled to the right, as one step.
    let s = u.h.get_by_label("Contrast slider").rect();
    u.drag(s.center(), s.right_center() - vec2(8.0, 0.0));
    let c = u.app().t().video[0].clips[0].grade.nodes[0].params.at(ParamId::Contrast, 0);
    assert!(c > 1.5, "{c}");
    assert_eq!(u.app().doc.undo_name(), Some("Change Contrast"));
    u.key(Key::Z, Modifiers::COMMAND);
    assert!(u.app().t().video[0].clips[0].grade.nodes.first().is_none_or(|n| n.params.at(ParamId::Contrast, 0) == 1.0));
}

#[test]
fn clips_are_swapped_fitted_and_overwritten() {
    let mut u = Ui::edited();
    let ids: Vec<Id> = u.app().t().video[0].clips.iter().map(|c| c.id).collect();
    u.app().pick = Pick::Clips(vec![ids[0]]);
    u.app().run("swap-right");
    let order = |u: &mut Ui| u.app().t().video[0].clips.iter().map(|c| c.id).collect::<Vec<_>>();
    assert_eq!(order(&mut u), [ids[1], ids[0]]);
    // The sound went along.
    let starts = |u: &mut Ui, r: TrackRef| u.app().t().track(r).unwrap().clips.iter().map(|c| c.source_in_us).collect::<Vec<_>>();
    assert_eq!(starts(&mut u, V1), starts(&mut u, A1));
    u.app().run("swap-left");
    assert_eq!(order(&mut u), ids);

    // 50 frames between the marks take all of the media, which runs faster for it.
    let id = u.app().doc.project().media[0].id;
    u.app().source = None;
    u.app().pool_pick = vec![id];
    u.app().edit("Marks", |t| {
        (t.mark_in, t.mark_out) = (Some(100), Some(150));
        Ok(())
    });
    u.app().run("fit-to-fill");
    assert_eq!(u.layout(V1), [(0, 100), (100, 150), (150, 200)]);
    assert!(u.app().t().video[0].clips[1].speed > 1.5);

    // A take in place of another one: what follows moves up to its end.
    u.app().edit("Marks", |t| {
        (t.mark_in, t.mark_out) = (None, None);
        Ok(())
    });
    u.app().go(120);
    let n = u.app().doc.project().media[0].duration_us;
    let whole = u.app().t().fps.us_to_frames_round(n);
    u.app().run("ripple-overwrite");
    assert_eq!(u.layout(V1), [(0, 100), (100, 100 + whole), (100 + whole, 150 + whole)]);
}

// ---- faults that were found once ------------------------------------------------------------

impl Ui {
    /// A window with files of its own in a folder.
    fn with_files(d: &std::path::Path) -> Self {
        let d = d.to_path_buf();
        let h = Harness::builder().with_size(vec2(1400.0, 860.0)).allow_missing_glyphs().build_ui_state(
            move |ui, app: &mut Option<App>| {
                let app = app.get_or_insert_with(|| {
                    let mut a = App::with_data(ui.ctx(), AudioOut::silent(), Some(d.clone()));
                    a.prefs.autosave_seconds = 0;
                    a
                });
                crate::ui::show(app, ui);
            },
            None,
        );
        let mut u = Self { h };
        u.steps(3);
        u
    }

    fn marker(&mut self, f: i64) {
        self.app().edit("Marker", |t| {
            t.toggle_marker(f, [255, 0, 0]);
            Ok(())
        });
    }

    fn markers(&mut self) -> Vec<i64> {
        self.app().t().markers.iter().map(|m| m.frame).collect()
    }

    fn told(&mut self) -> String {
        self.app().status.as_ref().map(|s| s.0.clone()).unwrap_or_default()
    }

    fn idle(&mut self) {
        self.wait("the jobs", |a| a.jobs.iter().all(|j| !j.is_running()));
        self.steps(2);
    }
}

/// A crash, then a start with a project: the work that was left is still there to be taken.
#[test]
fn work_survives_a_crash_and_a_start_with_a_project() {
    let d = dir().join(format!("crash-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let kept = |d: &PathBuf| std::fs::read_dir(d.join("recovery")).unwrap().flatten().filter(|e| e.path().extension().is_some_and(|x| x == PROJECT_EXT)).count();
    let film = d.join("film.yacut");
    Document::new(Project::new("film")).save(&film).unwrap();
    let mut a = Ui::with_files(&d);
    a.marker(11);
    // The setting has a lower limit of five seconds.
    std::thread::sleep(Duration::from_millis(5200));
    a.wait("the copy", |_| kept(&d) == 1);

    // A second window works beside the first and is closed: the first one's copy stays.
    let mut b = Ui::with_files(&d);
    assert_eq!(b.app().dialog, None);
    b.app().open(&film);
    b.marker(5);
    b.app().save(None);
    b.app().drop_recovery();
    drop(b);
    assert_eq!(kept(&d), 1);

    // The first one is gone without a word.
    drop(a);
    let mut c = Ui::with_files(&d);
    assert!(matches!(c.app().dialog, Some(Dialog::Recover(_))));
    c.app().open(&film);
    c.steps(3);
    assert_eq!((c.markers(), kept(&d)), (vec![5], 1));
    c.h.get_by_label("Recover").click();
    c.steps(3);
    assert_eq!(c.markers(), [11]);
    assert!(c.app().doc.is_modified());
    // Now it is this window's own work, and safe again.
    assert_eq!(kept(&d), 1);
    drop(c);
    let mut e = Ui::with_files(&d);
    assert!(matches!(e.app().dialog, Some(Dialog::Recover(_))));
    e.h.get_by_label("Discard").click();
    e.steps(3);
    assert_eq!((e.app().dialog.clone(), kept(&d)), (None, 0));
    drop(e);
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn a_swap_keeps_sound_under_its_picture() {
    let mut u = Ui::edited();
    let v: Vec<Id> = u.app().t().video[0].clips.iter().map(|c| c.id).collect();
    let (second, id) = (u.app().t().audio[0].clips[1].id, u.app().doc.project().media[0].id);
    u.app().edit("Delete", |t| t.delete(&[second]));
    u.app().place(vec![(id, Some((0, 2_000_000)))], edit::SourceEdit::Append, None);
    u.app().pick = Pick::Clips(vec![v[0]]);
    for (command, at) in [("swap-right", 100), ("swap-left", 0)] {
        u.app().run(command);
        let t = u.app().t().clone();
        t.check().unwrap();
        assert_eq!(t.clip(v[0]).unwrap().start, at);
        for c in t.video[0].clips.iter().filter(|c| c.link != 0) {
            let s = t.audio[0].clips.iter().find(|s| s.link == c.link).unwrap();
            assert_eq!((s.start, s.source_in_us), (c.start, c.source_in_us));
        }
    }
}

#[test]
fn captions_stay_over_their_words_when_pauses_go() {
    let f = sound("words", 12.0, |t| tone(t, 300.0, if t % 2.0 < 1.0 { 0.5 } else { 0.0005 }));
    let mut u = Ui::with_sound(&f);
    let cue = |a: i64, b: i64| subtitles::Cue { start_us: a * 1000, end_us: b * 1000, text: format!("{a}") };
    // Over the end of a word and the pause after it, over a word, in a pause, and at the end.
    u.app().edit("Captions", |t| t.add_captions(&[cue(500, 1800), cue(4200, 4800), cue(7300, 7700), cue(10_200, 10_900)], 0).map(|_| ()));
    let sound_at = |u: &mut Ui| {
        let t = u.app().t().clone();
        t.subtitle[0].clips.iter().map(|k| t.audio[0].clips.iter().find(|c| c.start <= k.start && k.start < c.end()).map(|c| t.fps.us_to_frames_round(c.source_us(k.start - c.start, t.fps)))).collect::<Vec<_>>()
    };
    let before = sound_at(&mut u);
    let a = u.app().t().audio[0].clips[0].id;
    u.app().pick = Pick::Clips(vec![a]);
    u.app().run("remove-pauses");
    u.wait("the pauses", |a| a.pauses.is_some());
    u.app().remove_pauses();
    u.app().t().check().unwrap();
    assert_eq!(u.layout(A1).len(), 5);
    assert_eq!(sound_at(&mut u), before);
    assert!(u.told().contains("1 stayed"), "{}", u.told());
    std::fs::remove_file(f).unwrap();
}

#[test]
fn speed_goes_to_all_chosen_clips() {
    let mut u = Ui::edited();
    let v: Vec<Id> = u.app().t().video[0].clips.iter().map(|c| c.id).collect();
    u.app().pick = Pick::Clips(v.clone());
    u.app().inspector_tab = 3;
    u.steps(3);
    let now = |u: &mut Ui| u.app().t().clips().map(|c| (c.speed, c.reverse)).collect::<Vec<_>>();
    u.h.get_by_label("2×").click();
    u.steps(3);
    assert_eq!(now(&mut u), [(2.0, false); 4]);
    assert_eq!((u.layout(V1), u.layout(A1)), (vec![(0, 50), (50, 100)], vec![(0, 50), (50, 100)]));
    u.h.get_by_label("Backwards").click();
    u.steps(3);
    assert_eq!(now(&mut u), [(2.0, true); 4]);
    u.key(Key::Z, Modifiers::COMMAND);
    u.key(Key::Z, Modifiers::COMMAND);
    assert_eq!((now(&mut u), u.layout(V1)), (vec![(1.0, false); 4], vec![(0, 100), (100, 200)]));
    // One alone stays one alone.
    u.app().pick = Pick::Clips(vec![v[0]]);
    u.steps(3);
    u.h.get_by_label("0.5×").click();
    u.steps(3);
    assert_eq!(u.app().t().clip(v[1]).unwrap().speed, 1.0);
}

#[test]
fn a_keyframe_beside_the_clip_is_explained() {
    let mut u = Ui::edited();
    let id = u.app().t().video[0].clips[0].id;
    u.app().pick = Pick::Clips(vec![id]);
    u.app().go(150);
    u.steps(3);
    let before = u.app().doc.project().clone();
    u.h.get_by_label("Keyframe Rotation").click();
    u.steps(2);
    assert!(*before == **u.app().doc.project());
    assert_eq!(u.told(), crate::ui::widgets::KEY_BESIDE);
    u.app().go(50);
    u.steps(2);
    u.h.get_by_label("Keyframe Rotation").click();
    u.steps(2);
    assert!(u.app().t().clip(id).unwrap().params.get(ParamId::Rotation).key_at(50).is_some());
}

#[test]
fn high_peaks_are_told_when_loudness_is_evened_out() {
    let f = sound("peaks", 6.0, |t| tone(t, 997.0, if t % 1.0 < 0.005 { 0.95 } else { 0.005 }));
    let mut u = Ui::with_sound(&f);
    u.app().even_loudness(-16.0);
    u.idle();
    assert!(u.told().starts_with("1 clip only to -"), "{}", u.told());
    std::fs::remove_file(f).unwrap();
}

#[test]
fn noise_gets_no_beat_markers() {
    let f = sound("hiss", 12.0, |t| ((t * 48_000.0 * 12.9898).sin() * 43_758.547).fract() * 0.3);
    let mut u = Ui::with_sound(&f);
    u.app().run("find-beats");
    u.idle();
    assert!(!u.app().has_beats());
    assert!(u.told().contains("No steady beat"), "{}", u.told());
    std::fs::remove_file(f).unwrap();
}

/// No text of the interface is cut off in a window of the usual size, in neither language.
#[test]
fn the_texts_of_the_interface_fit() {
    use crate::ui::widgets::CUT;
    let mut u = Ui::edited();
    let id = u.app().t().video[0].clips[0].id;
    let mut cut = std::collections::BTreeSet::new();
    for language in [crate::prefs::Language::English, crate::prefs::Language::Nepali] {
        u.app().prefs.language = language;
        u.app().apply_prefs();
        u.steps(2);
        CUT.with_borrow_mut(|c| c.clear());
        for (page, _) in Page::ALL {
            u.app().page = page;
            for shelf in crate::prefs::Shelf::ALL {
                u.app().prefs.layout.shelf = shelf;
                u.steps(1);
            }
            for tab in 0..5 {
                let ids = u.app().with_links(&[id]);
                u.app().pick = Pick::Clips(ids);
                u.app().inspector_tab = tab;
                u.steps(1);
            }
            u.app().pick = Pick::None;
            u.steps(1);
        }
        cut.extend(CUT.with_borrow(|c| c.clone()).into_iter().filter(|t| crate::lang::is_own(t)));
    }
    u.app().prefs.language = crate::prefs::Language::English;
    u.app().apply_prefs();
    assert!(cut.is_empty(), "{cut:#?}");
}

/// "Pitch Follows" in Nepali was cut off on Windows, whose letters are wider. It has to leave
/// room for that in the 88 points a name in the inspector gets, whatever fonts are here.
#[test]
fn pitch_follows_fits_with_wider_letters() {
    let u = Ui::new();
    crate::lang::choose(crate::prefs::Language::Nepali);
    let text = crate::lang::tr("Pitch Follows").to_string();
    crate::lang::choose(crate::prefs::Language::English);
    assert_ne!(text, "Pitch Follows");
    let font = eframe::egui::FontId::proportional(12.0);
    let width = u.h.ctx.fonts_mut(|f| f.layout_no_wrap(text, font, eframe::egui::Color32::WHITE).size().x);
    assert!(width * 1.25 < 88.0, "{width}");
}
