// SPDX-License-Identifier: GPL-3.0-or-later
//! The node graphs and clip masks of Kinoklip projects. There y runs upwards and angles against
//! the clock; masks count in parts of the frame's width, here in picture heights.

use super::kinoklip::{color, effect_kind, on, scaled, text, value, values};
use super::*;
use crate::comp::{Comp, CompNode, NodeKind, Port};
use crate::effects::EffectKind;
use crate::path::{AnimPath, PathPoint};
use crate::Anim;
use serde_json::Value;

/// What a node needs to know about its surroundings.
struct Frame {
    w: f64,
    h: f64,
}

fn changed(a: Anim, f: impl Fn(f64) -> f64) -> Anim {
    let mut a = a;
    a.base = f(a.base);
    a.keys.iter_mut().for_each(|k| k.value = f(k.value));
    a
}

fn put(n: &mut CompNode, label: &str, a: Option<Anim>) {
    let (Some(a), Some(i)) = (a, n.index_of(label)) else { return };
    let p = &n.kind.params()[i];
    n.values[i] = changed(a, |v| v.clamp(p.min, p.max));
}

fn flag(n: &mut CompNode, label: &str, v: &Value) {
    if let (Some(b), Some(i)) = (v.as_bool(), n.index_of(label)) {
        n.values[i] = Anim::new(b as u8 as f64);
    }
}

fn paint(n: &mut CompNode, label: &str, v: &Value) {
    if let (Some(c), Some(i)) = (color(v), n.index_of(label)) {
        (0..3).for_each(|k| n.values[i + k] = Anim::new(c[k] as f64 / 255.0));
    }
}

/// A place: `x` as it is, `y` from the other side.
fn place(n: &mut CompNode, label: &str, set: &Value, x: &str, y: &str) {
    let Some(i) = n.index_of(label) else { return };
    if let Some(a) = value(set, x) {
        n.values[i] = a;
    }
    if let Some(a) = value(set, y) {
        n.values[i + 1] = changed(a, |v| 1.0 - v);
    }
}

fn path(v: &Value, h: f64) -> AnimPath {
    let points = |v: &Value| -> Vec<PathPoint> {
        v.as_array()
            .into_iter()
            .flatten()
            .map(|p| {
                let c = |i: usize| (p[i].as_f64().unwrap_or(0.0) / h) as f32;
                PathPoint { x: c(0), y: c(1), before: (c(2), c(3)), after: (c(4), c(5)) }
            })
            .collect()
    };
    let keys: Vec<(i64, Vec<PathPoint>)> =
        v["shapeKeys"].as_array().into_iter().flatten().map(|k| (k["frame"].as_i64().unwrap_or(0), points(&k["points"]))).collect();
    AnimPath { points: if keys.is_empty() { points(&v["points"]) } else { keys[0].1.clone() }, keys }
}

fn kind(id: &str) -> Option<NodeKind> {
    use NodeKind::*;
    if let Some(fx) = id.strip_prefix("fx:") {
        return effect_kind(fx).map(Fx);
    }
    Some(match id {
        "media_in" => MediaIn,
        "media_out" => MediaOut,
        "merge" => Merge,
        "dissolve" => Dissolve,
        "transform" => Transform,
        "crop" => Crop,
        "background" => Background,
        "text" => Text,
        "fast_noise" => Clouds,
        "rectangle_mask" => Rectangle,
        "ellipse_mask" => Ellipse,
        "polygon_mask" | "bezier_mask" | "bspline_mask" => Polygon,
        "matte_control" => Matte,
        "color_corrector" => Corrector,
        "brightness_contrast" => Brightness,
        "alpha_multiply" | "alpha_divide" => Premultiply,
        "time_speed" => TimeShift,
        "time_stretcher" => TimeStretch,
        "corner_positioner" => CornerPin,
        "tracker" => MatchMove,
        "image_plane_3d" => Picture3D,
        "shape_3d" => Shape3D,
        "text_3d" => Text3D,
        "merge_3d" => Merge3D,
        "duplicate_3d" => Repeat3D,
        "camera_3d" => Camera3D,
        "point_light" | "spot_light" => PointLight,
        "directional_light" => SunLight,
        "ambient_light" => AmbientLight,
        "renderer_3d" => Render3D,
        "soft_glow" => Fx(EffectKind::Glow),
        "letterbox" => Fx(EffectKind::Letterbox),
        _ => return None,
    })
}

