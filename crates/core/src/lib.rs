// SPDX-License-Identifier: GPL-3.0-or-later
//! Data model, editing operations, undo and project files. No I/O beyond the project file,
//! no media decoding, no user interface: everything here is plain data and pure functions.

pub mod anim;
pub mod curve;
pub mod document;
pub mod edit;
pub mod effects;
pub mod eval;
pub mod model;
pub mod params;
pub mod time;

/// The application's name, in one place. "Kinoklip" itself is reserved by its own licence and
/// may not be used for a derived program.
pub const APP_NAME: &str = "YamAarCut";
/// Extension of project files.
pub const PROJECT_EXT: &str = "yacut";

pub use anim::{Anim, Interp, Key};
pub use document::Document;
pub use edit::{Edge, EditError, EditResult};
pub use effects::{Effect, EffectKind};
pub use model::*;
pub use params::{ParamGroup, ParamId, Params};
pub use time::Rational;
