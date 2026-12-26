// SPDX-License-Identifier: GPL-3.0-or-later
//! Things in three dimensions: solids, pictures and letters, lights and a camera, drawn by the
//! processor. The camera looks along -z, y points up.

use crate::image::*;
use rayon::prelude::*;
use std::sync::Arc;

pub type V3 = [f32; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
fn unit(a: V3) -> V3 {
    let l = dot(a, a).sqrt().max(1e-9);
    a.map(|v| v / l)
}

/// A place in space: three axes and where they start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame3 {
    pub axes: [V3; 3],
    pub at: V3,
}

impl Default for Frame3 {
    fn default() -> Self {
        Self { axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], at: [0.0; 3] }
    }
}

impl Frame3 {
    /// Turned about z, then x, then y, scaled, and moved. Angles in degrees.
    pub fn new(at: V3, turn: V3, size: f32) -> Self {
        let [(sx, cx), (sy, cy), (sz, cz)] = turn.map(|a| a.to_radians().sin_cos());
        let rot = |v: V3| {
            let v = [v[0] * cz - v[1] * sz, v[0] * sz + v[1] * cz, v[2]];
            let v = [v[0], v[1] * cx - v[2] * sx, v[1] * sx + v[2] * cx];
            [v[0] * cy + v[2] * sy, v[1], -v[0] * sy + v[2] * cy]
        };
        Self { axes: Self::default().axes.map(|a| rot(a).map(|v| v * size)), at }
    }

    /// Looks from a place at another one.
    pub fn look(from: V3, to: V3) -> Self {
        let z = unit(sub(from, to));
        let up = if z[1].abs() > 0.999 { [0.0, 0.0, -1.0] } else { [0.0, 1.0, 0.0] };
        let x = unit(cross(up, z));
        Self { axes: [x, cross(z, x), z], at: from }
    }

    pub fn turn(&self, v: V3) -> V3 {
        std::array::from_fn(|i| self.axes[0][i] * v[0] + self.axes[1][i] * v[1] + self.axes[2][i] * v[2])
    }

    pub fn point(&self, v: V3) -> V3 {
        let t = self.turn(v);
        [t[0] + self.at[0], t[1] + self.at[1], t[2] + self.at[2]]
    }

    /// This frame inside another one.
    pub fn within(&self, o: &Self) -> Self {
        Self { axes: self.axes.map(|a| o.turn(a)), at: o.point(self.at) }
    }

    /// A point of the world as this frame sees it; only for frames without scale.
    fn seen(&self, p: V3) -> V3 {
        let d = sub(p, self.at);
        self.axes.map(|a| dot(a, d) / dot(a, a).max(1e-12))
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Vertex {
    pub p: V3,
    pub n: V3,
    pub uv: [f32; 2],
}

#[derive(Clone, Debug)]
pub struct Look {
    pub color: V3,
    pub opacity: f32,
    pub shine: f32,
    pub sharp: f32,
    pub lit: bool,
    pub picture: Option<Arc<Image>>,
}

#[derive(Clone, Debug)]
pub struct Mesh {
    pub triangles: Arc<Vec<[Vertex; 3]>>,
    pub look: Look,
    pub place: Frame3,
}

#[derive(Clone, Copy, Debug)]
pub enum Light {
    Point { at: V3, color: V3, fall: f32 },
    /// Shines along its -z.
    Sun { from: V3, color: V3 },
    Ambient { color: V3 },
}

/// Where a point of the world lies on a picture of a size, if it is before the camera.
pub fn project(camera: &Frame3, angle: f32, size: (f32, f32), p: V3) -> Option<(f32, f32)> {
    let q = camera.seen(p);
    if q[2] > -0.02 {
        return None;
    }
    let zoom = size.1 / 2.0 / (angle.clamp(1.0, 175.0).to_radians() / 2.0).tan();
    Some((size.0 / 2.0 - q[0] / q[2] * zoom, size.1 / 2.0 + q[1] / q[2] * zoom))
}

/// A camera that is moved around a point with the mouse, for looking at a scene.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Orbit {
    /// Degrees.
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub target: V3,
}

impl Default for Orbit {
    fn default() -> Self {
        Self { yaw: 30.0, pitch: 20.0, distance: 4.5, target: [0.0; 3] }
    }
}

impl Orbit {
    pub const ANGLE: f32 = 40.0;