/// Which input a port of theirs is.
fn input(k: NodeKind, port: &str) -> Option<usize> {
    let mask = k.inputs().iter().position(|i| i.1 == Port::Mask);
    match (k, port) {
        (NodeKind::Matte, "garbage" | "garbage_matte") => Some(1),
        (NodeKind::Matte, "solid" | "solid_matte") => Some(2),
        (NodeKind::Matte, "mask") => None,
        (_, "mask") => mask,
        (_, "background" | "input" | "texture" | "source") => Some(0),
        (_, "foreground" | "image2") => Some(1),
        (_, p) => p.strip_prefix("scene").and_then(|n| n.parse::<usize>().ok()).map(|n| n - 1),
    }
    .filter(|i| *i < k.inputs().len())
}

pub fn graph(d: &mut Desk, v: &Value, t: &Timeline, media: &HashMap<String, Id>) -> Option<Comp> {
    let f = Frame { w: t.width.max(1) as f64, h: t.height.max(1) as f64 };
    let mut c = Comp { nodes: Vec::new(), next_id: 1 };
    let mut ids: HashMap<i64, Id> = HashMap::new();
    let list: Vec<&Value> = v["nodes"].as_array()?.iter().filter(|n| n["type"] != "group").collect();
    for n in &list {
        let id = text(n, "type");
        let at = |i: usize| n["pos"][i].as_f64().unwrap_or(0.0) as f32 * 44.0;
        let mut k = kind(&id).unwrap_or_else(|| {
            d.note(format!("The node “{}” is not known; its picture goes through", text(n, "name")));
            NodeKind::Router
        });
        if k == NodeKind::MediaOut && c.output().is_some() {
            continue;
        }
        let own = media.get(&text(n, "mediaId"));
        if k == NodeKind::MediaIn && own.is_some() {
            k = NodeKind::Clip;
        }
        let new = c.add(k, at(0), at(1));
        ids.insert(n["id"].as_i64().unwrap_or(0), new);
        let x = c.node_mut(new).unwrap();
        let name = text(n, "name");
        if !name.is_empty() {
            x.name = name;
        }
        x.enabled = on(n, "enabled", true);
        x.media = own.copied();
        settings(x, &id, n, &f);
    }
    for n in &list {
        let Some(to) = ids.get(&n["id"].as_i64().unwrap_or(0)) else { continue };
        for (port, link) in n["inputs"].as_object().into_iter().flatten() {
            let from = link[0].as_i64().and_then(|i| ids.get(&i));
            let k = c.node(*to)?.kind;
            if let (Some(from), Some(i)) = (from, input(k, port)) {
                let _ = c.connect(*from, *to, i);
            }
        }
    }
    for n in v["notes"].as_array().into_iter().flatten() {
        let id = c.add(NodeKind::Note, n["pos"][0].as_f64().unwrap_or(0.0) as f32 * 44.0, n["pos"][1].as_f64().unwrap_or(0.0) as f32 * 44.0);
        if let Some(t) = &mut c.node_mut(id)?.title {
            t.text = text(n, "text");
        }
    }
    c.repair();
    Some(c)
}

