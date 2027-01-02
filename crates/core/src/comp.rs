// SPDX-License-Identifier: GPL-3.0-or-later
//! Node graphs of the Compositing page. A graph starts from the clip's own picture (or from
//! nothing) and ends in its output node.

use crate::anim::Anim;
use crate::effects::{angle, defaults, list, n, on, part, pick, repair_values, Control, EffectKind, EffectParam};
use crate::model::{Curves, Id, Title};
use crate::path::{AnimPath, Motion, PathPoint};
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// What travels along a wire.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Port {
    Image,
    /// An image of which only the alpha counts.
    Mask,
    /// Things standing in 3D space.
    Scene,
    None,
}

impl Port {
    pub fn accepts(self, from: Port) -> bool {
        match self {
            Port::Image | Port::Mask => matches!(from, Port::Image | Port::Mask),
            Port::Scene => from == Port::Scene,
            Port::None => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NodeGroup {
    Source,
    Composite,
    Transform,
    Color,
    Mask,
    Scene,
    Tools,
}

impl NodeGroup {
    pub const ALL: [NodeGroup; 7] = [
        NodeGroup::Source,
        NodeGroup::Composite,
        NodeGroup::Transform,
        NodeGroup::Color,
        NodeGroup::Mask,
        NodeGroup::Scene,
        NodeGroup::Tools,
    ];
    pub fn label(self) -> &'static str {
        match self {
            NodeGroup::Source => "Sources",
            NodeGroup::Composite => "Composite",
            NodeGroup::Transform => "Transform",
            NodeGroup::Color => "Color",
            NodeGroup::Mask => "Masks",
            NodeGroup::Scene => "3D",
            NodeGroup::Tools => "Tools",
        }
    }
}

type In = (&'static str, Port);

macro_rules! nodes {
    ($($id:ident $group:ident $label:literal $out:ident [$($in:expr),*] [$($p:tt)*];)*) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        pub enum NodeKind { $($id,)* Fx(EffectKind) }
        impl NodeKind {
            /// Every kind but the effects, which are nodes as well.
            pub const OWN: &'static [NodeKind] = &[$(NodeKind::$id),*];
            pub fn label(self) -> &'static str {
                match self { $(NodeKind::$id => $label,)* NodeKind::Fx(e) => e.label() }
            }
            /// `None` for effects: those have groups of their own.
            pub fn group(self) -> Option<NodeGroup> {
                match self { $(NodeKind::$id => Some(NodeGroup::$group),)* NodeKind::Fx(_) => None }
            }
            pub fn output(self) -> Port {
                match self { $(NodeKind::$id => Port::$out,)* NodeKind::Fx(_) => Port::Image }
            }
            pub fn inputs(self) -> &'static [In] {
                match self {
                    $(NodeKind::$id => { const I: &[In] = &[$($in),*]; I })*
                    NodeKind::Fx(_) => &[("Image", Port::Image), ("Mask", Port::Mask)],
                }
            }
            pub fn params(self) -> &'static [EffectParam] {
                match self {
                    $(NodeKind::$id => { const P: &[EffectParam] = list!($($p)*); P })*
                    NodeKind::Fx(e) => e.params(),
                }
            }
        }
    };
}

/// Names of the blend modes, in the order of `BlendMode::ALL`.
pub const BLENDS: &[&str] = &[
    "Normal", "Add", "Screen", "Lighten", "Multiply", "Darken", "Overlay", "Soft Light", "Difference",
    "Hard Light", "Color Dodge", "Color Burn", "Exclusion", "Subtract", "Hue", "Saturation", "Color", "Luminosity",
];
const EDGES: &[&str] = &["Clear", "Repeat", "Mirror", "Stretch"];
const COMBINE: &[&str] = &["Add", "Subtract", "Intersect", "Replace"];