    pub fn camera(&self) -> Frame3 {
        let ((sy, cy), (sp, cp)) = (self.yaw.to_radians().sin_cos(), self.pitch.to_radians().sin_cos());
        let d = self.distance.max(0.05);
        let t = self.target;
        Frame3::look([t[0] + sy * cp * d, t[1] + sp * d, t[2] + cy * cp * d], t)
    }
}

/// A net on the ground with the x axis in red and the z axis in blue.
pub fn ground() -> Mesh {
    use std::sync::OnceLock;
    static PICTURE: OnceLock<Arc<Image>> = OnceLock::new();
    const CELLS: usize = 20;
    const N: usize = 1280;
    let picture = PICTURE.get_or_init(|| {
        let cell = N / CELLS;
        Arc::new(Image::from_fn(N + 2, N + 2, |x, y| {
            let line = |v: usize| v % cell < 2;
            let middle = |v: usize| (N / 2 - 1..N / 2 + 3).contains(&v);
            if middle(y) {
                [0.8, 0.2, 0.2, 0.9]
            } else if middle(x) {
                [0.22, 0.36, 0.85, 0.9]
            } else if line(x) || line(y) {
                [0.3, 0.3, 0.32, 0.6]
            } else {
                [0.0; 4]
            }
        }))
    });
    let size = CELLS as f32;
    Mesh {
        triangles: Arc::new(solid(0, size, size, 1.0)),
        look: Look { color: [1.0; 3], opacity: 1.0, shine: 0.0, sharp: 1.0, lit: false, picture: Some(picture.clone()) },
        place: Frame3::new([0.0; 3], [-90.0, 0.0, 0.0], 1.0),
    }
}

/// Everything that comes along a scene wire.
#[derive(Clone, Debug, Default)]
pub struct World {
    pub meshes: Vec<Mesh>,
    pub lights: Vec<Light>,
    /// Place and vertical angle of view.
    pub camera: Option<(Frame3, f32)>,
}

impl World {
    pub fn join(&mut self, o: World) {
        self.meshes.extend(o.meshes);
        self.lights.extend(o.lights);
        self.camera = self.camera.or(o.camera);
    }