fn settings(x: &mut CompNode, id: &str, n: &Value, f: &Frame) {
    let (p, s) = (&n["params"], &n["params"]["statics"]);
    let v = |k: &str| value(p, k);
    let back = |k: &str| v(k).map(|a| scaled(a, -1.0));
    let choose = |x: &mut CompNode, label: &str, names: &[&str], v: &Value| {
        if let (Some(k), Some(i)) = (v.as_str().and_then(|v| names.iter().position(|n| *n == v)), x.index_of(label)) {
            x.values[i] = Anim::new(k as f64);
        }
    };
    let aspect = f.w / f.h;
    match x.kind {
        NodeKind::Fx(k) => {
            values(k.params(), &mut x.values, p);
            if id == "letterbox" {
                put(x, "Aspect", v("targetAspect"));
            }
        }
        NodeKind::Merge => {
            place(x, "Center", p, "centerX", "centerY");
            put(x, "Size", v("size"));
            put(x, "Angle", back("angle"));
            put(x, "Opacity", v("opacity"));
            if let Some(b) = s["blendMode"].as_str().and_then(|m| BlendMode::ALL.iter().position(|b| super::kinoklip::plain(b.label()) == super::kinoklip::plain(m))) {
                x.values[0] = Anim::new(b as f64);
            }
            choose(x, "Operator", &["over", "in", "held_out", "atop", "xor"], &s["operation"]);
        }
        NodeKind::Dissolve => put(x, "Mix", v("mix").or(Some(Anim::new(0.0)))),
        NodeKind::Transform => {
            place(x, "Center", p, "centerX", "centerY");
            place(x, "Pivot", p, "pivotX", "pivotY");
            put(x, "Size", v("size"));
            put(x, "Aspect", v("aspect"));
            put(x, "Angle", back("angle"));
            flag(x, "Flip Horizontally", &s["flipH"]);
            flag(x, "Flip Vertically", &s["flipV"]);
            flag(x, "Motion Blur", &s["motionBlur"]);
            put(x, "Shutter", v("shutterAngle"));
            choose(x, "Edges", &["canvas", "wrap", "mirror", "duplicate"], &s["edges"]);
        }
        NodeKind::Crop => {
            for (k, l, by) in [("left", "Left", f.w), ("right", "Right", f.w), ("top", "Top", f.h), ("bottom", "Bottom", f.h)] {
                put(x, l, v(k).map(|a| scaled(a, 1.0 / by)));
            }
        }
        NodeKind::Background => {
            choose(x, "Type", &["solid", "gradient", "four"], &s["mode"]);
            if s["mode"] == "four" {
                x.values[0] = Anim::new(1.0);
            }
            paint(x, "Color", &s["color"]);
            paint(x, "End Color", &s["color2"]);
            for (k, l) in [("color", "Alpha"), ("color2", "End Alpha")] {
                if let Some(c) = color(&s[k]) {
                    put(x, l, Some(Anim::new(c[3] as f64 / 255.0)));
                }
            }
            put(x, "Angle", back("gradientAngle").or(Some(Anim::new(0.0))));
        }
        NodeKind::Text | NodeKind::Text3D => {
            let t = x.title.get_or_insert_default();
            t.text = s["text"].as_str().unwrap_or("Custom Title").to_string();
            t.font = s["font"].as_str().filter(|f| *f != "Sans Serif").unwrap_or("").to_string();
            (t.bold, t.italic, t.shadow) = (on(s, "bold", false), on(s, "italic", false), on(s, "shadow", false));
            let base = |k: &str, d: f64| p["values"][k]["base"].as_f64().unwrap_or(d) as f32;
            t.size = base("fontSize", 96.0);
            t.color = color(&s["color"]).unwrap_or([255; 4]);
            t.outline = base("outlineWidth", 0.0);
            t.outline_color = color(&s["outlineColor"]).unwrap_or([0, 0, 0, 255]);
            (t.x, t.y) = (base("centerX", 0.5), 1.0 - base("centerY", 0.5));
            t.tracking = base("textTracking", 0.0) * 10.0;
            t.line_height = base("lineSpacing", 100.0) / 100.0 * 1.2;
            put(x, "Write On", v("writeOnEnd"));
        }
        NodeKind::Clouds => {
            put(x, "Detail", v("detail").or(Some(Anim::new(2.0))));
            put(x, "Contrast", v("contrast").or(Some(Anim::new(1.0))));
            put(x, "Speed", v("seethe").or(Some(Anim::new(0.0))));
            // Cells across the frame there, the size of one here.
            put(x, "Size", Some(changed(v("scale").unwrap_or(Anim::new(10.0)), |v| 1080.0 * aspect / v.max(0.1))));
            paint(x, "Low", &s["color"]);
            paint(x, "High", &s["color2"]);
        }
        NodeKind::Rectangle | NodeKind::Ellipse | NodeKind::Polygon => {
            place(x, "Center", p, "centerX", "centerY");
            put(x, "Angle", back("angle"));
            put(x, "Level", v("level"));
            put(x, "Soft Edge", v("softEdge").map(|a| scaled(a, aspect)));
            put(x, "Corner Radius", v("cornerRadius"));
            flag(x, "Invert", &s["invert"]);
            if let Some(m) = s["paintMode"].as_str() {
                let k = match m {
                    "subtract" => 1.0,
                    "minimum" | "multiply" => 2.0,
                    "replace" | "copy" => 3.0,
                    _ => 0.0,
                };
                put(x, "Combine", Some(Anim::new(k)));
            }
            if x.kind == NodeKind::Polygon {
                x.path = Some(path(n, f.h));
                put(x, "Size", v("size"));
            } else {
                let by = p["values"]["size"]["base"].as_f64().unwrap_or(1.0);
                put(x, "Width", Some(scaled(v("width").unwrap_or(Anim::new(0.5)), aspect * by)));
                put(x, "Height", Some(scaled(v("height").unwrap_or(Anim::new(0.5)), by)));
            }
        }
        NodeKind::Corrector => {
            for (k, l) in [("lift", "Lift"), ("gamma", "Gamma"), ("gain", "Gain"), ("saturation", "Saturation")] {
                put(x, l, v(k));
            }
        }
        NodeKind::Brightness => {
            put(x, "Brightness", v("bcBrightness").or(v("brightness")));
            put(x, "Contrast", v("bcContrast").or(v("contrast")).map(|a| changed(a, |v| 1.0 + v)));
            put(x, "Gamma", v("bcGamma").or(v("gamma")));
        }
        NodeKind::Premultiply => put(x, "Operation", Some(Anim::new((id == "alpha_divide") as u8 as f64))),
        NodeKind::TimeShift => {
            put(x, "Speed", v("timeSpeed"));
            put(x, "Delay", v("timeDelay"));
        }
        NodeKind::TimeStretch => put(x, "Source Frame", v("sourceTime")),
        NodeKind::CornerPin => {
            for (i, l) in ["Top Left", "Top Right", "Bottom Right", "Bottom Left"].iter().enumerate() {
                place(x, l, p, &format!("corner{}X", i + 1), &format!("corner{}Y", i + 1));
            }
        }
        NodeKind::MatchMove => {
            // The track there is the movement of its centre.
            let (Some(a), Some(b)) = (v("centerX"), v("centerY")) else { return };
            let i = x.index_of("Pattern").unwrap();
            let first = a.keys.first().map_or(0, |k| k.frame);
            (x.values[i], x.values[i + 1]) = (Anim::new(a.at(first)), Anim::new(1.0 - b.at(first)));
            if s["trackMode"] == "stabilize" {
                x.values[0] = Anim::new(1.0);
            }
            if let Some(last) = a.keys.last() {
                let origin = ((a.at(first) - 0.5) * aspect, 0.5 - b.at(first));
                let steps = (first..=last.frame)
                    .map(|f| crate::Step { x: ((a.at(f) - a.at(first)) * aspect) as f32, y: (b.at(first) - b.at(f)) as f32, ..Default::default() })
                    .collect();
                x.track = Some(Arc::new(crate::Motion { first, steps, origin: (origin.0 as f32, origin.1 as f32) }));
            }
        }
        _ => space(x, p, s, aspect),
    }
}

