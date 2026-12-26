// SPDX-License-Identifier: GPL-3.0-or-later
//! Camera colour: log curves and gamuts to Rec.709, from the makers' published formulas.

/// Names of the inputs, in the order of [`Space::ALL`].
pub const NAMES: &[&str] = &[
    "Rec.709",
    "sRGB",
    "Linear Rec.709",
    "Rec.2020 PQ (HDR10)",
    "Rec.2020 HLG",
    "S-Log3 / S-Gamut3.Cine",
    "V-Log / V-Gamut",
    "C-Log3 / Cinema Gamut",
    "LogC3 / Wide Gamut 3",
    "D-Log / D-Gamut",
    "F-Log / F-Gamut",
    "N-Log / N-Gamut",
];
pub const TONE_NAMES: &[&str] = &["Filmic", "Soft Clip", "None"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Space {
    Rec709,
    Srgb,
    Linear,
    Pq,
    Hlg,
    SLog3,
    VLog,
    CLog3,
    LogC3,
    DLog,
    FLog,
    NLog,
}

/// Chromaticities of red, green, blue and white.
type Primaries = [(f64, f64); 4];
const D65: (f64, f64) = (0.3127, 0.3290);
const REC709: Primaries = [(0.64, 0.33), (0.30, 0.60), (0.15, 0.06), D65];

fn invert(m: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let c = |a: usize, b: usize, d: usize, e: usize| m[a][b] * m[d][e] - m[a][e] * m[d][b];
    let det = m[0][0] * c(1, 1, 2, 2) - m[0][1] * c(1, 0, 2, 2) + m[0][2] * c(1, 0, 2, 1);
    let mut r = [[0.0; 3]; 3];
    for (i, row) in r.iter_mut().enumerate() {
        for (j, v) in row.iter_mut().enumerate() {
            let (a, b) = ((j + 1) % 3, (j + 2) % 3);
            let (p, q) = ((i + 1) % 3, (i + 2) % 3);
            *v = (m[a][p] * m[b][q] - m[a][q] * m[b][p]) / det;
        }
    }
    r
}

fn mul(a: [[f64; 3]; 3], b: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut r = [[0.0; 3]; 3];
    for i in 0..3 {
        for j in 0..3 {
            r[i][j] = (0..3).map(|k| a[i][k] * b[k][j]).sum();
        }
    }
    r
}

/// RGB of the primaries to XYZ, with white at luminance 1.
fn to_xyz(p: Primaries) -> [[f64; 3]; 3] {
    let xyz = |c: (f64, f64)| [c.0 / c.1, 1.0, (1.0 - c.0 - c.1) / c.1];
    let col = [xyz(p[0]), xyz(p[1]), xyz(p[2])];
    let m = [
        [col[0][0], col[1][0], col[2][0]],
        [col[0][1], col[1][1], col[2][1]],
        [col[0][2], col[1][2], col[2][2]],
    ];
    let (i, w) = (invert(m), xyz(p[3]));
    let s: Vec<f64> = (0..3).map(|k| i[k][0] * w[0] + i[k][1] * w[1] + i[k][2] * w[2]).collect();
    let mut r = m;
    r.iter_mut().for_each(|row| (0..3).for_each(|k| row[k] *= s[k]));
    r
}

impl Space {
    pub const ALL: [Space; 12] = [
        Space::Rec709,
        Space::Srgb,
        Space::Linear,
        Space::Pq,
        Space::Hlg,
        Space::SLog3,
        Space::VLog,
        Space::CLog3,
        Space::LogC3,
        Space::DLog,
        Space::FLog,
        Space::NLog,
    ];

    fn primaries(self) -> Primaries {
        match self {
            Space::Rec709 | Space::Srgb | Space::Linear => REC709,
            Space::Pq | Space::Hlg | Space::FLog | Space::NLog => [(0.708, 0.292), (0.170, 0.797), (0.131, 0.046), D65],
            Space::SLog3 => [(0.766, 0.275), (0.225, 0.800), (0.089, -0.087), D65],
            Space::VLog => [(0.730, 0.280), (0.165, 0.840), (0.100, -0.030), D65],
            Space::CLog3 => [(0.740, 0.270), (0.170, 1.140), (0.080, -0.100), D65],
            Space::LogC3 => [(0.6840, 0.3130), (0.2210, 0.8480), (0.0861, -0.1020), D65],
            Space::DLog => [(0.71, 0.31), (0.21, 0.88), (0.09, -0.08), D65],
        }
    }

    /// Code value (0..1 of full range) to scene light; 0.18 is mid grey, 1 is diffuse white.
    pub fn to_linear(self, x: f64) -> f64 {
        match self {
            Space::Linear => x,
            // The inverse of the display curve below, so Rec.709 comes back unchanged.
            Space::Rec709 => x.max(0.0).powf(2.4),
            Space::Srgb => {
                if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }
            }
            Space::Pq => {
                let (m1, m2) = (2610.0 / 16384.0, 2523.0 / 32.0);
                let (c1, c2, c3) = (3424.0 / 4096.0, 2413.0 / 128.0, 2392.0 / 128.0);
                let p = x.clamp(0.0, 1.0).powf(1.0 / m2);
                // Graphics white is 203 nits (BT.2408).
                ((p - c1).max(0.0) / (c2 - c3 * p)).powf(1.0 / m1) * 10_000.0 / 203.0
            }
            Space::Hlg => {
                let (a, b, c) = (0.17883277, 0.28466892, 0.55991073);
                let e = if x <= 0.5 { x * x / 3.0 } else { (((x - c) / a).exp() + b) / 12.0 };
                // 75 % signal is graphics white.
                e / 0.2650
            }
            Space::SLog3 => {
                if x >= 171.2102946929 / 1023.0 {
                    10f64.powf((x * 1023.0 - 420.0) / 261.5) * (0.18 + 0.01) - 0.01
                } else {
                    (x * 1023.0 - 95.0) * 0.01125 / (171.2102946929 - 95.0)
                }
            }
            Space::VLog => {
                if x < 0.181 { (x - 0.125) / 5.6 } else { 10f64.powf((x - 0.598206) / 0.241514) - 0.00873 }
            }
            Space::CLog3 => {
                let v = if x < 0.097465473 {
                    -(10f64.powf((0.12783901 - x) / 0.36726845) - 1.0) / 14.98325
                } else if x <= 0.15277891 {
                    (x - 0.12512219) / 1.9754798
                } else {
                    (10f64.powf((x - 0.12240537) / 0.36726845) - 1.0) / 14.98325
                };
                v * 0.9
            }
            Space::LogC3 => {
                let (cut, a, b, c, d, e, f) = (0.010591, 5.555556, 0.052272, 0.247190, 0.385537, 5.367655, 0.092809);
                if x > e * cut + f { (10f64.powf((x - d) / c) - b) / a } else { (x - f) / e }
            }
            Space::DLog => {
                if x <= 0.14 { (x - 0.0929) / 6.025 } else { (10f64.powf(3.89616 * x - 2.27752) - 0.0108) / 0.9892 }
            }
            Space::FLog => {
                if x >= 0.100537775223865 {
                    (10f64.powf((x - 0.790453) / 0.344676) - 0.009468) / 0.555556
                } else {
                    (x - 0.092864) / 8.735631
                }
            }
            Space::NLog => {
                let y = x * 1023.0;
                if y < 452.0 { (y / 650.0).powi(3) - 0.0075 } else { ((y - 619.0) / 150.0).exp() }
            }
        }
    }

    /// Matrix from this gamut to Rec.709, both linear.
    pub fn to_rec709(self) -> [[f64; 3]; 3] {
        if self.primaries() == REC709 {
            return [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
        }
        mul(invert(to_xyz(REC709)), to_xyz(self.primaries()))
    }
}

/// Linear light to what a Rec.709 screen gets. `tone`: 0 filmic, 1 soft clip, 2 none.
pub fn tone_map(x: f64, tone: usize) -> f64 {
    let v = match tone {
        // A curve with a toe and a long shoulder that keeps mid grey where it was.
        0 => {
            let f = |x: f64| {
                let x = x.max(0.0);
                (x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14)
            };
            // Scaled so that 0.18 stays 0.18.
            f(x * 0.7232)
        }
        1 => {
            if x <= 0.7 { x } else { 0.7 + 0.3 * (1.0 - (-(x - 0.7) / 0.3).exp()) }
        }
        _ => x,
    };
    v.clamp(0.0, 1.0).powf(1.0 / 2.4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mid_grey_lands_on_mid_grey() {
        // Published code values of an 18 % grey card.
        for (s, code) in [
            (Space::SLog3, 420.0 / 1023.0),
            (Space::VLog, 0.4233),
            (Space::CLog3, 0.3434),
            (Space::LogC3, 0.3910),
            (Space::DLog, 0.3987),
            (Space::FLog, 0.4593),
            (Space::NLog, 0.3638),
            (Space::Srgb, 0.4614),
        ] {
            let v = s.to_linear(code);
            assert!((v - 0.18).abs() < 0.006, "{s:?}: {v}");
        }
        assert!((tone_map(0.18, 0) - 0.18f64.powf(1.0 / 2.4)).abs() < 0.01);
        assert!((Space::Pq.to_linear(0.58) - 1.0).abs() < 0.03);
        assert!((Space::Hlg.to_linear(0.75) - 1.0).abs() < 0.01);
    }

    #[test]
    fn gamuts_keep_white() {
        for s in Space::ALL {
            for row in s.to_rec709() {
                assert!((row.iter().sum::<f64>() - 1.0).abs() < 1e-6, "{s:?}");
            }
        }
        for i in 0..=20 {
            let x = i as f64 / 20.0;
            assert!((tone_map(Space::Rec709.to_linear(x), 2) - x).abs() < 1e-9);
        }
    }
}