    pub fn moved(mut self, f: &Frame3) -> Self {
        self.meshes.iter_mut().for_each(|m| m.place = m.place.within(f));
        for l in &mut self.lights {
            match l {
                Light::Point { at, .. } => *at = f.point(*at),
                Light::Sun { from, .. } => *from = unit(f.turn(*from)),
                Light::Ambient { .. } => {}
            }
        }
        self.camera = self.camera.map(|(c, a)| {
            let mut c = c.within(f);
            c.axes = c.axes.map(unit);
            (c, a)
        });
        self
    }
}

// ---- solids -------------------------------------------------------------------------------

fn quad(out: &mut Vec<[Vertex; 3]>, c: [V3; 4], uv: [[f32; 2]; 4]) {
    let n = unit(cross(sub(c[1], c[0]), sub(c[2], c[0])));
    let v = |i: usize| Vertex { p: c[i], n, uv: uv[i] };
    out.push([v(0), v(1), v(2)]);
    out.push([v(0), v(2), v(3)]);
}

const WHOLE: [[f32; 2]; 4] = [[0.0, 1.0], [1.0, 1.0], [1.0, 0.0], [0.0, 0.0]];

/// Plane, cube, sphere, cylinder, cone or torus, one unit large.
pub fn solid(shape: usize, w: f32, h: f32, d: f32) -> Vec<[Vertex; 3]> {
    let mut t = Vec::new();
    let (x, y, z) = (w / 2.0, h / 2.0, d / 2.0);
    // A net of points on a round body; `f` gives place and normal for u and v from 0 to 1.
    let net = |t: &mut Vec<[Vertex; 3]>, nu: usize, nv: usize, f: &dyn Fn(f32, f32) -> (V3, V3)| {
        let v = |i: usize, j: usize| {
            let (u, v) = (i as f32 / nu as f32, j as f32 / nv as f32);
            let (p, n) = f(u, v);
            Vertex { p: [p[0] * w, p[1] * h, p[2] * d], n: unit([n[0] / w, n[1] / h, n[2] / d]), uv: [u, v] }
        };
        for j in 0..nv {
            for i in 0..nu {
                let q = [v(i, j), v(i, j + 1), v(i + 1, j + 1), v(i + 1, j)];
                t.push([q[0], q[1], q[2]]);
                t.push([q[0], q[2], q[3]]);
            }
        }
    };
    let round = |u: f32| (u * std::f32::consts::TAU).sin_cos();
    match shape {
        0 => quad(&mut t, [[-x, -y, 0.0], [x, -y, 0.0], [x, y, 0.0], [-x, y, 0.0]], WHOLE),
        1 => {
            for c in [
                [[-x, -y, z], [x, -y, z], [x, y, z], [-x, y, z]],
                [[x, -y, -z], [-x, -y, -z], [-x, y, -z], [x, y, -z]],
                [[x, -y, z], [x, -y, -z], [x, y, -z], [x, y, z]],
                [[-x, -y, -z], [-x, -y, z], [-x, y, z], [-x, y, -z]],
                [[-x, y, z], [x, y, z], [x, y, -z], [-x, y, -z]],
                [[-x, -y, -z], [x, -y, -z], [x, -y, z], [-x, -y, z]],
            ] {
                quad(&mut t, c, WHOLE);
            }
        }
        2 => net(&mut t, 64, 32, &|u, v| {
            let ((s, c), (sv, cv)) = (round(u), (v * std::f32::consts::PI).sin_cos());
            let n = [s * sv, cv, c * sv];
            (n.map(|v| v / 2.0), n)
        }),
        3 | 4 => {
            let top = if shape == 3 { 0.5 } else { 0.0 };
            let lean = 0.5 - top;
            net(&mut t, 64, 1, &|u, v| {
                let (s, c) = round(u);
                let r = top + (0.5 - top) * v;
                ([s * r, 0.5 - v, c * r], [s, lean, c])
            });
            for (y, r, up) in [(0.5, top, 1.0), (-0.5, 0.5, -1.0)] {
                if r > 0.0 {
                    net(&mut t, 64, 1, &|u, v| {
                        let (s, c) = round(u * up);
                        ([s * r * v, y, c * r * v], [0.0, up, 0.0])
                    });
                }
            }
        }
        _ => net(&mut t, 64, 32, &|u, v| {
            let ((s, c), (sv, cv)) = (round(u), round(v));
            let r = 0.36 + 0.14 * cv;
            ([s * r, -sv * 0.14, c * r], [s * cv, -sv, c * cv])
        }),
    }
    t
}

/// Letters as solid bodies. The first list has the faces, the second the sides.
pub fn letters(glyphs: &[Vec<Vec<(f32, f32)>>], depth: f32) -> [Vec<[Vertex; 3]>; 2] {
    let (mut faces, mut sides) = (Vec::new(), Vec::new());
    let z = depth / 2.0;
    let inside = |p: (f32, f32), c: &[(f32, f32)]| {
        let mut hit = false;
        for (i, a) in c.iter().enumerate() {
            let b = c[(i + 1) % c.len()];
            if (a.1 > p.1) != (b.1 > p.1) && p.0 < (b.0 - a.0) * (p.1 - a.1) / (b.1 - a.1) + a.0 {
                hit = !hit;
            }
        }
        hit
    };
    let area = |c: &[(f32, f32)]| (0..c.len()).map(|i| (c[i], c[(i + 1) % c.len()])).map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum::<f32>() / 2.0;
    for lines in glyphs {
        let lines: Vec<Vec<(f32, f32)>> = lines
            .iter()
            .map(|c| {
                let mut c = c.clone();
                c.dedup_by(|a, b| (a.0 - b.0).abs() + (a.1 - b.1).abs() < 1e-5);
                if c.len() > 1 && (c[0].0 - c[c.len() - 1].0).abs() + (c[0].1 - c[c.len() - 1].1).abs() < 1e-5 {
                    c.pop();
                }
                c
            })
            .filter(|c| c.len() > 2)
            .collect();
        // A line inside an odd number of others is a hole.
        let level: Vec<usize> = lines.iter().enumerate().map(|(i, c)| lines.iter().enumerate().filter(|(k, o)| *k != i && inside(c[0], o)).count()).collect();
        for (i, c) in lines.iter().enumerate() {
            let hole = level[i] % 2 == 1;
            // Outer lines run against the clock, holes with it, so the sides look outwards.
            let turned: Vec<(f32, f32)> = if (area(c) > 0.0) == hole { c.iter().rev().copied().collect() } else { c.clone() };
            let n = turned.len();
            let normal = |k: usize| {
                let (a, b) = (turned[k % n], turned[(k + 1) % n]);
                unit([b.1 - a.1, a.0 - b.0, 0.0])
            };
            for k in 0..n {
                let (a, b) = (turned[k], turned[(k + 1) % n]);
                let own = normal(k);
                // Bends stay sharp, curves become round.
                let soft = |o: V3| if dot(own, o) > 0.8 { unit([own[0] + o[0], own[1] + o[1], 0.0]) } else { own };
                let (na, nb) = (soft(normal(k + n - 1)), soft(normal(k + 1)));
                let v = |p: (f32, f32), z: f32, n: V3| Vertex { p: [p.0, p.1, z], n, uv: [0.0, 0.0] };
                sides.push([v(a, z, na), v(a, -z, na), v(b, -z, nb)]);
                sides.push([v(a, z, na), v(b, -z, nb), v(b, z, nb)]);
            }
            if hole {
                continue;
            }
            let mut flat: Vec<f64> = c.iter().flat_map(|p| [p.0 as f64, p.1 as f64]).collect();
            let mut holes = Vec::new();
            for (k, o) in lines.iter().enumerate() {
                if level[k] == level[i] + 1 && inside(o[0], c) {
                    holes.push(flat.len() / 2);
                    flat.extend(o.iter().flat_map(|p| [p.0 as f64, p.1 as f64]));
                }
            }
            for t in earcutr::earcut(&flat, &holes, 2).unwrap_or_default().chunks_exact(3) {
                let p = |k: usize| (flat[t[k] * 2] as f32, flat[t[k] * 2 + 1] as f32);
                let (a, mut b, mut c) = (p(0), p(1), p(2));
                if (b.0 - a.0) * (c.1 - a.1) < (b.1 - a.1) * (c.0 - a.0) {
                    std::mem::swap(&mut b, &mut c);
                }
                let v = |p: (f32, f32), z: f32, n: f32| Vertex { p: [p.0, p.1, z], n: [0.0, 0.0, n], uv: [0.0, 0.0] };
                faces.push([v(a, z, 1.0), v(b, z, 1.0), v(c, z, 1.0)]);
                if depth > 0.0 {
                    faces.push([v(a, -z, -1.0), v(c, -z, -1.0), v(b, -z, -1.0)]);
                }
            }
        }
    }
    [faces, sides]
}

// ---- drawing ------------------------------------------------------------------------------

/// A corner on the screen: x, y, 1/depth, and what is carried along, divided by depth.
#[derive(Clone, Copy)]
struct Corner {
    x: f32,
    y: f32,
    k: f32,
    v: [f32; 8],
}

struct Tri {
    c: [Corner; 3],
    look: usize,
    /// Which halved picture fits the size on the screen.
    level: usize,
    far: f32,
}

pub struct How {
    /// Points a pixel is made of, per side.
    pub fine: usize,
    pub background: Px,
    pub wires: bool,
    pub fog: f32,
}

/// Halved pictures, each a quarter of the one before.
fn halves(img: &Arc<Image>) -> Vec<Arc<Image>> {
    let mut out = vec![img.clone()];
    while out.len() < 9 && out.last().unwrap().w.min(out.last().unwrap().h) > 8 {
        let a = out.last().unwrap().clone();
        let (w, h) = (a.w / 2, a.h / 2);
        out.push(Arc::new(Image::from_fn(w, h, |x, y| {
            let s = [a.at(x * 2, y * 2), a.at(x * 2 + 1, y * 2), a.at(x * 2, y * 2 + 1), a.at(x * 2 + 1, y * 2 + 1)];
            std::array::from_fn(|c| (s[0][c] + s[1][c] + s[2][c] + s[3][c]) / 4.0)
        })));
    }
    out
}

pub fn render(world: &World, w: usize, h: usize, how: &How) -> Image {
    let fine = how.fine.clamp(1, 4);
    let (sw, sh) = (w * fine, h * fine);
    let (eye, angle) = world.camera.unwrap_or((Frame3 { at: [0.0, 0.0, 3.0], ..Frame3::default() }, 40.0));
    let zoom = sh as f32 / 2.0 / (angle.clamp(1.0, 175.0).to_radians() / 2.0).tan();
    let near = 0.02;
    let lights = if world.lights.is_empty() {
        // Without lights the scene gets a plain one, from over the camera's shoulder.
        let from = unit(eye.turn([-0.4, 0.6, 1.0]));
        vec![Light::Ambient { color: [0.35; 3] }, Light::Sun { from, color: [0.75; 3] }]
    } else {
        world.lights.clone()
    };
    let pictures: Vec<Vec<Arc<Image>>> = world.meshes.par_iter().map(|m| m.look.picture.as_ref().map(halves).unwrap_or_default()).collect();
    let clear: Vec<bool> = world
        .meshes
        .par_iter()
        .map(|m| m.look.opacity < 0.999 || m.look.picture.as_ref().is_some_and(|p| p.px.iter().any(|p| p[3] < 0.996)))
        .collect();
    let mut solid: Vec<Tri> = Vec::new();
    let mut glass: Vec<Tri> = Vec::new();
    for (i, m) in world.meshes.iter().enumerate() {
        if m.look.opacity <= 0.0 {
            continue;
        }
        for t in m.triangles.iter() {
            let c: [(V3, [f32; 8]); 3] = t.map(|v| {
                let p = m.place.point(v.p);
                // Normals of an evenly scaled frame only turn.
                let n = unit(m.place.turn(v.n));
                (eye.seen(p), [p[0], p[1], p[2], n[0], n[1], n[2], v.uv[0], v.uv[1]])
            });
            // What lies behind the eye is cut off.
            let mut poly: Vec<(V3, [f32; 8])> = Vec::with_capacity(4);
            for k in 0..3 {
                let (a, b) = (&c[k], &c[(k + 1) % 3]);
                let (da, db) = (-a.0[2] - near, -b.0[2] - near);
                if da >= 0.0 {
                    poly.push(*a);
                }
                if (da >= 0.0) != (db >= 0.0) {
                    let f = da / (da - db);
                    poly.push((std::array::from_fn(|j| lerp(a.0[j], b.0[j], f)), std::array::from_fn(|j| lerp(a.1[j], b.1[j], f))));
                }
            }
            for k in 1..poly.len().max(2) - 1 {
                let c = [poly[0], poly[k], poly[k + 1]].map(|(p, v)| {
                    let k = -1.0 / p[2];
                    Corner { x: sw as f32 / 2.0 + p[0] * k * zoom, y: sh as f32 / 2.0 - p[1] * k * zoom, k, v: v.map(|v| v * k) }
                });
                let screen = ((c[1].x - c[0].x) * (c[2].y - c[0].y) - (c[2].x - c[0].x) * (c[1].y - c[0].y)).abs();
                if screen < 1e-6 {
                    continue;
                }
                let level = pictures[i].first().map_or(0, |p| {
                    let uv = c.map(|c| (c.v[6] / c.k * p.w as f32, c.v[7] / c.k * p.h as f32));
                    let texels = ((uv[1].0 - uv[0].0) * (uv[2].1 - uv[0].1) - (uv[2].0 - uv[0].0) * (uv[1].1 - uv[0].1)).abs();
                    ((texels / screen).max(1.0).log2() * 0.5).floor() as usize
                });
                let far = -(poly[0].0[2] + poly[k].0[2] + poly[k + 1].0[2]) / 3.0;
                let t = Tri { c, look: i, level: level.min(pictures[i].len().max(1) - 1), far };
                if clear[i] { glass.push(t) } else { solid.push(t) }
            }
        }
    }
    glass.sort_by(|a, b| b.far.total_cmp(&a.far));
    let deepest = solid.iter().chain(&glass).map(|t| t.far).fold(1.0f32, f32::max);

    let shade = |t: &Tri, k: f32, v: &[f32; 8]| -> Px {
        let look = &world.meshes[t.look].look;
        let z = 1.0 / k;
        let v = v.map(|x| x * z);
        let mut c = [look.color[0], look.color[1], look.color[2], 1.0];
        if let Some(p) = pictures[t.look].get(t.level) {
            let s = p.sample(v[6] * p.w as f32, v[7] * p.h as f32, Beyond::Stretch);
            c = [s[0] * c[0], s[1] * c[1], s[2] * c[2], s[3]];
        }
        if look.lit {
            let at = [v[0], v[1], v[2]];
            let to_eye = unit(sub(eye.at, at));
            let mut n = unit([v[3], v[4], v[5]]);
            if dot(n, to_eye) < 0.0 {
                n = n.map(|v| -v);
            }
            let (mut light, mut glow) = ([0.0f32; 3], [0.0f32; 3]);
            for l in &lights {
                let (d, color, k) = match l {
                    Light::Ambient { color } => {
                        (0..3).for_each(|i| light[i] += color[i]);
                        continue;
                    }
                    Light::Sun { from, color } => (*from, color, 1.0),
                    Light::Point { at: p, color, fall } => {
                        let d = sub(*p, at);
                        let far = dot(d, d).sqrt().max(1e-3);
                        (d.map(|v| v / far), color, 1.0 / far.powf(*fall))
                    }
                };
                let hit = dot(n, d).max(0.0) * k;
                let half = unit([d[0] + to_eye[0], d[1] + to_eye[1], d[2] + to_eye[2]]);
                let s = if hit > 0.0 { dot(n, half).max(0.0).powf(look.sharp) * look.shine * k } else { 0.0 };
                for i in 0..3 {
                    light[i] += color[i] * hit;
                    glow[i] += color[i] * s;
                }
            }
            for i in 0..3 {
                c[i] = c[i] * light[i] + glow[i] * c[3];
            }
        }
        if how.fog > 0.0 {
            let f = (z / deepest * how.fog).clamp(0.0, 1.0);
            for i in 0..3 {
                c[i] = lerp(c[i], how.background[i] * c[3], f);
            }
        }
        c.map(|v| v * look.opacity)
    };

    let mut img = Image::new(sw, sh, how.background);
    const BAND: usize = 32;
    img.px.par_chunks_mut(sw * BAND).enumerate().for_each(|(b, rows)| {
        let (y0, y1) = (b * BAND, (b * BAND + rows.len() / sw));
        let mut depth = vec![0.0f32; rows.len()];
        for (list, opaque) in [(&solid, true), (&glass, false)] {
            for t in list {
                let c = &t.c;
                let (lo, hi) = c.iter().fold((f32::MAX, f32::MIN), |m, c| (m.0.min(c.y), m.1.max(c.y)));
                if hi < y0 as f32 || lo > y1 as f32 {
                    continue;
                }
                let (x_lo, x_hi) = c.iter().fold((f32::MAX, f32::MIN), |m, c| (m.0.min(c.x), m.1.max(c.x)));
                let (x_lo, x_hi) = (x_lo.floor().max(0.0) as usize, (x_hi.ceil().max(0.0) as usize).min(sw));
                let area = (c[1].x - c[0].x) * (c[2].y - c[0].y) - (c[2].x - c[0].x) * (c[1].y - c[0].y);
                let edge = 1.2 * fine as f32;
                let side = |a: &Corner, b: &Corner| ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt() / area.abs();
                let widths = [side(&c[1], &c[2]), side(&c[2], &c[0]), side(&c[0], &c[1])];
                for y in (lo.floor().max(y0 as f32) as usize)..((hi.ceil().max(0.0) as usize).min(y1)) {
                    let py = y as f32 + 0.5;
                    for x in x_lo..x_hi {
                        let px = x as f32 + 0.5;
                        let w0 = ((c[1].x - px) * (c[2].y - py) - (c[2].x - px) * (c[1].y - py)) / area;
                        let w1 = ((c[2].x - px) * (c[0].y - py) - (c[0].x - px) * (c[2].y - py)) / area;
                        let w2 = 1.0 - w0 - w1;
                        if w0 < 0.0 || w1 < 0.0 || w2 < 0.0 {
                            continue;
                        }
                        if how.wires && w0 / widths[0] > edge && w1 / widths[1] > edge && w2 / widths[2] > edge {
                            continue;
                        }
                        let k = c[0].k * w0 + c[1].k * w1 + c[2].k * w2;
                        let i = (y - y0) * sw + x;
                        if k <= depth[i] {
                            continue;
                        }
                        let v: [f32; 8] = std::array::from_fn(|j| c[0].v[j] * w0 + c[1].v[j] * w1 + c[2].v[j] * w2);
                        let s = shade(t, k, &v);
                        if opaque {
                            depth[i] = k;
                            rows[i] = s;
                        } else {
                            rows[i] = over(rows[i], s, yc_core::BlendMode::Normal);
                        }
                    }
                }
            }
        }
    });
    if fine == 1 { img } else { img.resized(w, h) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn look(color: V3) -> Look {
        Look { color, opacity: 1.0, shine: 0.0, sharp: 20.0, lit: false, picture: None }
    }

    fn mesh(t: Vec<[Vertex; 3]>, look: Look, place: Frame3) -> Mesh {
        Mesh { triangles: Arc::new(t), look, place }
    }

    fn how() -> How {
        How { fine: 2, background: [0.0; 4], wires: false, fog: 0.0 }
    }

    #[test]
    fn perspective_puts_things_where_they_belong() {
        // At a distance of 2 with 90 degrees the picture is 4 high; a plane of 2 covers half.
        let mut w = World { camera: Some((Frame3 { at: [0.0, 0.0, 2.0], ..Default::default() }, 90.0)), ..Default::default() };
        w.meshes.push(mesh(solid(0, 2.0, 2.0, 1.0), look([1.0, 0.0, 0.0]), Frame3::default()));
        let i = render(&w, 200, 100, &how());
        let red = |x: usize, y: usize| i.at(x, y)[0] > 0.9;
        assert!(red(100, 50) && red(76, 26) && red(123, 73) && !red(73, 50) && !red(100, 23) && !red(127, 50));
        // Nearer things hide farther ones, whatever the order.
        w.meshes.insert(0, mesh(solid(0, 0.5, 0.5, 1.0), look([0.0, 1.0, 0.0]), Frame3 { at: [0.0, 0.0, 0.5], ..Default::default() }));
        w.meshes.push(mesh(solid(0, 4.0, 4.0, 1.0), look([0.0, 0.0, 1.0]), Frame3 { at: [0.0, 0.0, -1.0], ..Default::default() }));
        let i = render(&w, 200, 100, &how());
        assert!(i.at(100, 50)[1] > 0.9 && i.at(80, 50)[0] > 0.9 && i.at(73, 50)[2] > 0.9);
        // Something half behind the camera does not wrap around.
        w.meshes = vec![mesh(solid(0, 1.0, 100.0, 1.0), look([1.0; 3]), Frame3::new([0.0, -1.0, 0.0], [90.0, 0.0, 0.0], 1.0))];
        let i = render(&w, 200, 100, &how());
        assert!(i.at(100, 90)[0] > 0.9 && i.at(100, 40)[0] == 0.0);
    }

    #[test]
    fn solids_are_closed_and_look_outwards() {
        for s in 1..=5 {
            let t = solid(s, 1.0, 1.0, 1.0);
            // The volume by the divergence theorem is positive only when all sides face outwards.
            let v: f32 = t.iter().map(|t| dot(t[0].p, cross(t[1].p, t[2].p)) / 6.0).sum();
            let pi = std::f32::consts::PI;
            let want = [0.0, 1.0, pi / 6.0, pi / 4.0, pi / 12.0, 0.1393][s];
            assert!((v - want).abs() < want * 0.03, "{s}: {v}");
            assert!(t.iter().flatten().all(|v| (dot(v.n, v.n) - 1.0).abs() < 1e-3));
            let outward = t.iter().filter(|t| dot(cross(sub(t[1].p, t[0].p), sub(t[2].p, t[0].p)), t[0].n) >= -1e-6).count();
            assert_eq!(outward, t.len(), "{s}");
        }
    }

    #[test]
    fn letters_keep_their_holes() {
        // A square ring, one unit large with a hole of a half.
        let ring = vec![vec![(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)], vec![(0.25, 0.25), (0.25, 0.75), (0.75, 0.75), (0.75, 0.25)]];
        let [faces, sides] = letters(&[ring], 0.2);
        let all: Vec<_> = faces.iter().chain(&sides).copied().collect();
        let v: f32 = all.iter().map(|t| dot(t[0].p, cross(t[1].p, t[2].p)) / 6.0).sum();
        assert!((v - 0.75 * 0.2).abs() < 1e-4, "{v}");
        assert_eq!(sides.len(), 16);
    }

    #[test]
    fn light_comes_from_its_side() {
        let mut w = World { camera: Some((Frame3 { at: [0.0, 0.0, 3.0], ..Default::default() }, 40.0)), ..Default::default() };
        w.meshes.push(mesh(solid(2, 1.0, 1.0, 1.0), Look { lit: true, ..look([1.0; 3]) }, Frame3::default()));
        w.lights = vec![Light::Point { at: [5.0, 0.0, 1.0], color: [1.0; 3], fall: 0.0 }];
        let i = render(&w, 100, 100, &how());
        assert!(i.at(66, 50)[0] > i.at(50, 50)[0] + 0.3 && i.at(34, 50)[0] < 0.05);
        assert_eq!(i.at(5, 5), [0.0; 4]);
    }

    #[test]
    fn points_are_found_on_the_picture() {
        let o = Orbit { yaw: 90.0, pitch: 0.0, distance: 2.0, target: [0.0, 0.0, 0.0] };
        let c = o.camera();
        let mid = project(&c, 90.0, (200.0, 100.0), [0.0; 3]).unwrap();
        assert!((mid.0 - 100.0).abs() < 1e-3 && (mid.1 - 50.0).abs() < 1e-3);
        // From the right, what is behind the target in z lies to its right.
        let p = project(&c, 90.0, (200.0, 100.0), [0.0, 1.0, -1.0]).unwrap();
        assert!((p.0 - 125.0).abs() < 1e-3 && (p.1 - 25.0).abs() < 1e-3, "{p:?}");
        assert!(project(&c, 90.0, (200.0, 100.0), [3.0, 0.0, 0.0]).is_none());
        // The renderer agrees.
        let mut w = World { camera: Some((c, 90.0)), ..Default::default() };
        w.meshes.push(mesh(solid(2, 0.1, 0.1, 0.1), look([1.0; 3]), Frame3 { at: [0.0, 1.0, -1.0], ..Default::default() }));
        let i = render(&w, 200, 100, &how());
        assert!(i.at(125, 25)[0] > 0.9 && i.at(125, 33)[0] == 0.0);
        w.meshes = vec![ground()];
        w.camera = Some((Orbit::default().camera(), Orbit::ANGLE));
        assert!(render(&w, 200, 100, &how()).px.iter().filter(|p| p[3] > 0.1).count() > 500);
    }

    #[test]
    fn cameras_look_where_they_are_told() {
        let f = Frame3::look([3.0, 2.0, 1.0], [0.0; 3]);
        let p = f.seen([0.0; 3]);
        assert!(p[0].abs() < 1e-5 && p[1].abs() < 1e-5 && p[2] < 0.0);
        let g = Frame3::new([1.0, 2.0, 3.0], [30.0, 40.0, 50.0], 1.0);
        let q = g.seen(g.point([0.3, -0.2, 0.7]));
        assert!((q[0] - 0.3).abs() < 1e-5 && (q[1] + 0.2).abs() < 1e-5 && (q[2] - 0.7).abs() < 1e-5);
    }
}