/// Nodes in space. There the frame is one unit wide, here one unit high.
fn space(x: &mut CompNode, p: &Value, s: &Value, aspect: f64) {
    let v = |k: &str| value(p, k);
    for (k, l) in [("translateX", "X"), ("translateY", "Y"), ("translateZ", "Z"), ("offsetX3d", "Step X"), ("offsetY3d", "Step Y"), ("offsetZ3d", "Step Z")] {
        put(x, l, v(k).map(|a| scaled(a, aspect)));
    }
    for (k, l) in [
        ("rotateX", "Rotate X"), ("rotateY", "Rotate Y"), ("rotateZ", "Rotate Z"), ("opacity", "Opacity"), ("specular", "Shine"), ("shininess", "Shine Size"),
        ("intensity", "Intensity"), ("copies3d", "Copies"), ("stepRotateX", "Turn X"), ("stepRotateY", "Turn Y"), ("stepRotateZ", "Turn Z"), ("stepScale", "Size per Copy"),
    ] {
        put(x, l, v(k));
    }
    paint(x, "Color", if s["lightColor"].is_null() { &s["color"] } else { &s["lightColor"] });
    match x.kind {
        // A plane there is as wide as the frame at size 1, which it is here as well.
        NodeKind::Picture3D | NodeKind::Merge3D => put(x, "Size", v("size")),
        NodeKind::Shape3D => {
            put(x, "Size", Some(scaled(v("size").unwrap_or(Anim::new(1.0)), aspect)));
            if let Some(i) = s["shape"].as_str().and_then(|n| ["plane", "cube", "sphere", "cylinder", "cone", "torus"].iter().position(|s| *s == n)) {
                put(x, "Shape", Some(Anim::new(i as f64)));
            }
        }
        NodeKind::Camera3D => {
            put(x, "Z", Some(scaled(v("translateZ").unwrap_or(Anim::new(25.0 / 18.0)), aspect)));
            // Across there, upright here.
            let upright = |a: f64| (2.0 * ((a.to_radians() / 2.0).tan() / aspect).atan()).to_degrees();
            put(x, "Angle of View", Some(changed(v("angleOfView").unwrap_or(Anim::new(39.6)), upright)));
        }
        _ => {}
    }
}