nodes! {
    MediaIn Source "Media In" Image [] [n("Frame Offset", -10000.0, 10000.0, 0.0),];
    MediaOut Source "Media Out" None [("Image", Port::Image)] [];
    Clip Source "Clip" Image [] [n("Start Frame", -100000.0, 100000.0, 0.0), n("Speed", 0.0, 10.0, 1.0), on("Loop", false),];
    Background Source "Background" Image [] [pick("Type", &["Solid", "Linear", "Radial"]), color("Color", 0.0, 0.0, 0.0), n("Alpha", 0.0, 1.0, 1.0), color("End Color", 0.3, 0.35, 0.5), n("End Alpha", 0.0, 1.0, 1.0), angle("Angle", 90.0),];
    Clouds Source "Fast Noise" Image [] [n("Size", 10.0, 2000.0, 420.0), n("Detail", 1.0, 8.0, 5.0), n("Contrast", 0.1, 4.0, 1.4), n("Speed", 0.0, 5.0, 0.3), color("Low", 0.0, 0.0, 0.0), color("High", 1.0, 1.0, 1.0), on("Alpha from Noise", false),];
    Text Source "Text" Image [] [n("Write On", 0.0, 1.0, 1.0),];
    Particles Source "Particles" Image [("Picture", Port::Image)] [
        n("Per Second", 0.0, 2000.0, 60.0), n("Lifetime", 0.05, 30.0, 2.5), point("Emitter", 0.5, 0.75), n("Emitter Width", 0.0, 2.0, 0.1), n("Emitter Height", 0.0, 2.0, 0.02),
        angle("Direction", -90.0), n("Spread", 0.0, 360.0, 40.0), n("Speed", 0.0, 4.0, 0.45), n("Speed Variation", 0.0, 1.0, 0.4), n("Gravity", -4.0, 4.0, 0.25), n("Turbulence", 0.0, 2.0, 0.15), n("Drag", 0.0, 5.0, 0.2),
        n("Size", 0.5, 400.0, 14.0), n("Size at End", 0.0, 4.0, 0.3), n("Spin", -720.0, 720.0, 0.0), color("Color", 1.0, 0.75, 0.35), color("End Color", 0.9, 0.15, 0.05), n("Fade In", 0.0, 1.0, 0.05), n("Fade Out", 0.0, 1.0, 0.5),
        pick("Shape", &["Soft Dot", "Disc", "Square", "Star", "Streak", "Picture"]), pick("Blend", &["Add", "Normal"]), n("Seed", 0.0, 1000.0, 1.0),
    ];
    Merge Composite "Merge" Image [("Background", Port::Image), ("Foreground", Port::Image), ("Mask", Port::Mask)] [
        pick("Blend", BLENDS), pick("Operator", &["Over", "In", "Held Out", "Atop", "XOr"]), n("Opacity", 0.0, 1.0, 1.0), point("Center", 0.5, 0.5), n("Size", 0.0, 10.0, 1.0), angle("Angle", 0.0),
    ];
    Dissolve Composite "Dissolve" Image [("First", Port::Image), ("Second", Port::Image), ("Mask", Port::Mask)] [n("Mix", 0.0, 1.0, 0.5),];
    Channels Composite "Channel Booleans" Image [("Background", Port::Image), ("Foreground", Port::Image)] [
        pick("Red", &["Red BG", "Green BG", "Blue BG", "Alpha BG", "Red FG", "Green FG", "Blue FG", "Alpha FG", "Black", "White"]),
        source("Green", 1.0), source("Blue", 2.0), source("Alpha", 3.0),
    ];
    Matte Composite "Matte Control" Image [("Image", Port::Image), ("Garbage Matte", Port::Mask), ("Solid Matte", Port::Mask)] [
        n("Low", 0.0, 1.0, 0.0), n("High", 0.0, 1.0, 1.0), n("Shrink / Grow", -50.0, 50.0, 0.0), n("Blur", 0.0, 100.0, 0.0), n("Gamma", 0.1, 5.0, 1.0), on("Invert", false), on("Show Matte", false),
    ];
    Transform Transform "Transform" Image [("Image", Port::Image), ("Mask", Port::Mask)] [
        point("Center", 0.5, 0.5), n("Size", 0.0, 20.0, 1.0), n("Aspect", 0.1, 10.0, 1.0), angle("Angle", 0.0), point("Pivot", 0.5, 0.5), on("Flip Horizontally", false), on("Flip Vertically", false), pick("Edges", EDGES), on("Motion Blur", false), n("Shutter", 0.0, 720.0, 180.0), n("Samples", 2.0, 64.0, 12.0),
    ];
    Crop Transform "Crop" Image [("Image", Port::Image)] [n("Left", 0.0, 1.0, 0.0), n("Right", 0.0, 1.0, 0.0), n("Top", 0.0, 1.0, 0.0), n("Bottom", 0.0, 1.0, 0.0), n("Softness", 0.0, 0.5, 0.0),];
    MatchMove Transform "Tracker" Image [("Background", Port::Image), ("Foreground", Port::Image)] [
        pick("Operation", &["Match Move", "Stabilize"]), point("Pattern", 0.5, 0.5), n("Pattern Size", 0.01, 0.8, 0.12), on("Follow Size", true), on("Follow Angle", true), n("Smooth", 0.0, 60.0, 0.0),
    ];
    CornerPin Transform "Corner Positioner" Image [("Image", Port::Image)] [point("Top Left", 0.1, 0.1), point("Top Right", 0.9, 0.1), point("Bottom Right", 0.9, 0.9), point("Bottom Left", 0.1, 0.9),];
    TimeShift Transform "Time Speed" Image [("Image", Port::Image)] [n("Speed", -10.0, 10.0, 1.0), n("Delay", -10000.0, 10000.0, 0.0),];
    TimeStretch Transform "Time Stretcher" Image [("Image", Port::Image)] [n("Source Frame", -10000.0, 100000.0, 0.0),];
    Corrector Color "Color Corrector" Image [("Image", Port::Image), ("Mask", Port::Mask)] [
        n("Gain", 0.0, 5.0, 1.0), n("Lift", -1.0, 1.0, 0.0), n("Gamma", 0.1, 5.0, 1.0), n("Contrast", 0.0, 4.0, 1.0), n("Saturation", 0.0, 4.0, 1.0), angle("Hue", 0.0), color("Tint", 1.0, 1.0, 1.0), n("Tint Strength", 0.0, 1.0, 0.0),
    ];
    Brightness Color "Brightness / Contrast" Image [("Image", Port::Image), ("Mask", Port::Mask)] [n("Brightness", -1.0, 1.0, 0.0), n("Contrast", 0.0, 4.0, 1.0), n("Gamma", 0.1, 5.0, 1.0), n("Alpha", 0.0, 1.0, 1.0),];
    Curves Color "Color Curves" Image [("Image", Port::Image), ("Mask", Port::Mask)] [n("Mix", 0.0, 1.0, 1.0),];
    Premultiply Color "Alpha Multiply / Divide" Image [("Image", Port::Image)] [pick("Operation", &["Multiply", "Divide"]),];
    Ellipse Mask "Ellipse" Mask [("Mask", Port::Mask)] [point("Center", 0.5, 0.5), n("Width", 0.0, 4.0, 0.6), n("Height", 0.0, 4.0, 0.6), angle("Angle", 0.0), n("Soft Edge", 0.0, 1.0, 0.0), n("Level", 0.0, 1.0, 1.0), on("Invert", false), pick("Combine", COMBINE),];
    Rectangle Mask "Rectangle" Mask [("Mask", Port::Mask)] [point("Center", 0.5, 0.5), n("Width", 0.0, 4.0, 0.8), n("Height", 0.0, 4.0, 0.5), angle("Angle", 0.0), n("Soft Edge", 0.0, 1.0, 0.0), n("Level", 0.0, 1.0, 1.0), on("Invert", false), pick("Combine", COMBINE), n("Corner Radius", 0.0, 1.0, 0.0),];
    Polygon Mask "Polygon" Mask [("Mask", Port::Mask)] [point("Center", 0.5, 0.5), n("Size", 0.0, 10.0, 1.0), angle("Angle", 0.0), n("Soft Edge", 0.0, 1.0, 0.0), n("Level", 0.0, 1.0, 1.0), on("Invert", false), pick("Combine", COMBINE), n("Border", 0.0, 0.2, 0.0),];
    Wand Mask "Wand" Mask [("Image", Port::Image)] [point("Pick At", 0.5, 0.5), n("Range", 0.0, 1.0, 0.1), n("Soft Range", 0.0, 1.0, 0.05), on("Connected Only", true), n("Soft Edge", 0.0, 1.0, 0.0), on("Invert", false),];
    LumaMask Mask "Bitmap Mask" Mask [("Image", Port::Image)] [pick("Channel", &["Luminance", "Red", "Green", "Blue", "Alpha", "Saturation"]), n("Low", 0.0, 1.0, 0.0), n("High", 0.0, 1.0, 1.0), on("Invert", false),];
    Shape3D Scene "Shape 3D" Scene [("Picture", Port::Image)] [
        pick("Shape", &["Plane", "Cube", "Sphere", "Cylinder", "Cone", "Torus"]), n("X", -100.0, 100.0, 0.0), n("Y", -100.0, 100.0, 0.0), n("Z", -100.0, 100.0, 0.0), angle("Rotate X", 0.0), angle("Rotate Y", 0.0), angle("Rotate Z", 0.0), n("Size", 0.0, 100.0, 1.0),
        n("Width", 0.01, 100.0, 1.0), n("Height", 0.01, 100.0, 1.0), n("Depth", 0.01, 100.0, 1.0), color("Color", 0.75, 0.75, 0.78), n("Opacity", 0.0, 1.0, 1.0), n("Shine", 0.0, 1.0, 0.25), n("Shine Size", 1.0, 200.0, 30.0), on("Lit", true),
    ];
    Picture3D Scene "Image Plane 3D" Scene [("Picture", Port::Image)] [
        n("X", -100.0, 100.0, 0.0), n("Y", -100.0, 100.0, 0.0), n("Z", -100.0, 100.0, 0.0), angle("Rotate X", 0.0), angle("Rotate Y", 0.0), angle("Rotate Z", 0.0), n("Size", 0.0, 100.0, 1.0), n("Opacity", 0.0, 1.0, 1.0), on("Lit", false),
    ];
    Text3D Scene "Text 3D" Scene [] [
        n("X", -100.0, 100.0, 0.0), n("Y", -100.0, 100.0, 0.0), n("Z", -100.0, 100.0, 0.0), angle("Rotate X", 0.0), angle("Rotate Y", 0.0), angle("Rotate Z", 0.0), n("Size", 0.0, 100.0, 1.0), n("Depth", 0.0, 4.0, 0.15), color("Color", 0.92, 0.92, 0.95), color("Side Color", 0.45, 0.47, 0.55), n("Shine", 0.0, 1.0, 0.4), n("Shine Size", 1.0, 200.0, 40.0), on("Lit", true),
    ];
    Merge3D Scene "Merge 3D" Scene [("Scene 1", Port::Scene), ("Scene 2", Port::Scene), ("Scene 3", Port::Scene), ("Scene 4", Port::Scene), ("Scene 5", Port::Scene), ("Scene 6", Port::Scene)] [
        n("X", -100.0, 100.0, 0.0), n("Y", -100.0, 100.0, 0.0), n("Z", -100.0, 100.0, 0.0), angle("Rotate X", 0.0), angle("Rotate Y", 0.0), angle("Rotate Z", 0.0), n("Size", 0.0, 100.0, 1.0),
    ];
    Repeat3D Scene "Replicate 3D" Scene [("Scene", Port::Scene)] [n("Copies", 1.0, 200.0, 5.0), n("Step X", -20.0, 20.0, 1.2), n("Step Y", -20.0, 20.0, 0.0), n("Step Z", -20.0, 20.0, 0.0), angle("Turn X", 0.0), angle("Turn Y", 0.0), angle("Turn Z", 0.0), n("Size per Copy", 0.1, 4.0, 1.0),];
    Camera3D Scene "Camera 3D" Scene [("Scene", Port::Scene)] [n("X", -100.0, 100.0, 0.0), n("Y", -100.0, 100.0, 0.0), n("Z", -100.0, 100.0, 3.0), angle("Rotate X", 0.0), angle("Rotate Y", 0.0), angle("Rotate Z", 0.0), n("Angle of View", 1.0, 170.0, 40.0), on("Look at Target", false), n("Target X", -100.0, 100.0, 0.0), n("Target Y", -100.0, 100.0, 0.0), n("Target Z", -100.0, 100.0, 0.0),];
    PointLight Scene "Point Light" Scene [("Scene", Port::Scene)] [n("X", -100.0, 100.0, 2.0), n("Y", -100.0, 100.0, 2.0), n("Z", -100.0, 100.0, 3.0), color("Color", 1.0, 1.0, 1.0), n("Intensity", 0.0, 20.0, 1.0), n("Fall-off", 0.0, 2.0, 0.0),];
    SunLight Scene "Directional Light" Scene [("Scene", Port::Scene)] [angle("Rotate X", -40.0), angle("Rotate Y", 30.0), color("Color", 1.0, 1.0, 1.0), n("Intensity", 0.0, 20.0, 1.0),];
    AmbientLight Scene "Ambient Light" Scene [("Scene", Port::Scene)] [color("Color", 1.0, 1.0, 1.0), n("Intensity", 0.0, 10.0, 0.25),];
    Render3D Scene "Renderer 3D" Image [("Scene", Port::Scene)] [pick("Quality", &["Normal", "Smooth", "Smoothest"]), color("Background", 0.0, 0.0, 0.0), n("Background Alpha", 0.0, 1.0, 0.0), on("Wireframe", false), n("Depth Fog", 0.0, 1.0, 0.0),];
    Switch Tools "Switch" Image [("Input 1", Port::Image), ("Input 2", Port::Image), ("Input 3", Port::Image), ("Input 4", Port::Image)] [n("Input", 1.0, 4.0, 1.0),];
    Router Tools "Pipe Router" Image [("Image", Port::Image)] [];
    Expression Tools "Custom Tool" Image [("First", Port::Image), ("Second", Port::Image)] [n("n1", -100.0, 100.0, 0.0), n("n2", -100.0, 100.0, 0.0), n("n3", -100.0, 100.0, 0.0), n("n4", -100.0, 100.0, 0.0),];
    Paint Tools "Paint" Image [("Image", Port::Image)] [n("Opacity", 0.0, 1.0, 1.0),];
    Note Tools "Note" None [] [];
}

