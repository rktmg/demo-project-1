// SPDX-License-Identifier: GPL-3.0-or-later
//! Look-up tables in the .cube format (1D and 3D).

use crate::image::lerp;
use parking_lot::Mutex;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::SystemTime;

#[derive(Clone, Debug, PartialEq)]
pub struct Cube {
    /// Entries along one side.
    pub size: usize,
    /// One axis per channel instead of a cube.
    pub one_d: bool,
    pub min: [f32; 3],
    pub max: [f32; 3],
    /// Red runs fastest.
    pub data: Vec<[f32; 3]>,
}

impl Cube {
    pub fn parse(text: &str) -> Result<Self, String> {
        let (mut size, mut one_d) = (0, false);
        let (mut min, mut max) = ([0.0; 3], [1.0; 3]);
        let mut data = Vec::new();
        for (i, line) in text.lines().enumerate() {
            let line = line.trim();
            let mut words = line.split_whitespace();
            let Some(first) = words.next().filter(|w| !w.starts_with('#')) else { continue };
            let bad = || format!("Line {} makes no sense: {line}", i + 1);
            let numbers = |w: std::str::SplitWhitespace| w.map(|v| v.parse::<f32>()).collect::<Result<Vec<_>, _>>();
            let three = |v: Vec<f32>| <[f32; 3]>::try_from(v).ok();
            match first {
                "TITLE" => {}
                "LUT_3D_SIZE" | "LUT_1D_SIZE" => {
                    one_d = first == "LUT_1D_SIZE";
                    size = words.next().and_then(|w| w.parse().ok()).ok_or_else(bad)?;
                    if !(2..=if one_d { 65536 } else { 129 }).contains(&size) {
                        return Err(format!("A table of size {size} is not supported"));
                    }
                }
                "DOMAIN_MIN" => min = numbers(words).ok().and_then(three).ok_or_else(bad)?,
                "DOMAIN_MAX" => max = numbers(words).ok().and_then(three).ok_or_else(bad)?,
                "LUT_3D_INPUT_RANGE" | "LUT_1D_INPUT_RANGE" => {
                    let v = numbers(words).map_err(|_| bad())?;
                    let [a, b] = v[..] else { return Err(bad()) };
                    (min, max) = ([a; 3], [b; 3]);
                }
                _ => {
                    let v = numbers(line.split_whitespace()).map_err(|_| bad())?;
                    let v = three(v).filter(|v| v.iter().all(|x| x.is_finite())).ok_or_else(bad)?;
                    data.push(v);
                }
            }
        }
        let want = if one_d { size } else { size * size * size };
        if size == 0 || data.len() != want {
            return Err(format!("The table has {} entries instead of {want}", data.len()));
        }
        if (0..3).any(|i| max[i] <= min[i]) {
            return Err("The table's range is empty".into());
        }
        Ok(Self { size, one_d, min, max, data })
    }

    pub fn apply(&self, c: [f32; 3]) -> [f32; 3] {
        let n = (self.size - 1) as f32;
        let p: [f32; 3] =
            std::array::from_fn(|i| ((c[i] - self.min[i]) / (self.max[i] - self.min[i])).clamp(0.0, 1.0) * n);
        let cell = p.map(|v| (v as usize).min(self.size - 2));
        let f: [f32; 3] = std::array::from_fn(|i| p[i] - cell[i] as f32);
        if self.one_d {
            return std::array::from_fn(|i| lerp(self.data[cell[i]][i], self.data[cell[i] + 1][i], f[i]));
        }
        let at = |r: usize, g: usize, b: usize| {
            self.data[cell[0] + r + self.size * (cell[1] + g + self.size * (cell[2] + b))]
        };
        // Tetrahedral: greys stay on the cube's diagonal, so they do not pick up a tint.
        let (o, e) = (at(0, 0, 0), at(1, 1, 1));
        let [r, g, b] = f;
        let (p1, p2, k) = if r > g {
            if g > b {
                (at(1, 0, 0), at(1, 1, 0), [r, g, b])
            } else if r > b {
                (at(1, 0, 0), at(1, 0, 1), [r, b, g])
            } else {
                (at(0, 0, 1), at(1, 0, 1), [b, r, g])
            }
        } else if b > g {
            (at(0, 0, 1), at(0, 1, 1), [b, g, r])
        } else if b > r {
            (at(0, 1, 0), at(0, 1, 1), [g, b, r])
        } else {
            (at(0, 1, 0), at(1, 1, 0), [g, r, b])
        };
        std::array::from_fn(|i| o[i] * (1.0 - k[0]) + p1[i] * (k[0] - k[1]) + p2[i] * (k[1] - k[2]) + e[i] * k[2])
    }

    /// Writes any colour change as a cube.
    pub fn bake(title: &str, size: usize, f: impl Fn([f32; 3]) -> [f32; 3]) -> String {
        use std::fmt::Write;
        let mut out = format!("TITLE \"{}\"\nLUT_3D_SIZE {size}\n", title.replace('"', "'"));
        let v = |i: usize| i as f32 / (size - 1) as f32;
        for b in 0..size {
            for g in 0..size {
                for r in 0..size {
                    let c = f([v(r), v(g), v(b)]);
                    let _ = writeln!(out, "{:.6} {:.6} {:.6}", c[0], c[1], c[2]);
                }
            }
        }
        out
    }
}

type Loaded = (Option<SystemTime>, Result<Arc<Cube>, String>);

/// Reads a table; it is kept until the file changes.
pub fn load(path: &Path) -> Result<Arc<Cube>, String> {
    static ALL: OnceLock<Mutex<HashMap<PathBuf, Loaded>>> = OnceLock::new();
    let changed = path.metadata().and_then(|m| m.modified()).ok();
    let mut all = ALL.get_or_init(Default::default).lock();
    if let Some((at, r)) = all.get(path) {
        if *at == changed {
            return r.clone();
        }
    }
    let r = std::fs::read_to_string(path).map_err(|e| e.to_string()).and_then(|t| Cube::parse(&t)).map(Arc::new);
    all.insert(path.to_path_buf(), (changed, r.clone()));
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cubes_come_back_and_interpolate() {
        let f = |c: [f32; 3]| [c[2], c[0] * 0.5, 1.0 - c[1]];
        let text = Cube::bake("swap \"x\"", 9, f);
        let cube = Cube::parse(&text).unwrap();
        for c in [[0.0, 0.0, 0.0], [0.31, 0.72, 0.05], [1.0, 1.0, 1.0], [0.9, 0.1, 0.55], [0.2, 0.3, 0.9], [0.1, 0.8, 0.4]] {
            let (a, b) = (cube.apply(c), f(c));
            assert!((0..3).all(|i| (a[i] - b[i]).abs() < 1e-5), "{a:?} {b:?}");
        }
        assert_eq!(cube.apply([2.0, -1.0, 0.0]), [0.0, 0.5, 1.0], "beyond the range the border counts");
        let one = Cube::parse("# c\nLUT_1D_SIZE 2\n0 0 0\n1 0.5 2\n").unwrap();
        assert_eq!(one.apply([0.5, 0.5, 0.5]), [0.5, 0.25, 1.0]);
        for bad in ["", "LUT_3D_SIZE 2\n0 0 0\n", "LUT_3D_SIZE 900\n", "LUT_1D_SIZE 2\n0 0 x\n1 1 1\n", "LUT_1D_SIZE 2\n0 0 0\n1 1 NaN"] {
            assert!(Cube::parse(bad).is_err(), "{bad:?}");
        }
    }
}
