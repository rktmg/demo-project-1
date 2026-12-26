// SPDX-License-Identifier: GPL-3.0-or-later
//! Media access through the `ffmpeg` and `ffprobe` programs: file information, frame-exact
//! picture decoding, sound as random-access PCM, waveforms and thumbnails.
//!
//! The programs run as child processes instead of being linked. That keeps the build free of C
//! libraries and lets a damaged file crash a decoder without taking the editor along.

mod pcm;
mod probe;
mod thumbs;
mod tools;
mod video;

pub use pcm::{Pcm, PcmStore, PEAK_SAMPLES};
pub use probe::probe;
pub use thumbs::{Thumbs, THUMB_HEIGHT};
pub use tools::{cache_dir, command, encoders, ffmpeg_version, last_lines, Tool};
pub use video::{Frame, FramePool};