/// A channel choice of the Channel Booleans node.
const fn source(label: &'static str, default: f64) -> EffectParam {
    EffectParam {
        default,
        ..pick(label, &["Red BG", "Green BG", "Blue BG", "Alpha BG", "Red FG", "Green FG", "Blue FG", "Alpha FG", "Black", "White"])
    }
}

/// A brush stroke of the Paint node. Lengths are in picture heights.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    pub points: Vec<(f32, f32)>,
    pub size: f32,
    pub soft: f32,
    pub color: [f32; 4],
    pub kind: StrokeKind,
    /// Clone source, relative to the brush.
    #[serde(default)]
    pub offset: (f32, f32),
    /// Frames the stroke shows; `None` = all.
    #[serde(default)]
    pub frames: Option<(i64, i64)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StrokeKind {
    Paint,
    Erase,
    Clone,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CompNode {
    pub id: Id,
    pub kind: NodeKind,
    pub name: String,
    pub x: f32,
    pub y: f32,
    pub enabled: bool,
    /// The node each input is wired to.
    pub inputs: Vec<Option<Id>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<Anim>,
    /// Of Text, Text 3D and Note; Custom Tool keeps its four formulas here, line by line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<Box<Title>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<AnimPath>,
    /// Of the Clip node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<Id>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<Arc<Motion>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub curves: Option<Box<Curves>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub strokes: Vec<Stroke>,
}

impl CompNode {
    pub fn new(id: Id, kind: NodeKind, x: f32, y: f32) -> Self {
        let text = |s: &str| Some(Box::new(Title { text: s.into(), ..Title::default() }));
        Self {
            id,
            kind,
            name: kind.label().into(),
            x,
            y,
            enabled: true,
            inputs: vec![None; kind.inputs().len()],
            values: defaults(kind.params()),
            title: match kind {
                NodeKind::Text | NodeKind::Text3D => text("Text"),
                NodeKind::Note => text("Note"),
                NodeKind::Expression => text("r1\ng1\nb1\na1"),
                _ => None,
            },
            path: (kind == NodeKind::Polygon).then(|| AnimPath {
                points: [(-0.25, -0.2), (0.25, -0.2), (0.25, 0.2), (-0.25, 0.2)].map(|p| PathPoint::corner(p.0, p.1)).to_vec(),
                keys: Vec::new(),
            }),
            media: None,
            track: None,
            curves: (kind == NodeKind::Curves).then(Default::default),
            strokes: Vec::new(),
        }
    }

    pub fn at(&self, i: usize, frame: i64) -> f64 {
        self.values.get(i).map_or_else(|| self.kind.params()[i].default, |a| a.at(frame))
    }

    /// Value by its label; for nodes whose list is long.
    pub fn get(&self, label: &str, frame: i64) -> f64 {
        let i = self.kind.params().iter().position(|p| p.label == label);
        i.map_or(0.0, |i| self.at(i, frame))
    }

    pub fn index_of(&self, label: &str) -> Option<usize> {
        self.kind.params().iter().position(|p| p.label == label)
    }

    fn shift(&mut self, by: i64) {
        self.values.iter_mut().for_each(|v| v.shift(by));
        if let Some(p) = &mut self.path {
            p.shift(by);
        }
        if let Some(t) = &mut self.track {
            Arc::make_mut(t).first += by;
        }
        for s in &mut self.strokes {
            s.frames = s.frames.map(|(a, b)| (a + by, b + by));
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WireError {
    Loop,
    Kind,
    Missing,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Comp {
    pub nodes: Vec<CompNode>,
    pub next_id: Id,
}

impl Comp {
    /// The clip's picture straight to the output.
    pub fn for_clip(has_picture: bool) -> Self {
        let mut c = Self { nodes: Vec::new(), next_id: 1 };
        let first = c.add(if has_picture { NodeKind::MediaIn } else { NodeKind::Background }, 0.0, 0.0);
        let out = c.add(NodeKind::MediaOut, 360.0, 0.0);
        c.node_mut(out).unwrap().inputs[0] = Some(first);
        c
    }

    pub fn node(&self, id: Id) -> Option<&CompNode> {
        self.nodes.iter().find(|n| n.id == id)
    }

    pub fn node_mut(&mut self, id: Id) -> Option<&mut CompNode> {
        self.nodes.iter_mut().find(|n| n.id == id)
    }

    pub fn output(&self) -> Option<&CompNode> {
        self.nodes.iter().find(|n| n.kind == NodeKind::MediaOut)
    }

    /// Whether the graph leaves the clip's picture as it is.
    pub fn is_neutral(&self) -> bool {
        self.output()
            .and_then(|o| self.node(o.inputs[0]?))
            .is_some_and(|n| n.kind == NodeKind::MediaIn && n.at(0, 0) == 0.0 && !n.values[0].is_animated())
    }

    pub fn add(&mut self, kind: NodeKind, x: f32, y: f32) -> Id {
        let id = self.next_id.max(1);
        self.next_id = id + 1;
        let mut node = CompNode::new(id, kind, x, y);
        let same = self.nodes.iter().filter(|n| n.kind == kind).count();
        if same > 0 {
            node.name = format!("{} {}", kind.label(), same + 1);
        }
        self.nodes.push(node);
        id
    }

    fn depends(&self, node: Id, on: Id) -> bool {
        node == on
            || self.node(node).is_some_and(|n| n.inputs.iter().flatten().any(|i| self.depends(*i, on)))
    }

    pub fn connect(&mut self, from: Id, to: Id, input: usize) -> Result<(), WireError> {
        let out = self.node(from).ok_or(WireError::Missing)?.kind.output();
        let want = self.node(to).ok_or(WireError::Missing)?.kind.inputs().get(input).ok_or(WireError::Missing)?.1;
        if !want.accepts(out) {
            return Err(WireError::Kind);
        }
        if self.depends(from, to) {
            return Err(WireError::Loop);
        }
        self.node_mut(to).unwrap().inputs[input] = Some(from);
        Ok(())
    }

    /// Every wire that starts at a node: the node and input it ends at.
    pub fn users(&self, id: Id) -> Vec<(Id, usize)> {
        self.nodes
            .iter()
            .flat_map(|n| n.inputs.iter().enumerate().filter(move |i| *i.1 == Some(id)).map(|i| (n.id, i.0)))
            .collect()
    }

    /// The node whose result leaves the graph.
    pub fn last(&self) -> Option<Id> {
        self.output()?.inputs[0]
    }

    /// Gives a node a mask. One that is there already goes into the new one.
    fn add_mask(&mut self, to: Id, kind: NodeKind) -> Id {
        let Some(n) = self.node(to) else { return self.add(kind, 0.0, 0.0) };
        let (x, y) = (n.x, n.y);
        let input = n.kind.inputs().iter().position(|i| i.1 == Port::Mask);
        let old = input.and_then(|i| n.inputs[i]);
        let id = self.add(kind, x - 40.0 - if old.is_some() { 150.0 } else { 0.0 }, y + 90.0);
        if let Some(i) = input {
            if let Some(old) = old {
                // The chain goes on at its far end, so its order stays.
                let mut first = old;
                while let Some(n) = self.node(first).filter(|n| n.kind.inputs().first() == Some(&("Mask", Port::Mask))) {
                    match n.inputs[0] {
                        Some(b) => first = b,
                        None => break,
                    }
                }
                let _ = self.connect(id, first, 0);
            } else {
                let _ = self.connect(id, to, i);
            }
        }
        id
    }

    /// Adds something to a scene: into a free input of the Merge 3D it goes through, which is
    /// made when there is none.
    fn add_to_scene(&mut self, scene: Id, kind: NodeKind) -> Id {
        let is_merge = |c: &Self, id: Id| c.node(id).is_some_and(|n| n.kind == NodeKind::Merge3D);
        let mut join = if is_merge(self, scene) { Some(scene) } else { self.users(scene).into_iter().map(|u| u.0).find(|u| is_merge(self, *u)) };
        if join.is_some_and(|j| self.node(j).unwrap().inputs.iter().all(Option::is_some)) {
            join = None;
        }
        let join = join.unwrap_or_else(|| self.add_after(scene, NodeKind::Merge3D));
        let (x, y, free) = {
            let n = self.node(join).unwrap();
            (n.x, n.y, n.inputs.iter().position(Option::is_none).unwrap_or(0))
        };
        let id = self.add(kind, x - 150.0, y + 60.0 * free as f32);
        let _ = self.connect(id, join, free);
        id
    }

    /// A small scene with the picture of a node on a plane, a light and a camera, on its way to
    /// the output. Returns the plane, or the letters when there is no picture.
    pub fn add_scene(&mut self, from: Option<Id>) -> Id {
        let (x, y) = from.and_then(|f| self.node(f)).map_or((0.0, 0.0), |n| (n.x, n.y));
        let users = from.map(|f| self.users(f)).unwrap_or_default();
        let kind = if from.is_some() { NodeKind::Picture3D } else { NodeKind::Text3D };
        let plane = self.add(kind, x + 150.0, y + 60.0);
        if let Some(f) = from {
            let _ = self.connect(f, plane, 0);
        }
        let light = self.add(NodeKind::PointLight, x + 150.0, y + 120.0);
        let camera = self.add(NodeKind::Camera3D, x + 150.0, y + 180.0);
        let join = self.add(NodeKind::Merge3D, x + 300.0, y + 60.0);
        for (i, n) in [plane, light, camera].into_iter().enumerate() {
            let _ = self.connect(n, join, i);
        }
        let render = self.add(NodeKind::Render3D, x + 450.0, y);
        let _ = self.connect(join, render, 0);
        let mine = [plane, light, camera, join, render];
        let moved: Vec<Id> = self.nodes.iter().filter(|n| !mine.contains(&n.id) && n.x > x + 60.0 && (n.y - y).abs() < 40.0).map(|n| n.id).collect();
        for m in moved {
            self.node_mut(m).unwrap().x += 450.0;
        }
        for (to, i) in users {
            let _ = self.connect(render, to, i);
        }
        plane
    }

    /// Adds a node behind another one, into its wires. A second picture that comes in goes
    /// through a Merge, a mask into the node's mask, things in space into its scene.
    pub fn add_after(&mut self, after: Id, kind: NodeKind) -> Id {
        let Some(a) = self.node(after) else { return self.add(kind, 0.0, 0.0) };
        if a.kind == NodeKind::MediaOut {
            // Before the way out.
            let (x, y, last) = (a.x, a.y, a.inputs[0]);
            return match last {
                Some(l) => self.add_after(l, kind),
                None => {
                    let id = self.add(kind, x - 150.0, y);
                    let _ = self.connect(id, after, 0);
                    id
                }
            };
        }
        let (x, y, out) = (a.x, a.y, a.kind.output());
        if kind.output() == Port::Mask && out == Port::Image && kind.inputs()[0].1 == Port::Mask {
            return self.add_mask(after, kind);
        }
        if out == Port::Scene && kind.output() == Port::Scene && !kind.inputs().iter().any(|i| i.1 == Port::Scene) {
            return self.add_to_scene(after, kind);
        }
        let users = self.users(after);
        let input = kind.inputs().iter().position(|i| i.1.accepts(out));
        if let (Some(input), true) = (input, kind.output() != Port::None) {
            let id = self.add(kind, x + 150.0, y);
            // Make room for it.
            let moved: Vec<Id> = self.nodes.iter().filter(|n| n.id != id && n.x > x + 60.0 && (n.y - y).abs() < 40.0).map(|n| n.id).collect();
            for m in moved {
                self.node_mut(m).unwrap().x += 150.0;
            }
            let _ = self.connect(after, id, input);
            for (to, i) in users {
                let _ = self.connect(id, to, i);
            }
            return id;
        }
        if kind.output() == Port::Image && out == Port::Image {
            let id = self.add(kind, x, y + 90.0);
            let merge = self.add_after(after, NodeKind::Merge);
            let _ = self.connect(id, merge, 1);
            return id;
        }
        self.add(kind, x, y + 90.0)
    }

    /// Removes nodes; what they were fed goes on to what they fed.
    pub fn remove(&mut self, ids: &[Id]) {
        for id in ids {
            let Some(n) = self.node(*id).filter(|n| n.kind != NodeKind::MediaOut) else { continue };
            let feed = n.inputs.first().copied().flatten();
            for (to, i) in self.users(*id) {
                self.node_mut(to).unwrap().inputs[i] = None;
                if let Some(f) = feed {
                    let _ = self.connect(f, to, i);
                }
            }
            self.nodes.retain(|n| n.id != *id);
        }
    }

    /// Puts a node into a wire.
    pub fn insert_into(&mut self, node: Id, to: Id, input: usize) -> bool {
        let Some(from) = self.node(to).and_then(|n| n.inputs.get(input).copied().flatten()) else { return false };
        let Some(n) = self.node(node) else { return false };
        let out = self.node(from).map_or(Port::None, |f| f.kind.output());
        let Some(i) = n.kind.inputs().iter().position(|p| p.1.accepts(out)) else { return false };
        if from == node || to == node || n.kind.output() == Port::None {
            return false;
        }
        let before = self.clone();
        self.node_mut(to).unwrap().inputs[input] = None;
        if self.connect(from, node, i).is_ok() && self.connect(node, to, input).is_ok() {
            return true;
        }
        *self = before;
        false
    }

    /// Makes texts `k` times as large, for a frame of another shape: a Transform node goes behind
    /// every Text, and the camera of a scene with text in it sees more. Going back to the first
    /// shape undoes both; nothing gets larger than it was made.
    pub fn fit_text(&mut self, k: f64) {
        const NAME: &str = "Fit Text";
        let solid = self.nodes.iter().any(|n| n.kind == NodeKind::Text3D);
        let mut camera = false;
        for n in self.nodes.iter_mut().filter(|n| solid && n.kind == NodeKind::Camera3D) {
            camera = true;
            // How much it was widened already stands in its name.
            let (name, was) = n.name.split_once(" (fit ").map_or((n.name.clone(), 1.0), |(a, b)| (a.to_string(), b.trim_end_matches(')').parse().unwrap_or(1.0)));
            let now: f64 = if was * k > 0.999 { 1.0 } else { was * k };
            let Some(i) = n.index_of("Angle of View") else { continue };
            let wider = |f: f64| ((2.0 * ((f.to_radians() / 2.0).tan() * was / now).atan().to_degrees() * 1e9).round() / 1e9).clamp(1.0, 170.0);
            n.values[i].base = wider(n.values[i].base);
            n.values[i].keys.iter_mut().for_each(|x| x.value = wider(x.value));
            n.name = if now < 1.0 { format!("{name} (fit {now})") } else { name };
        }
        // A scene without a camera of its own gets smaller as a picture.
        let scene = |n: &CompNode| solid && !camera && n.kind == NodeKind::Render3D;
        let texts: Vec<Id> = self.nodes.iter().filter(|n| n.kind == NodeKind::Text || scene(n)).map(|n| n.id).collect();
        for id in texts {
            let users = self.users(id);
            let old = users.iter().map(|u| u.0).find(|u| self.node(*u).is_some_and(|n| n.name.starts_with(NAME)));
            let fit = match old {
                Some(f) => f,
                None if k < 0.999 && !users.is_empty() => {
                    let (x, y) = self.node(id).map_or((0.0, 0.0), |n| (n.x + 60.0, n.y + 60.0));
                    let f = self.add(NodeKind::Transform, x, y);
                    for (to, i) in users {
                        self.node_mut(to).unwrap().inputs[i] = Some(f);
                    }
                    let n = self.node_mut(f).unwrap();
                    (n.name, n.inputs[0]) = (NAME.into(), Some(id));
                    f
                }
                None => continue,
            };
            let n = self.node_mut(fit).unwrap();
            let Some(i) = n.index_of("Size") else { continue };
            let size = n.values[i].base * k;
            n.values[i].base = size.min(1.0);
            if size > 0.999 {
                self.remove(&[fit]);
            }
        }
    }

    /// Copies nodes with the wires among them.
    pub fn duplicate(&mut self, nodes: &[CompNode], dx: f32, dy: f32) -> Vec<Id> {
        let mut map = Vec::new();
        for n in nodes.iter().filter(|n| n.kind != NodeKind::MediaOut) {
            let id = self.add(n.kind, n.x + dx, n.y + dy);
            let name = self.node(id).unwrap().name.clone();
            *self.node_mut(id).unwrap() =
                CompNode { id, name, x: n.x + dx, y: n.y + dy, inputs: vec![None; n.inputs.len()], ..n.clone() };
            map.push((n.id, id));
        }
        let new = |old: Id| map.iter().find(|m| m.0 == old).map(|m| m.1);
        for n in nodes {
            let Some(id) = new(n.id) else { continue };
            for (i, from) in n.inputs.iter().enumerate() {
                if let Some(f) = from.and_then(new) {
                    let _ = self.connect(f, id, i);
                }
            }
        }
        map.into_iter().map(|m| m.1).collect()
    }

    pub fn shift(&mut self, by: i64) {
        self.nodes.iter_mut().for_each(|n| n.shift(by));
    }

    pub fn is_animated(&self) -> bool {
        self.nodes.iter().any(|n| {
            n.values.iter().any(Anim::is_animated) || n.path.as_ref().is_some_and(|p| !p.keys.is_empty())
        })
    }

    /// Media the graph shows besides the clip's own.
    pub fn media(&self) -> impl Iterator<Item = Id> + '_ {
        self.nodes.iter().filter_map(|n| n.media)
    }

    pub fn repair(&mut self) {
        let ids: Vec<Id> = self.nodes.iter().map(|n| n.id).collect();
        self.next_id = self.next_id.max(ids.iter().max().map_or(1, |m| m + 1));
        for n in &mut self.nodes {
            repair_values(n.kind.params(), &mut n.values);
            n.inputs.resize(n.kind.inputs().len(), None);
            n.inputs.iter_mut().for_each(|i| *i = i.filter(|i| ids.contains(i)));
        }
        if self.output().is_none() {
            self.add(NodeKind::MediaOut, 360.0, 0.0);
        }
        // Wires that close a circle or carry the wrong thing are cut.
        for id in ids {
            for i in 0..self.node(id).unwrap().inputs.len() {
                if let Some(from) = self.node_mut(id).unwrap().inputs[i].take() {
                    let _ = self.connect(from, id, i);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wires_refuse_circles_and_wrong_kinds() {
        let mut c = Comp::for_clip(true);
        assert!(c.is_neutral());
        let (a, out) = (c.nodes[0].id, c.nodes[1].id);
        let blur = c.add_after(a, NodeKind::Fx(EffectKind::GaussianBlur));
        assert_eq!(c.node(out).unwrap().inputs[0], Some(blur));
        assert_eq!(c.node(blur).unwrap().inputs[0], Some(a));
        assert!(!c.is_neutral());
        let glow = c.add_after(blur, NodeKind::Fx(EffectKind::Glow));
        assert_eq!(c.connect(glow, blur, 1), Err(WireError::Loop));
        let cube = c.add(NodeKind::Shape3D, 0.0, 0.0);
        assert_eq!(c.connect(cube, blur, 1), Err(WireError::Kind));
        let mask = c.add(NodeKind::Ellipse, 0.0, 0.0);
        assert_eq!(c.connect(mask, blur, 1), Ok(()));
        c.remove(&[blur]);
        assert_eq!(c.node(glow).unwrap().inputs[0], Some(a));
        c.remove(&[out]);
        assert!(c.output().is_some());
    }

    #[test]
    fn a_second_picture_comes_through_a_merge() {
        let mut c = Comp::for_clip(true);
        let a = c.nodes[0].id;
        let text = c.add_after(a, NodeKind::Text);
        let out = c.output().unwrap().inputs[0].unwrap();
        let m = c.node(out).unwrap();
        assert_eq!((m.kind, m.inputs[0], m.inputs[1]), (NodeKind::Merge, Some(a), Some(text)));
        // Copies keep the wires among themselves only.
        let copy = [c.node(text).unwrap().clone(), m.clone()];
        let new = c.duplicate(&copy, 0.0, 200.0);
        let m2 = c.node(new[1]).unwrap();
        assert_eq!((m2.inputs[0], m2.inputs[1]), (None, Some(new[0])));
    }

    #[test]
    fn masks_and_things_in_space_find_their_place() {
        let mut c = Comp::for_clip(true);
        let a = c.nodes[0].id;
        let blur = c.add_after(a, NodeKind::Fx(EffectKind::GaussianBlur));
        let one = c.add_after(blur, NodeKind::Ellipse);
        assert_eq!(c.node(blur).unwrap().inputs, [Some(a), Some(one)]);
        // A second mask joins the first; the picture keeps its way.
        let two = c.add_after(blur, NodeKind::Rectangle);
        assert_eq!((c.node(blur).unwrap().inputs[1], c.node(one).unwrap().inputs[0]), (Some(one), Some(two)));
        assert_eq!(c.last(), Some(blur));
        // Whatever is added to the way out comes before it.
        let out = c.output().unwrap().id;
        let glow = c.add_after(out, NodeKind::Fx(EffectKind::Glow));
        assert_eq!((c.last(), c.node(glow).unwrap().inputs[0]), (Some(glow), Some(blur)));
        // A scene takes the picture and gives one back.
        let plane = c.add_scene(Some(glow));
        let render = c.last().unwrap();
        assert_eq!(c.node(render).unwrap().kind, NodeKind::Render3D);
        let join = c.node(render).unwrap().inputs[0].unwrap();
        let cube = c.add_after(plane, NodeKind::Shape3D);
        assert_eq!(c.node(join).unwrap().inputs[3], Some(cube));
        let light = c.add_after(join, NodeKind::SunLight);
        assert_eq!(c.node(render).unwrap().inputs[0], Some(light), "a light has a scene input of its own");
        for _ in 0..8 {
            let n = c.add_after(cube, NodeKind::Text3D);
            assert!(!c.users(n).is_empty());
        }
        let mut same = c.clone();
        same.repair();
        assert_eq!(same, c, "every wire is allowed");
    }

    #[test]
    fn every_kind_has_a_sound_description() {
        for k in NodeKind::OWN.iter().copied().chain(EffectKind::ALL.iter().map(|e| NodeKind::Fx(*e))) {
            let n = CompNode::new(1, k, 0.0, 0.0);
            assert_eq!(n.values.len(), k.params().len());
            for (i, p) in k.params().iter().enumerate() {
                assert!(p.min <= p.default && p.default <= p.max, "{k:?} {}", p.label);
                if p.control == Control::Color {
                    assert_eq!(k.params()[i + 2].control, Control::Part, "{k:?} {}", p.label);
                }
            }
            let text = serde_json::to_string(&n).unwrap();
            assert_eq!(serde_json::from_str::<CompNode>(&text).unwrap(), n);
        }
        let _ = part("", Control::Part, 0.0);
    }
}