/// The masks of a clip as a graph that lets its picture through where they are. `size` is that
/// of the clip's own picture.
pub fn masks(d: &mut Desk, v: &Value, size: (u32, u32), graph: Option<Comp>) -> Option<Comp> {
    let (w, h) = (size.0.max(1) as f64, size.1.max(1) as f64);
    let list: Vec<&Value> = v.as_array()?.iter().filter(|m| on(m, "enabled", true) && on(m, "closed", true)).collect();
    if list.is_empty() {
        return graph;
    }
    let mut c = graph.unwrap_or_else(|| Comp::for_clip(true));
    let last = c.last()?;
    // A Merge without a background keeps only what its mask lets through.
    let cut = c.add_after(last, NodeKind::Merge);
    c.connect(last, cut, 1).ok()?;
    let n = c.node_mut(cut)?;
    (n.name, n.inputs[0]) = ("Masks".into(), None);
    let (x, y) = (n.x, n.y);
    let mut before = None;
    for (i, m) in list.iter().enumerate() {
        let kind = match m["shape"].as_str() {
            Some("ellipse") => NodeKind::Ellipse,
            Some("polygon" | "bezier" | "freehand") => NodeKind::Polygon,
            _ => NodeKind::Rectangle,
        };
        let id = c.add(kind, x - 150.0 * (list.len() - i) as f32, y + 100.0);
        let n = c.node_mut(id)?;
        let p = &m["params"];
        let v = |k: &str| value(p, k);
        put(n, "Center", v("posX").map(|a| changed(a, |v| 0.5 + v / w)));
        n.values[1] = changed(v("posY").unwrap_or_default(), |v| 0.5 + v / h);
        put(n, "Angle", v("rotation"));
        put(n, "Level", v("opacity").map(|a| scaled(a, 0.01)));
        let scale = |k: &str| p["values"][k]["base"].as_f64().unwrap_or(1.0);
        put(n, "Width", v("width").map(|a| scaled(a, scale("scaleX") / h)));
        put(n, "Height", v("height").map(|a| scaled(a, scale("scaleY") / h)));
        let soft = |k: &str| p["values"][k]["base"].as_f64().unwrap_or(0.0);
        put(n, "Soft Edge", Some(Anim::new((soft("featherIn") + soft("featherOut")) / h)));
        flag(n, "Invert", &m["invert"]);
        let how = match m["mode"].as_str() {
            Some("subtract") => 1.0,
            Some("intersect") => 2.0,
            Some("difference") => {
                d.note("Masks that make a difference are added up");
                0.0
            }
            _ => 0.0,
        };
        put(n, "Combine", Some(Anim::new(how)));
        if kind == NodeKind::Polygon {
            n.path = Some(path(m, h));
            put(n, "Size", Some(Anim::new(scale("scaleX"))));
        }
        if how == 1.0 && before.is_none() {
            // The first one cuts a hole into the whole picture.
            put(n, "Combine", Some(Anim::new(0.0)));
            let i = n.index_of("Invert")?;
            n.values[i].base = 1.0 - n.values[i].base;
        }
        if let Some(b) = before {
            c.connect(b, id, 0).ok()?;
        }
        before = Some(id);
    }
    c.connect(before?, cut, 2).ok()?;
    Some(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn graphs_and_masks_come_along() {
        let json = r##"{"formatVersion": 40, "project": {"width": 1920, "height": 1080, "fps": {"num": 25, "den": 1}},
          "mediaPool": {"items": [{"id": "a", "path": "/m/a.mp4", "name": "a.mp4", "info": {"hasVideo": true, "width": 1920, "height": 1080, "durationUs": 9000000, "frameRate": {"num": 25, "den": 1}}},
            {"id": "b", "path": "/m/b.mp4", "name": "b.mp4", "info": {"hasVideo": true, "width": 1920, "height": 1080, "durationUs": 9000000, "frameRate": {"num": 25, "den": 1}}}]},
          "timelines": [{"uid": 1, "name": "T", "videoTracks": [{"id": 1, "clips": [{"kind": "media", "mediaId": "a", "name": "a", "start": 0, "duration": 100, "sourceDurationUs": 9000000,
            "masks": [{"id": 1, "shape": "ellipse", "mode": "add", "params": {"values": {"posX": {"base": 192}, "width": {"base": 540}, "height": {"base": 270}, "featherIn": {"base": 54}}}},
                      {"id": 2, "shape": "rectangle", "mode": "subtract", "invert": true, "params": {"values": {"width": {"base": 100}, "height": {"base": 100}}}}],
            "composition": {"mediaOut": 4, "nodes": [
              {"id": 1, "type": "media_in", "name": "MediaIn1", "pos": [0, 0]},
              {"id": 2, "type": "merge", "name": "Merge1", "pos": [5, 0], "inputs": {"background": [1, 0], "foreground": [3, 0], "mask": [6, 0]},
               "params": {"values": {"centerX": {"base": 0.25}, "centerY": {"base": 0.75}, "size": {"base": 0.5}, "angle": {"base": 30}, "opacity": {"base": 0.8}}, "statics": {"blendMode": "screen"}}},
              {"id": 3, "type": "media_in", "name": "MediaIn2", "pos": [0, 3], "mediaId": "b"},
              {"id": 4, "type": "media_out", "name": "MediaOut1", "pos": [15, 0], "inputs": {"input": [5, 0]}},
              {"id": 5, "type": "fx:gaussian_blur", "name": "Blur1", "pos": [10, 0], "inputs": {"input": [7, 0]}, "params": {"values": {"radius": {"base": 20}}}},
              {"id": 6, "type": "ellipse_mask", "name": "Ellipse1", "pos": [5, 3], "params": {"values": {"width": {"base": 0.5}, "height": {"base": 0.5}, "softEdge": {"base": 0.1}}}},
              {"id": 7, "type": "shadertoy_like", "name": "Odd", "pos": [7, 0], "inputs": {"input": [2, 0]}}
            ], "notes": [{"id": 9, "pos": [1, 1], "text": "hello"}]}}]}]}]}"##;
        let mut p = Project::new("x");
        let r = super::super::read(Format::Kinoklip, json, &mut p, &HashMap::new()).unwrap();
        assert_eq!(r.notes.len(), 1, "{:?}", r.notes);
        let t = p.timeline_by_id(r.timelines[0]).unwrap();
        let c = t.video[0].clips[0].comp.clone().expect("a graph");
        let find = |n: &str| c.nodes.iter().find(|x| x.name == n).unwrap_or_else(|| panic!("{n}"));
        let merge = find("Merge1");
        assert_eq!((merge.get("Center", 0), merge.at(4, 0), merge.get("Size", 0), merge.get("Angle", 0)), (0.25, 0.25, 0.5, -30.0));
        assert_eq!(BlendMode::ALL[merge.at(0, 0) as usize], BlendMode::Screen);
        let two = find("MediaIn2");
        assert_eq!((two.kind, p.media_item(two.media.unwrap()).unwrap().name.as_str()), (NodeKind::Clip, "b.mp4"));
        assert_eq!(merge.inputs, [Some(find("MediaIn1").id), Some(two.id), Some(find("Ellipse1").id)]);
        let ring = find("Ellipse1");
        assert!((ring.get("Width", 0) - 0.5 * 16.0 / 9.0).abs() < 1e-9 && (ring.get("Soft Edge", 0) - 1.6 / 9.0).abs() < 1e-9);
        // The unknown node lets its picture through, the blur behind it gets it.
        let odd = find("Odd");
        assert_eq!((odd.kind, odd.inputs[0], find("Blur1").inputs[0]), (NodeKind::Router, Some(merge.id), Some(odd.id)));
        assert_eq!(find("Blur1").get("Radius", 0), 20.0);
        // The masks come last: an ellipse without a hole that is everything but a square.
        let cut = find("Masks");
        assert_eq!((c.last(), cut.inputs[0], cut.inputs[1]), (Some(cut.id), None, Some(find("Blur1").id)));
        let hole = c.node(cut.inputs[2].unwrap()).unwrap();
        assert_eq!((hole.kind, hole.get("Combine", 0), hole.get("Invert", 0)), (NodeKind::Rectangle, 1.0, 1.0));
        let oval = c.node(hole.inputs[0].unwrap()).unwrap();
        assert_eq!((oval.get("Center", 0), oval.at(1, 0), oval.get("Width", 0), oval.get("Soft Edge", 0)), (0.6, 0.5, 0.5, 0.05));
        assert!(c.nodes.iter().any(|n| n.kind == NodeKind::Note));
    }
}
