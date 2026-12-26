// SPDX-License-Identifier: GPL-3.0-or-later
//! Data model, editing operations, undo and project files. No I/O beyond the project file,
//! no media decoding, no user interface: everything here is plain data and pure functions.

pub mod anim;
pub mod audiofx;
pub mod base64;
pub mod colorspace;
pub mod comp;
pub mod curve;
pub mod document;
pub mod edit;
pub mod effects;
pub mod eval;
pub mod exchange;
pub mod expr;
pub mod grade;
pub mod model;
pub mod nest;
pub mod params;
pub mod path;
pub mod slots;
pub mod subtitles;
pub mod time;

/// The application's name, in one place. "Kinoklip" itself is reserved by its own licence and
/// may not be used for a derived program.
pub const APP_NAME: &str = "YamAarCut";
/// Extension of project files.
pub const PROJECT_EXT: &str = "yacut";

pub use anim::{Anim, Interp, Key};
pub use audiofx::{AudioFx, AudioFxKind, Auto, Automation, Bus, BusSend, PluginRef, BAND_KINDS};
pub use comp::{Comp, CompNode, NodeKind, Port};
pub use curve::Curve;
pub use document::Document;
pub use edit::{Edge, EditError, EditResult};
pub use effects::{Control, Effect, EffectGroup, EffectKind, EffectParam, Generator, GeneratorKind};
pub use grade::{Combine, Grade, GradeNode, HueCurve, Join, Lut, Qualifier, Show, Still, Window, WindowShape, WindowValue};
pub use model::*;
pub use params::{ParamGroup, ParamId, Params};
pub use path::{AnimPath, Motion, PathPoint, Step};
pub use slots::{Bounds, Slot};
pub use time::Rational;
