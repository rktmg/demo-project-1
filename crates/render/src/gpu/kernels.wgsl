// SPDX-License-Identifier: GPL-3.0-or-later
// The graphics card's version of effects.rs, grade.rs, transitions.rs and image.rs: the same
// formulas, so both give the same picture. A function `e_name(p)` returns the pixel at `p`
// (its middle, in pixels); the entry point `name` is made for it when the program starts.

@group(0) @binding(0) var<storage, read> P: array<f32>;
@group(0) @binding(1) var A: texture_2d<f32>;
@group(0) @binding(2) var B: texture_2d<f32>;
@group(0) @binding(3) var C: texture_2d<f32>;
@group(0) @binding(4) var D: texture_2d<f32>;
@group(0) @binding(5) var OUT: texture_storage_2d<rgba16float, write>;
@group(0) @binding(6) var<storage, read> T: array<u32>;
@group(0) @binding(7) var<storage, read_write> BYTES: array<u32>;

// Size of the output.
var<private> S: vec2<f32>;

const TAU: f32 = 6.283185307;
const PI: f32 = 3.141592654;

// An effect's values start behind the frame, the frame rate, and two free places.
fn v(i: i32) -> f32 { return P[i + 4]; }
fn frame() -> i32 { return i32(P[0]); }
fn time() -> f32 { return P[0] / max(P[1], 1.0); }
fn unit() -> f32 { return S.y / 1080.0; }
fn colour(i: i32) -> vec3<f32> { return vec3(v(i), v(i + 1), v(i + 2)); }
fn table(i: i32) -> f32 { return bitcast<f32>(T[i]); }
fn table4(i: i32) -> vec4<f32> { return vec4(table(i), table(i + 1), table(i + 2), table(i + 3)); }

fn luma(c: vec3<f32>) -> f32 { return dot(c, vec3(0.2126, 0.7152, 0.0722)); }
fn wrap(a: f32, b: f32) -> f32 { return a - b * floor(a / b); }
fn ease(a: f32, b: f32, x: f32) -> f32 {
  let t = clamp((x - a) / max(b - a, 1e-6), 0.0, 1.0);
  return t * t * (3.0 - 2.0 * t);
}
fn straight(p: vec4<f32>) -> vec3<f32> {
  if (p.a >= 0.9999) { return p.rgb; }
  if (p.a <= 1e-5) { return vec3(0.0); }
  return p.rgb / p.a;
}
fn extent(t: texture_2d<f32>) -> vec2<f32> { return vec2<f32>(textureDimensions(t)); }
fn near(t: texture_2d<f32>, x: i32, y: i32) -> vec4<f32> {
  let s = vec2<i32>(textureDimensions(t));
  return textureLoad(t, clamp(vec2(x, y), vec2(0), s - 1), 0);
}
fn here(t: texture_2d<f32>, p: vec2<f32>) -> vec4<f32> { return near(t, i32(p.x), i32(p.y)); }

const CLEAR: i32 = 0;
const REPEAT: i32 = 1;
const MIRROR: i32 = 2;
const STRETCH: i32 = 3;

fn fetch(t: texture_2d<f32>, x: i32, y: i32, beyond: i32) -> vec4<f32> {
  let s = vec2<i32>(textureDimensions(t));
  if (beyond == CLEAR && (x < 0 || y < 0 || x >= s.x || y >= s.y)) { return vec4(0.0); }
  if (beyond == REPEAT) {
    return textureLoad(t, vec2(((x % s.x) + s.x) % s.x, ((y % s.y) + s.y) % s.y), 0);
  }
  return near(t, x, y);
}
fn fold(x: f32, n: f32) -> f32 {
  let t = wrap(x, 2.0 * n);
  if (t > n) { return 2.0 * n - t; }
  return t;
}
fn tap(t: texture_2d<f32>, q: vec2<f32>, beyond: i32) -> vec4<f32> {
  let s = extent(t);
  var p = q;
  if (beyond == REPEAT) { p = vec2(wrap(p.x, s.x), wrap(p.y, s.y)); }
  if (beyond == MIRROR) { p = vec2(fold(p.x, s.x), fold(p.y, s.y)); }
  if (beyond == CLEAR && !(p.x > -0.5 && p.y > -0.5 && p.x < s.x + 0.5 && p.y < s.y + 0.5)) { return vec4(0.0); }
  // Far outside, whole numbers would overflow.
  p = clamp(p, vec2(-8.0), s + 8.0) - 0.5;
  let i = floor(p);
  let f = p - i;
  let c = vec2<i32>(i);
  let a = mix(fetch(t, c.x, c.y, beyond), fetch(t, c.x + 1, c.y, beyond), f.x);
  let b = mix(fetch(t, c.x, c.y + 1, beyond), fetch(t, c.x + 1, c.y + 1, beyond), f.x);
  return mix(a, b, f.y);
}

fn hash(x: i32, y: i32, z: i32) -> f32 {
  var h = (bitcast<u32>(x) * 0x8DA6B343u) ^ (bitcast<u32>(y) * 0xD8163841u) ^ (bitcast<u32>(z) * 0xCB1AB31Fu);
  h = (h ^ (h >> 13u)) * 0x5BD1E995u;
  h = (h ^ (h >> 15u)) * 0x27D4EB2Du;
  return f32((h ^ (h >> 14u)) & 0xFFFFu) / 65535.0;
}
fn plane(i: vec3<i32>, z: i32, u: vec2<f32>) -> f32 {
  let a = mix(hash(i.x, i.y, z), hash(i.x + 1, i.y, z), u.x);
  let b = mix(hash(i.x, i.y + 1, z), hash(i.x + 1, i.y + 1, z), u.x);
  return mix(a, b, u.y);
}
fn noise(x: f32, y: f32, z: f32) -> f32 {
  let p = vec3(x, y, z);
  let f = floor(p);
  let t = p - f;
  let u = t * t * (3.0 - 2.0 * t);
  let i = vec3<i32>(f);
  return mix(plane(i, i.z, u.xy), plane(i, i.z + 1, u.xy), u.z);
}
fn clouds(x: f32, y: f32, z: f32, detail: f32) -> f32 {
  var sum = 0.0;
  var total = 0.0;
  var size = 1.0;
  var k = 1.0;
  let whole = i32(floor(detail));
  for (var i = 0; i <= whole; i++) {
    var k2 = k;
    if (i == whole) { k2 = k * fract(detail); }
    sum += noise(x * size + f32(i) * 17.3, y * size - f32(i) * 9.1, z * sqrt(size)) * k2;
    total += k2;
    size *= 2.0;
    k *= 0.5;
  }
  return sum / max(total, 1e-6);
}

fn hsv(c: vec3<f32>) -> vec3<f32> {
  let hi = max(c.r, max(c.g, c.b));
  let lo = min(c.r, min(c.g, c.b));
  let d = hi - lo;
  if (d < 1e-6 || hi <= 0.0) { return vec3(0.0, 0.0, hi); }
  var h = 0.0;
  if (hi == c.r) { h = wrap((c.g - c.b) / d, 6.0); }
  else if (hi == c.g) { h = (c.b - c.r) / d + 2.0; }
  else { h = (c.r - c.g) / d + 4.0; }
  return vec3(h / 6.0, d / hi, hi);
}
fn from_hsv(c: vec3<f32>) -> vec3<f32> {
  let k = vec3(wrap(5.0 + c.x * 6.0, 6.0), wrap(3.0 + c.x * 6.0, 6.0), wrap(1.0 + c.x * 6.0, 6.0));
  return c.z - c.z * c.y * clamp(min(k, 4.0 - k), vec3(0.0), vec3(1.0));
}
fn hue_apart(a: f32, b: f32) -> f32 { return abs(wrap(a - b + 1.5, 1.0) - 0.5); }
fn screen(a: f32, b: f32) -> f32 { return a + b * max(1.0 - a, 0.0); }
fn screen3(a: vec3<f32>, b: vec3<f32>) -> vec3<f32> { return a + b * max(1.0 - a, vec3(0.0)); }

// ---- putting pictures together ------------------------------------------------------------

fn set_luma(c0: vec3<f32>, l: f32) -> vec3<f32> {
  var c = c0 + (l - luma(c0));
  let y = luma(c);
  let n = min(c.r, min(c.g, c.b));
  let x = max(c.r, max(c.g, c.b));
  if (n < 0.0) { c = y + (c - y) * y / max(y - n, 1e-6); }
  if (x > 1.0) { c = y + (c - y) * (1.0 - y) / max(x - y, 1e-6); }
  return c;
}
fn chroma(c: vec3<f32>) -> f32 { return max(c.r, max(c.g, c.b)) - min(c.r, min(c.g, c.b)); }
fn set_sat(c: vec3<f32>, s: f32) -> vec3<f32> {
  let n = min(c.r, min(c.g, c.b));
  let d = chroma(c);
  if (d < 1e-6) { return vec3(0.0); }
  return (c - n) / d * s;
}
fn hard(b: vec3<f32>, s: vec3<f32>) -> vec3<f32> {
  return select(1.0 - 2.0 * (1.0 - b) * (1.0 - s), 2.0 * b * s, s < vec3(0.5));
}
fn blend(mode: i32, b: vec3<f32>, s: vec3<f32>) -> vec3<f32> {
  switch (mode) {
    case 1: { return b + s; }
    case 2: { return b + s - b * s; }
    case 3: { return max(b, s); }
    case 4: { return b * s; }
    case 5: { return min(b, s); }
    case 6: { return hard(s, b); }
    case 7: {
      let low = b - (1.0 - 2.0 * s) * b * (1.0 - b);
      let d = select(sqrt(max(b, vec3(0.0))), ((16.0 * b - 12.0) * b + 4.0) * b, b <= vec3(0.25));
      return select(b + (2.0 * s - 1.0) * (d - b), low, s <= vec3(0.5));
    }
    case 8: { return abs(b - s); }
    case 9: { return hard(b, s); }
    case 10: { return select(min(b / max(1.0 - s, vec3(1e-4)), vec3(1.0)), vec3(0.0), b <= vec3(0.0)); }
    case 11: { return select(1.0 - min((1.0 - b) / max(s, vec3(1e-4)), vec3(1.0)), vec3(1.0), b >= vec3(1.0)); }
    case 12: { return b + s - 2.0 * b * s; }
    case 13: { return max(b - s, vec3(0.0)); }
    case 14: { return set_luma(set_sat(s, chroma(b)), luma(b)); }
    case 15: { return set_luma(set_sat(b, chroma(s)), luma(b)); }
    case 16: { return set_luma(s, luma(b)); }
    case 17: { return set_luma(b, luma(s)); }
    default: { return s; }
  }
}
fn over(d: vec4<f32>, s: vec4<f32>, mode: i32) -> vec4<f32> {
  let keep = 1.0 - s.a;
  if (mode == 0) { return s + d * keep; }
  if (s.a <= 0.0) { return d; }
  let m = blend(mode, straight(d), straight(s));
  return vec4(s.rgb * (1.0 - d.a) + d.rgb * keep + s.a * d.a * m, s.a + d.a * keep);
}

fn e_solid(p: vec2<f32>) -> vec4<f32> { return vec4(P[0], P[1], P[2], P[3]); }

// A picture that lies pixel on pixel.
fn e_place(p: vec2<f32>) -> vec4<f32> {
  let d = here(A, p);
  let q = p - vec2(P[0], P[1]);
  let s = extent(B);
  if (q.x < 0.0 || q.y < 0.0 || q.x >= s.x || q.y >= s.y) { return d; }
  return over(d, here(B, q) * P[2], i32(P[3]));
}

// 0 pivot, 2 cos sin, 4 zoom, 6 anchor, 8 low, 10 high, 12 half, 14 to source, 16 flip, 18 taps,
// 19 opacity, 20 mode
fn e_draw(p: vec2<f32>) -> vec4<f32> {
  let d = here(A, p);
  let c = P[2];
  let s = P[3];
  let zoom = vec2(P[4], P[5]);
  let q = p - vec2(P[0], P[1]);
  let at = vec2(q.x * c + q.y * s, -q.x * s + q.y * c) / zoom + vec2(P[6], P[7]);
  let low = vec2(P[8], P[9]);
  let high = vec2(P[10], P[11]);
  let e = min(min(at - low, high - at) * zoom + 0.5, vec2(1.0));
  if (e.x <= 0.0 || e.y <= 0.0) { return d; }
  let flip = vec2(P[16], P[17]);
  let half = vec2(P[12], P[13]);
  let k = vec2(P[14], P[15]);
  let n = i32(P[18]);
  var sum = vec4(0.0);
  for (var j = 0; j < n; j++) {
    for (var i = 0; i < n; i++) {
      let t = (vec2(f32(i), f32(j)) + 0.5) / f32(n) - 0.5;
      let u = at + vec2(t.x * c + t.y * s, -t.x * s + t.y * c) / zoom;
      sum += tap(B, (u * flip + half) * k, STRETCH);
    }
  }
  return over(d, sum / f32(n * n) * (P[19] * e.x * e.y), i32(P[20]));
}
fn e_mix(p: vec2<f32>) -> vec4<f32> { return mix(here(A, p), here(B, p), P[0]); }
// a * x + b * y, or the larger one of a and b * y.
fn e_add(p: vec2<f32>) -> vec4<f32> {
  let a = here(A, p);
  let b = here(B, p);
  if (P[2] > 0.5) { return max(a, b * P[1]); }
  return a * P[0] + b * P[1];
}
fn e_scale(p: vec2<f32>) -> vec4<f32> { return here(A, p) * P[0]; }
fn inside(p: vec2<f32>, b: vec2<f32>) -> f32 {
  let x = clamp(min(p.x - b.x, S.x - b.x - p.x) + 0.5, 0.0, 1.0);
  return x * clamp(min(p.y - b.y, S.y - b.y - p.y) + 0.5, 0.0, 1.0);
}
fn e_blanking(p: vec2<f32>) -> vec4<f32> {
  let a = here(A, p);
  let k = inside(p, vec2(P[0], P[1]));
  return vec4(a.rgb * k, max(a.a, 1.0 - k));
}

// ---- blur: three box passes along the rows, then along the columns ------------------------

fn box_step(t: vec4<f32>, a: vec4<f32>, b: vec4<f32>) -> vec4<f32> { return (t + (a + b) * P[1]) * P[2]; }

@compute @workgroup_size(1) fn blur_x(@builtin(workgroup_id) g: vec3<u32>) {
  let s = vec2<i32>(textureDimensions(OUT));
  let y = i32(g.x);
  if (y >= s.y) { return; }
  let r = i32(P[0]);
  var sum = vec4(0.0);
  for (var i = -r; i <= r; i++) { sum += near(A, i, y); }
  for (var x = 0; x < s.x; x++) {
    let b = near(A, x + r + 1, y);
    textureStore(OUT, vec2(x, y), box_step(sum, near(A, x - r - 1, y), b));
    sum += b - near(A, x - r, y);
  }
}
@compute @workgroup_size(1) fn blur_y(@builtin(workgroup_id) g: vec3<u32>) {
  let s = vec2<i32>(textureDimensions(OUT));
  let x = i32(g.x);
  if (x >= s.x) { return; }
  let r = i32(P[0]);
  var sum = vec4(0.0);
  for (var i = -r; i <= r; i++) { sum += near(A, x, i); }
  for (var y = 0; y < s.y; y++) {
    let b = near(A, x, y + r + 1);
    textureStore(OUT, vec2(x, y), box_step(sum, near(A, x, y - r - 1), b));
    sum += b - near(A, x, y - r);
  }
}

// ---- in and out ---------------------------------------------------------------------------

fn e_in8(p: vec2<f32>) -> vec4<f32> {
  let c = unpack4x8unorm(T[i32(p.y) * i32(S.x) + i32(p.x)]);
  return vec4(c.rgb * c.a, c.a);
}
fn e_in16(p: vec2<f32>) -> vec4<f32> {
  let i = (i32(p.y) * i32(S.x) + i32(p.x)) * 2;
  let c = vec4(unpack2x16unorm(T[i]), unpack2x16unorm(T[i + 1]));
  return vec4(c.rgb * c.a, c.a);
}
fn e_in32(p: vec2<f32>) -> vec4<f32> { return table4((i32(p.y) * i32(S.x) + i32(p.x)) * 4); }

@compute @workgroup_size(8, 8) fn out8(@builtin(global_invocation_id) g: vec3<u32>) {
  let s = textureDimensions(A);
  if (g.x >= s.x || g.y >= s.y) { return; }
  let c = clamp(textureLoad(A, vec2<i32>(g.xy), 0).rgb, vec3(0.0), vec3(1.0));
  let b = vec3<u32>(c * 255.0 + 0.5);
  BYTES[g.y * s.x + g.x] = b.r | (b.g << 8u) | (b.b << 16u) | 0xFF000000u;
}
// 16 bits; straight colour with its alpha when P[0] is set, else on black.
@compute @workgroup_size(8, 8) fn out16(@builtin(global_invocation_id) g: vec3<u32>) {
  let s = textureDimensions(A);
  if (g.x >= s.x || g.y >= s.y) { return; }
  let p = textureLoad(A, vec2<i32>(g.xy), 0);
  var c = vec4(p.rgb, 1.0);
  if (P[0] > 0.5) { c = vec4(straight(p), p.a); }
  let i = (g.y * s.x + g.x) * 2u;
  BYTES[i] = pack2x16unorm(c.rg);
  BYTES[i + 1u] = pack2x16unorm(c.ba);
}
@compute @workgroup_size(8, 8) fn out32(@builtin(global_invocation_id) g: vec3<u32>) {
  let s = textureDimensions(A);
  if (g.x >= s.x || g.y >= s.y) { return; }
  let p = textureLoad(A, vec2<i32>(g.xy), 0);
  let i = (g.y * s.x + g.x) * 4u;
  for (var c = 0u; c < 4u; c++) { BYTES[i + c] = bitcast<u32>(p[c]); }
}

// ---- effects ------------------------------------------------------------------------------

fn e_directional(p: vec2<f32>) -> vec4<f32> {
  let len = v(0) * unit();
  let d = vec2(cos(radians(v(1))), sin(radians(v(1)))) * len;
  let n = clamp(i32(ceil(len)), 1, 64);
  var s = vec4(0.0);
  for (var i = 0; i < n; i++) { s += tap(A, p + d * ((f32(i) + 0.5) / f32(n) - 0.5), STRETCH); }
  return s / f32(n);
}
fn e_zoom_blur(p: vec2<f32>) -> vec4<f32> {
  let c = vec2(v(1), v(2)) * S;
  var s = vec4(0.0);
  for (var i = 0; i < 32; i++) { s += tap(A, c + (p - c) * (1.0 + ((f32(i) + 0.5) / 32.0 - 0.5) * v(0)), STRETCH); }
  return s / 32.0;
}
fn e_lens_blur(p: vec2<f32>) -> vec4<f32> {
  let r = v(0) * unit();
  if (r < 0.3) { return here(A, p); }
  let n = clamp(i32(r * r * 0.8), 16, 96);
  var s = vec4(0.0);
  var total = 0.0;
  for (var i = 0; i < n; i++) {
    let a = f32(i) * 2.399963;
    let d = sqrt((f32(i) + 0.5) / f32(n)) * r;
    let q = tap(A, p + vec2(cos(a), sin(a)) * d, STRETCH);
    let k = 1.0 + v(1) * 8.0 * ease(0.6, 1.0, luma(q.rgb));
    s += q * k;
    total += k;
  }
  return s / total;
}
fn e_tilt_shift(p: vec2<f32>) -> vec4<f32> {
  let d2 = p - vec2(S.x / 2.0, v(1) * S.y);
  let d = abs(d2.y * cos(radians(v(4))) - d2.x * sin(radians(v(4)))) / S.y;
  let t = clamp((d - v(2) / 2.0) / v(3), 0.0, 1.0);
  if (t < 0.5) { return mix(here(A, p), here(B, p), t * 2.0); }
  return mix(here(B, p), here(C, p), t * 2.0 - 1.0);
}
fn e_sharpen(p: vec2<f32>) -> vec4<f32> {
  let a = here(A, p);
  return vec4(max(a.rgb + (a.rgb - here(B, p).rgb) * v(0), vec3(0.0)), max(a.a, 0.0));
}
fn e_ycc(p: vec2<f32>) -> vec4<f32> {
  let a = here(A, p);
  let y = luma(a.rgb);
  return vec4(y, a.b - y, a.r - y, a.a);
}
fn e_denoise(p: vec2<f32>) -> vec4<f32> {
  let r = clamp(i32(floor(v(1) * max(unit(), 0.4) + 0.5)), 1, 8);
  let sy = 0.004 + v(0) * 0.12;
  let sc = 0.004 + v(2) * 0.2;
  let space = 1.0 / f32(r * r);
  let i = vec2<i32>(p);
  let c = near(A, i.x, i.y);
  var s = vec3(0.0);
  var kl = 0.0;
  var kc = 0.0;
  for (var y = -r; y <= r; y++) {
    for (var x = -r; x <= r; x++) {
      let q = near(A, i.x + x, i.y + y);
      let w = exp(-f32(x * x + y * y) * space);
      let dl = (q.x - c.x) / sy;
      let d = q.yz - c.yz;
      let wl = w * exp(-dl * dl);
      let wc = w * exp(-dot(d, d) / (sc * sc) - dl * dl * 0.25);
      s += vec3(q.x * wl, q.y * wc, q.z * wc);
      kl += wl;
      kc += wc;
    }
  }
  let y = s.x / kl;
  let red = s.z / kc + y;
  let blue = s.y / kc + y;
  return vec4(red, (y - 0.2126 * red - 0.0722 * blue) / 0.7152, blue, c.a);
}
fn e_highlights(p: vec2<f32>) -> vec4<f32> {
  let a = here(A, p);
  return a * ease(P[0], P[1], luma(a.rgb));
}
fn e_glow(p: vec2<f32>) -> vec4<f32> {
  let a = here(A, p);
  let g = here(B, p) * 0.5 + here(C, p) * 0.5;
  return vec4(screen3(a.rgb, g.rgb * v(2) * colour(3)), max(min(a.a + g.a * v(2), 1.0), a.a));
}
fn e_rays(p: vec2<f32>) -> vec4<f32> {
  let a = here(A, p);
  let c = vec2(v(3), v(4)) * S;
  var r = vec4(0.0);
  for (var i = 0; i < 48; i++) {
    let t = (f32(i) + 0.5) / 48.0;
    r += tap(B, c + (p - c) * (1.0 - t * v(1)), CLEAR) * (1.0 - t);
  }
  return vec4(screen3(a.rgb, r.rgb / 48.0 * 2.0 * v(2)), a.a);
}
fn ghost(p: vec2<f32>, s: vec2<f32>, k: f32, t: f32, r: f32, b: f32) -> f32 {
  let g = length(p - (s + (S / 2.0 - s) * t)) / S.y / k;
  return b * (1.0 - ease(r * 0.85, r, g)) * (0.55 + 0.45 * g / r);
}
fn e_flare(p: vec2<f32>) -> vec4<f32> {
  let a = here(A, p);
  let k = v(1);
  let s = vec2(v(2), v(3)) * S;
  let d = length(p - s) / S.y / k;
  var o = (exp(-d * d * 260.0) * 1.4 + 0.045 / (d + 0.05)) * colour(4);
  let q = abs(p - s) / S.y / k;
  o += exp(-q.y * 90.0) * exp(-q.x * 2.2) * 0.5 * vec3(0.5, 0.7, 1.0);
  o += exp(-pow((d - 0.33) * 34.0, 2.0)) * 0.12 * vec3(0.9, 0.6, 0.4);
  o += ghost(p, s, k, 0.45, 0.035, 0.13) * vec3(0.4, 0.9, 0.6);
  o += ghost(p, s, k, 0.8, 0.06, 0.08) * vec3(0.9, 0.6, 0.3);
  o += ghost(p, s, k, 1.35, 0.09, 0.09) * vec3(0.4, 0.5, 1.0);
  o += ghost(p, s, k, 1.75, 0.045, 0.14) * vec3(1.0, 0.5, 0.6);
  o += ghost(p, s, k, 2.2, 0.15, 0.05) * vec3(0.5, 0.9, 1.0);
  return vec4(screen3(a.rgb, o * v(0)), a.a);
}
fn e_vignette(p: vec2<f32>) -> vec4<f32> {
  let a = here(A, p);
  let d = length(p - S / 2.0) / (length(S) / 2.0);
  return vec4(a.rgb * (1.0 - v(0) * ease(v(1) - v(2) / 2.0, v(1) + v(2) / 2.0, d)), a.a);
}

// Effects that change each colour alone. P[2] says which.
fn e_colour(p: vec2<f32>) -> vec4<f32> {
  let a = here(A, p);
  if (a.a <= 1e-5) { return a; }
  let c = straight(a);
  var o = c;
  switch (i32(P[2])) {
    case 0: { o = mix(c, 1.0 - c, v(0)); }
    case 1: { o = mix(c, vec3(dot(c, vec3(v(1), v(2), v(3)))), v(0)); }
    case 2: { o = mix(c, mix(colour(1), colour(4), clamp(luma(c), 0.0, 1.0)), v(0)); }
    case 3: {
      let f = hsv(colour(0));
      let t = hsv(colour(3));
      let h = hsv(c);
      let d = hue_apart(h.x, f.x) * 2.0 + abs(h.y - f.y) * 0.35 + (1.0 - min(h.y / 0.15, 1.0));
      let k = 1.0 - ease(v(6), v(6) + max(v(7), 0.001), d);
      if (k > 0.0) {
        let n = from_hsv(vec3(wrap(h.x + t.x - f.x, 1.0), min(h.y * t.y / max(f.y, 0.05), 1.0), h.z * t.z / max(f.z, 0.05)));
        o = mix(c, n, k);
      }
    }
    case 4: { o = vec3(dot(c, colour(0)), dot(c, colour(3)), dot(c, colour(6))); }
    case 5: {
      let n = max(floor(v(0) + 0.5) - 1.0, 1.0);
      o = floor(c * n + 0.5) / n;
    }
    default: {}
  }
  return vec4(o * a.a, a.a);
}
fn even(first: i32, n: i32, x: f32) -> f32 {
  let y = clamp(x, 0.0, 1.0) * f32(n - 1);
  let i = min(i32(y), n - 2);
  return mix(table(first + i), table(first + i + 1), y - f32(i));
}
// Table: the camera's curve, then the tone curve, both P[0] long; the matrix is in P[4..].
fn e_space(p: vec2<f32>) -> vec4<f32> {
  let a = here(A, p);
  if (a.a <= 1e-5) { return a; }
  let c = straight(a);
  let n = i32(P[0]);
  let l = vec3(even(0, n, c.r), even(0, n, c.g), even(0, n, c.b));
  let m = max(vec3(dot(l, colour(0)), dot(l, colour(3)), dot(l, colour(6))), vec3(0.0));
  let q = sqrt(sqrt(m / 64.0));
  return vec4(vec3(even(n, n, q.r), even(n, n, q.g), even(n, n, q.b)) * a.a, a.a);
}
fn e_chroma_key(p: vec2<f32>) -> vec4<f32> {
  let q = here(A, p);
  let c = straight(q);
  let h = hsv(c);
  let tol = v(1) / 360.0;
  let soft = v(2) / 360.0;
  let d = hue_apart(h.x, v(0) / 360.0);
  let nearby = 1.0 - ease(tol, tol + max(soft, 1e-4), d);
  let a = q.a * (1.0 - nearby * ease(0.12, 0.35, h.y));
  let reach = 1.0 - ease(tol, tol + soft + 20.0 / 360.0, d);
  return vec4(mix(c, vec3(luma(c)), v(3) * reach) * a, a);
}
fn e_alpha(p: vec2<f32>) -> vec4<f32> { return vec4(here(A, p).a); }
// The edge of the blurred alpha B moves to where it crosses P[0].
fn e_spread(p: vec2<f32>) -> vec4<f32> {
  let a = ease(P[0] - P[1], P[0] + P[1], here(B, p).a);
  return vec4(straight(here(A, p)) * a, a);
}
fn e_soften(p: vec2<f32>) -> vec4<f32> {
  let q = here(A, p);
  let a = min(q.a, ease(0.25, 1.0, here(B, p).a));
  return vec4(straight(q) * a, a);
}
fn e_luma_key(p: vec2<f32>) -> vec4<f32> {
  let q = here(A, p);
  let y = luma(straight(q));
  let soft = max(v(2), 1e-4);
  var k = ease(v(0) - soft, v(0), y) * (1.0 - ease(v(1), v(1) + soft, y));
  if (v(3) > 0.5) { k = 1.0 - k; }
  return q * k;
}
fn e_blocks(p: vec2<f32>) -> vec4<f32> {
  let s = vec2<i32>(textureDimensions(A));
  let b = P[0];
  let i = floor(p);
  let from0 = min(vec2<i32>(floor(i * b + 0.5)), s);
  let to0 = min(vec2<i32>(floor((i + 1.0) * b + 0.5)), s);
  var sum = vec4(0.0);
  var n = 0.0;
  for (var y = from0.y; y < to0.y; y++) {
    for (var x = from0.x; x < to0.x; x++) {
      sum += near(A, x, y);
      n += 1.0;
    }
  }
  return sum / max(n, 1.0);
}
fn e_mosaic(p: vec2<f32>) -> vec4<f32> {
  let i = vec2<i32>(floor(floor(p) / P[0]));
  return near(A, i.x, i.y);
}
fn grain(p: vec2<f32>, c: i32) -> f32 {
  let z = f32(frame() * 7 + c * 1013);
  return (noise(p.x, p.y, z) + noise(p.x, p.y, z + 3.0) - 1.0) * 1.6;
}
fn e_grain(p: vec2<f32>) -> vec4<f32> {
  let a = here(A, p);
  let g = floor(p) / max(v(1) * unit(), 0.75);
  let y = luma(a.rgb);
  let k = v(0) * 0.36 * (0.35 + 2.6 * max(y * (1.0 - y), 0.0)) * a.a;
  var n = vec3(grain(g, 0));
  if (v(2) > 0.5) { n = vec3(n.x, grain(g, 1), grain(g, 2)); }
  return vec4(max(a.rgb + n * k, vec3(0.0)), a.a);
}
fn e_emboss(p: vec2<f32>) -> vec4<f32> {
  let a = here(A, p);
  let d = vec2(cos(radians(v(1))), sin(radians(v(1)))) * max(unit(), 0.75);
  let e = luma(tap(A, p + d, STRETCH).rgb) - luma(tap(A, p - d, STRETCH).rgb);
  return vec4(mix(a.rgb, vec3(clamp(0.5 + e * v(0), 0.0, 1.0) * a.a), v(2)), a.a);
}
fn lum_at(x: i32, y: i32) -> f32 { return luma(near(A, x, y).rgb); }
fn e_edges(p: vec2<f32>) -> vec4<f32> {
  let a = here(A, p);
  let x = i32(p.x);
  let y = i32(p.y);
  let gx = lum_at(x + 1, y - 1) + 2.0 * lum_at(x + 1, y) + lum_at(x + 1, y + 1) - lum_at(x - 1, y - 1) - 2.0 * lum_at(x - 1, y) - lum_at(x - 1, y + 1);
  let gy = lum_at(x - 1, y + 1) + 2.0 * lum_at(x, y + 1) + lum_at(x + 1, y + 1) - lum_at(x - 1, y - 1) - 2.0 * lum_at(x, y - 1) - lum_at(x + 1, y - 1);
  var g = min(length(vec2(gx, gy)) * v(0), 1.0);
  if (v(2) > 0.5) { g = 1.0 - g; }
  if (v(1) > 0.5) { return vec4(a.rgb * g, a.a); }
  return vec4(vec3(g * a.a), a.a);
}
fn e_grey(p: vec2<f32>) -> vec4<f32> { return vec4(luma(straight(here(A, p)))); }
fn e_sketch(p: vec2<f32>) -> vec4<f32> {
  let a = here(A, p);
  let c = straight(a);
  let l = luma(c);
  let g = pow(clamp(l / max(here(B, p).r, 0.02), 0.0, 1.0), v(1));
  var o = vec3(g);
  if (v(2) > 0.5) { o = min(c / max(l, 0.05) * 0.5 + 0.5, vec3(1.0)) * g; }
  return vec4(o * a.a, a.a);
}
fn dots(p: vec2<f32>, angle: f32, size: f32, ch: i32) -> f32 {
  let s = sin(radians(angle));
  let k = cos(radians(angle));
  let u = vec2(p.x * k + p.y * s, -p.x * s + p.y * k);
  let c = (floor(u / size) + 0.5) * size;
  let q = tap(A, vec2(c.x * k - c.y * s, c.x * s + c.y * k), STRETCH);
  var l = luma(q.rgb);
  if (ch < 3) { l = q[ch]; }
  let r = sqrt(1.0 - clamp(l, 0.0, 1.0)) * size * 0.72;
  return clamp(length(u - c) - r + 0.5, 0.0, 1.0);
}
fn e_halftone(p: vec2<f32>) -> vec4<f32> {
  let a = here(A, p);
  let size = max(v(0) * unit(), 2.0);
  var o = vec3(0.0);
  if (v(2) > 0.5) {
    o = vec3(dots(p, v(1) + 15.0, size, 0), dots(p, v(1) + 75.0, size, 1), dots(p, v(1), size, 2));
  } else {
    o = vec3(dots(p, v(1), size, 3));
  }
  return vec4(o * a.a, a.a);
}
fn e_old_tv(p: vec2<f32>) -> vec4<f32> {
  let size = max(v(1) * unit(), 1.0);
  let n = p / S * 2.0 - 1.0;
  let u = n * (1.0 + v(2) * n.yx * n.yx);
  let s = (u + 1.0) / 2.0 * S;
  let edge = clamp(min(1.0 - abs(u.x), 1.0 - abs(u.y)) * S.y / 2.0 + 0.5, 0.0, 1.0);
  let a = tap(A, s, STRETCH);
  let g = tap(B, s, STRETCH);
  let line = 1.0 - v(0) * (0.5 - 0.5 * cos(s.y / size * TAU));
  let t = wrap(s.x / size * 0.75, 3.0);
  let d = abs(t - vec3(0.5, 1.5, 2.5));
  let q = min(d, 3.0 - d);
  let mask = 1.0 - v(0) * 0.35 * vec3(ease(0.4, 1.2, q.x), ease(0.4, 1.2, q.y), ease(0.4, 1.2, q.z));
  return vec4(screen3(a.rgb * line * mask, g.rgb * v(3) * 0.6) * edge, max(a.a, 0.0) * edge);
}
fn e_vhs(p: vec2<f32>) -> vec4<f32> {
  let k = v(0);
  let bleed = v(1) * unit() * k;
  let f = frame();
  let y = floor(p.y);
  let row = y / max(unit(), 0.1);
  let shake = (noise(row / 9.0, f32(f) * 0.9, 3.0) - 0.5) * 7.0 * unit() * k;
  let at = (fract(f32(f) * 0.011) * 1.3 - 0.15) * S.y;
  let band = v(3) * k * (1.0 - ease(0.0, 0.05 * S.y, abs(y - at)));
  let tear = band * (noise(row / 2.0, f32(f), 9.0) - 0.3) * 90.0 * unit();
  let s = vec2(p.x + shake + tear, p.y);
  let a = tap(B, s, STRETCH);
  let c = tap(C, s - vec2(bleed * 0.5, 0.0), STRETCH);
  let ya = luma(a.rgb);
  let yc = luma(c.rgb);
  let i = vec2<i32>(p);
  let n = (hash(i.x / 2, i.y, f) - 0.5) * v(2) * 0.28 + band * (hash(i.x / 6, i.y, f + 77) * 0.7);
  return vec4(max(mix(a.rgb, ya + (c.rgb - yc) * 0.95, k) + n * a.a, vec3(0.0)), a.a);
}
fn e_glitch(p: vec2<f32>) -> vec4<f32> {
  let k = v(0);
  let size = max(v(1) * unit(), 2.0);
  let split = v(2) * unit();
  let step = i32(floor(time() * v(3)));
  let row = i32(floor((floor(p.y) + 0.5) / size));
  let hit = hash(row, step, 1) < k * 0.55;
  let fine = hash(i32(p.y) / 3, step, 5) < k * 0.08;
  var dx = 0.0;
  if (hit || fine) { dx = (hash(row, step, 2) - 0.5) * S.x * 0.25 * k; }
  var s = split * 0.25 * k;
  if (hit) { s = split; }
  let q = p + vec2(dx, 0.0);
  let g = tap(A, q, REPEAT);
  return vec4(tap(A, q + vec2(s, 0.0), REPEAT).r, g.g, tap(A, q - vec2(s, 0.0), REPEAT).b, g.a);
}
fn e_damage(p: vec2<f32>) -> vec4<f32> {
  let f = frame();
  let jitter = v(3) * unit();
  let a = tap(A, p + vec2((hash(f, 1, 1) - 0.5) * jitter, (hash(f, 2, 1) - 0.5) * jitter * 1.6), STRETCH);
  let light = 1.0 + (hash(f, 3, 1) - 0.5) * v(2) * 0.5;
  var add = 0.0;
  for (var i = 0; i < 7; i++) {
    if (hash(i, f / 9, 21) < v(0) * 0.8) {
      let x = (hash(i, f / 9, 22) + (hash(i, f, 23) - 0.5) * 0.004) * S.x;
      let r = (0.6 + hash(i, f, 24)) * unit();
      add += select(-0.5, 0.45, hash(i, 0, 25) > 0.3) * (1.0 - min(abs(p.x - x) / r, 1.0));
    }
  }
  for (var i = 0; i < 26; i++) {
    if (hash(i, f, 31) < v(1) * 0.7) {
      let r = (1.0 + pow(hash(i, f, 34), 3.0) * 9.0) * unit();
      let c = vec2(hash(i, f, 32), hash(i, f, 33)) * S;
      let d = length((p - c) * vec2(1.0, 1.3)) / r;
      if (d < 1.6) {
        add += select(-0.8, 0.8, hash(i, f, 35) > 0.5) * (1.0 - ease(0.6, 1.2 + 0.4 * noise(p.x / r, p.y / r, c.x), d));
      }
    }
  }
  return vec4(max(a.rgb * light + add * a.a, vec3(0.0)), max(a.a, 0.0));
}
fn e_letterbox(p: vec2<f32>) -> vec4<f32> { return mix(vec4(colour(1), 1.0), here(A, p), inside(p, vec2(P[2], P[3]))); }
fn e_shadow(p: vec2<f32>) -> vec4<f32> {
  let d = v(0) * unit() * vec2(cos(radians(v(1))), sin(radians(v(1))));
  let a = tap(B, p - d, CLEAR).a * v(3);
  return over(vec4(colour(4) * a, a), here(A, p), 0);
}
fn e_outline(p: vec2<f32>) -> vec4<f32> {
  let q = here(A, p);
  let a = max(here(B, p).a, q.a) * v(1);
  return over(vec4(colour(2) * a, a), q, 0);
}
fn e_corners(p: vec2<f32>) -> vec4<f32> {
  let r = min(v(0) * unit(), min(S.x, S.y) / 2.0);
  let d = abs(p - S / 2.0) - S / 2.0 + r;
  let e = length(max(d, vec2(0.0))) + min(max(d.x, d.y), 0.0) - r;
  return here(A, p) * clamp(0.5 - e / max(v(1) * unit(), 1.0), 0.0, 1.0);
}
fn e_aberration(p: vec2<f32>) -> vec4<f32> {
  let k = v(0) * unit();
  var d = vec2(cos(radians(v(2))), sin(radians(v(2)))) * k;
  if (v(1) > 0.5) { d = (p - S / 2.0) / (S.x / 2.0) * k; }
  let g = tap(A, p, STRETCH);
  return vec4(tap(A, p - d, STRETCH).r, g.g, tap(A, p + d, STRETCH).b, g.a);
}

// Effects that only move pixels. P[2] says which.
fn e_warp(p: vec2<f32>) -> vec4<f32> {
  let mid = S / 2.0;
  switch (i32(P[2])) {
    case 0: {
      let d = (p - mid) / v(1);
      return tap(A, mid + d * (1.0 + v(0) * dot(d, d) / dot(mid, mid)), CLEAR);
    }
    case 1: {
      let s = sin(radians(v(3)));
      let c = cos(radians(v(3)));
      let d = sin(((p.x * c + p.y * s) / max(v(1) * unit(), 1.0) + time() * v(2)) * TAU) * v(0) * unit();
      return tap(A, p + vec2(-s, c) * d, MIRROR);
    }
    case 2: {
      let d = p - vec2(v(3), v(4)) * S;
      let r = max(length(d), 1e-3);
      let a = sin((r / max(v(1) * unit(), 1.0) - time() * v(2)) * TAU) * v(0) * unit() * exp(-r / S.y);
      return tap(A, p + d / r * a, MIRROR);
    }
    case 3: {
      let m = vec2(v(2), v(3)) * S;
      let d = p - m;
      let t = max(1.0 - length(d) / (v(1) * S.y), 0.0);
      let a = radians(v(0)) * t * t;
      return tap(A, m + vec2(d.x * cos(a) - d.y * sin(a), d.x * sin(a) + d.y * cos(a)), STRETCH);
    }
    case 4: {
      let m = vec2(v(2), v(3)) * S;
      let d = p - m;
      let r = min(length(d) / (v(1) * S.y), 1.0);
      return tap(A, m + d * (1.0 - v(0) * (1.0 - r * r) * (1.0 - r * r) * 0.9), STRETCH);
    }
    case 5: {
      let e = v(1) * S;
      var q = p;
      switch (i32(v(0))) {
        case 0: { if (p.x > e.x) { q.x = 2.0 * e.x - p.x; } }
        case 1: { if (p.x < e.x) { q.x = 2.0 * e.x - p.x; } }
        case 2: { if (p.y > e.y) { q.y = 2.0 * e.y - p.y; } }
        default: { if (p.y < e.y) { q.y = 2.0 * e.y - p.y; } }
      }
      return tap(A, q, STRETCH);
    }
    case 6: {
      let wedge = TAU / max(floor(v(0) + 0.5), 1.0);
      let d = (p - mid) / v(2);
      var a = wrap(atan2(d.y, d.x) + radians(v(1)), wedge);
      if (a > wedge / 2.0) { a = wedge - a; }
      return tap(A, vec2(v(3), v(4)) * S + length(d) * vec2(cos(a), sin(a)), MIRROR);
    }
    case 7: {
      // The matrix comes ready made.
      let q = p / S;
      let k = v(6) * q.x + v(7) * q.y + v(8);
      if (k <= 1e-6) { return vec4(0.0); }
      return tap(A, vec2(v(0) * q.x + v(1) * q.y + v(2), v(3) * q.x + v(4) * q.y + v(5)) / k * S, CLEAR);
    }
    case 8: {
      // Shift, angle and zoom of the camera.
      let q = (p - mid) / v(3);
      let s = sin(v(2));
      let c = cos(v(2));
      return tap(A, vec2(q.x * c - q.y * s, q.x * s + q.y * c) + mid + vec2(v(0), v(1)), MIRROR);
    }
    case 9: {
      let n = vec2(v(0), v(1));
      var b = REPEAT;
      if (v(2) > 0.5) { b = MIRROR; }
      let q = floor(p);
      return (tap(A, (q + vec2(0.25, 0.25)) * n, b) + tap(A, (q + vec2(0.75, 0.25)) * n, b)
        + tap(A, (q + vec2(0.25, 0.75)) * n, b) + tap(A, (q + vec2(0.75, 0.75)) * n, b)) * 0.25;
    }
    default: { return here(A, p); }
  }
}
fn e_strobe(p: vec2<f32>) -> vec4<f32> {
  let a = here(A, p);
  return mix(a, vec4(colour(2) * a.a, a.a), v(5));
}

// ---- grades -------------------------------------------------------------------------------

fn key_parts(c: vec3<f32>) -> vec3<f32> {
  let hi = max(c.r, max(c.g, c.b));
  return vec3(hsv(c).x, clamp(chroma(c) / max(hi, 0.12), 0.0, 1.0), luma(c));
}
fn row(first: i32, n: i32, x: f32) -> vec4<f32> {
  let y = max(x, 0.0);
  let i = min(i32(y), n - 1);
  return mix(table4(first + i * 4), table4(first + i * 4 + 4), y - f32(i));
}
const TONE: i32 = 2048;
const CURVE: i32 = 1024;
const CURVES_AT: i32 = 8196;
const HUES_AT: i32 = 12296;
const LUT_AT: i32 = 16396;

fn lut_at(x: i32, y: i32, z: i32, n: i32) -> vec3<f32> {
  let i = LUT_AT + (x + n * (y + n * z)) * 3;
  return vec3(table(i), table(i + 1), table(i + 2));
}
// 20 mix, 21 size, 22 one axis per channel, 23 lowest, 26 highest
fn lut(c: vec3<f32>) -> vec3<f32> {
  let n = i32(P[21]);
  let lo = vec3(P[23], P[24], P[25]);
  let q = clamp((c - lo) / (vec3(P[26], P[27], P[28]) - lo), vec3(0.0), vec3(1.0)) * f32(n - 1);
  let i = min(vec3<i32>(q), vec3(n - 2));
  let f = q - vec3<f32>(i);
  if (P[22] > 0.5) {
    return vec3(
      mix(table(LUT_AT + i.x * 3), table(LUT_AT + i.x * 3 + 3), f.x),
      mix(table(LUT_AT + i.y * 3 + 1), table(LUT_AT + i.y * 3 + 4), f.y),
      mix(table(LUT_AT + i.z * 3 + 2), table(LUT_AT + i.z * 3 + 5), f.z));
  }
  let o = lut_at(i.x, i.y, i.z, n);
  let e = lut_at(i.x + 1, i.y + 1, i.z + 1, n);
  var a = vec3(1, 0, 0);
  var b = vec3(1, 1, 0);
  var k = f;
  if (f.r > f.g) {
    if (f.g > f.b) { a = vec3(1, 0, 0); b = vec3(1, 1, 0); k = f.rgb; }
    else if (f.r > f.b) { a = vec3(1, 0, 0); b = vec3(1, 0, 1); k = f.rbg; }
    else { a = vec3(0, 0, 1); b = vec3(1, 0, 1); k = f.brg; }
  } else {
    if (f.b > f.g) { a = vec3(0, 0, 1); b = vec3(0, 1, 1); k = f.bgr; }
    else if (f.b > f.r) { a = vec3(0, 1, 0); b = vec3(0, 1, 1); k = f.gbr; }
    else { a = vec3(0, 1, 0); b = vec3(1, 1, 0); k = f.grb; }
  }
  let p1 = lut_at(i.x + a.x, i.y + a.y, i.z + a.z, n);
  let p2 = lut_at(i.x + b.x, i.y + b.y, i.z + b.z, n);
  return o * (1.0 - k.x) + p1 * (k.x - k.y) + p2 * (k.y - k.z) + e * k.z;
}
// 0 works at all, 1 beside another node, 2 joins as a layer, 3 blend mode, 4 key amount,
// 5 has a key, 6 boost, 7 has hue curves, 8.. matrix
fn grade_colour(c0: vec3<f32>) -> vec3<f32> {
  let q = (c0 + 0.5) * f32(TONE) / 2.0;
  let t = vec3(row(0, TONE, q.r).r, row(0, TONE, q.g).g, row(0, TONE, q.b).b);
  var c = vec3(dot(t, vec3(P[8], P[9], P[10])), dot(t, vec3(P[11], P[12], P[13])), dot(t, vec3(P[14], P[15], P[16])));
  if (P[6] != 0.0) {
    let k = key_parts(c);
    c = k.z + (c - k.z) * (1.0 + P[6] * (1.0 - k.y));
  }
  let x = clamp(c, vec3(0.0), vec3(1.0));
  let u = x * f32(CURVE);
  c = vec3(row(CURVES_AT, CURVE, u.r).r, row(CURVES_AT, CURVE, u.g).g, row(CURVES_AT, CURVE, u.b).b) + c - x;
  if (P[7] > 0.5) {
    let k = key_parts(c);
    let h = row(HUES_AT, CURVE, clamp(k.x, 0.0, 1.0) * f32(CURVE));
    let coloured = min(k.y / 0.08, 1.0);
    let by_luma = row(HUES_AT, CURVE, clamp(k.z, 0.0, 1.0) * f32(CURVE)).a;
    let sat = mix(1.0, h.y, coloured) * by_luma * row(CURVES_AT, CURVE, k.y * f32(CURVE)).a;
    let co = cos(h.x * TAU);
    let si = sin(h.x * TAU) / sqrt(3.0);
    let o = (1.0 - co) / 3.0;
    let d = c - k.z;
    let r = vec3(
      dot(d, vec3(co + o, o - si, o + si)),
      dot(d, vec3(o + si, co + o, o - si)),
      dot(d, vec3(o - si, o + si, co + o)));
    c = (k.z + (r - luma(r)) * sat) * exp2(h.z * coloured * min(k.y * 1.5, 1.0));
  }
  if (P[20] > 0.0) { c = mix(c, lut(c), P[20]); }
  return c;
}
// A: the picture so far, B: what the node was given, C: its key, D: B after blur and detail
fn e_grade(p: vec2<f32>) -> vec4<f32> {
  let so_far = here(A, p);
  var o = here(D, p);
  if (P[0] > 0.5 && o.a > 1e-5) { o = vec4(grade_colour(straight(o)) * o.a, o.a); }
  var k = P[4];
  if (P[5] > 0.5) { k *= here(C, p).a; }
  if (P[1] < 0.5) { return vec4(mix(so_far.rgb, o.rgb, k), so_far.a); }
  if (P[2] > 0.5) {
    let b = straight(so_far);
    return vec4(mix(b, blend(i32(P[3]), b, straight(o)), k) * so_far.a, so_far.a);
  }
  return vec4(so_far.rgb + (o.rgb - here(B, p).rgb) * k, so_far.a);
}
fn e_shown(p: vec2<f32>) -> vec4<f32> {
  let c = here(A, p);
  let k = here(B, p).a;
  if (P[0] > 0.5) { return vec4(k, k, k, 1.0); }
  let grey = min(luma(c.rgb) * 0.5 + 0.25 * c.a, 1.0);
  return vec4(mix(vec3(grey), c.rgb, k), c.a);
}
fn e_detail(p: vec2<f32>) -> vec4<f32> {
  let q = here(A, p);
  let b = luma(here(B, p).rgb);
  let d = clamp(luma(q.rgb) - b, -0.25, 0.25) * P[0] * clamp(4.0 * b * (1.0 - b), 0.0, 1.0);
  return vec4(q.rgb + d, q.a);
}
fn e_crisp(p: vec2<f32>) -> vec4<f32> {
  let q = here(A, p);
  return vec4(q.rgb + (q.rgb - here(B, p).rgb) * P[0], q.a);
}
fn soft_edge(d: f32, soft: f32) -> f32 {
  if (d <= 0.0) { return 1.0; }
  if (d >= soft) { return 0.0; }
  return 1.0 - d / soft;
}
fn e_qualifier(p: vec2<f32>) -> vec4<f32> {
  let c = key_parts(straight(here(A, p)));
  var h = 1.0;
  if (P[1] < 1.0) {
    h = soft_edge(hue_apart(c.x, P[0]) - P[1] / 2.0, max(P[2], 1e-4)) * min(c.y / 0.04, 1.0);
  }
  let s = soft_edge(max(P[3] - c.y, c.y - P[4]), max(P[5], 1e-4));
  let l = soft_edge(max(P[6] - c.z, c.z - P[7]), max(P[8], 1e-4));
  return vec4(clamp((h * s * l - P[9]) / max(1.0 - P[9] - P[10], 1e-3), 0.0, 1.0));
}
// A: the qualifier's key. Windows of 16 numbers each from P[4]; drawn paths are in B, C and D.
// 0 count, 1 invert the qualifier, 2 outside, 3 has a qualifier
fn e_windows(p: vec2<f32>) -> vec4<f32> {
  let at = vec2((p.x - S.x / 2.0) / S.y, p.y / S.y - 0.5);
  var all = 1.0;
  for (var i = 0; i < i32(P[0]); i++) {
    let w = 4 + i * 16;
    let kind = i32(P[w]);
    var k = 0.0;
    if (kind >= 3) {
      if (kind == 3) { k = here(B, p).a; } else if (kind == 4) { k = here(C, p).a; } else { k = here(D, p).a; }
    } else {
      let d = at - vec2(P[w + 1], P[w + 2]);
      let half = max(vec2(P[w + 3], P[w + 4]), vec2(1e-4));
      let s = P[w + 5];
      let c = P[w + 6];
      let u = vec2(d.x * c + d.y * s, -d.x * s + d.y * c) / P[w + 7];
      var far = u.y;
      if (kind == 0) {
        let k0 = length(u / half);
        let k1 = length(u / (half * half));
        if (k1 < 1e-6) { far = -min(half.x, half.y); } else { far = k0 * (k0 - 1.0) / k1; }
      } else if (kind == 1) {
        let r = P[w + 10] * min(half.x, half.y);
        let q = abs(u) - half + r;
        far = length(max(q, vec2(0.0))) + min(max(q.x, q.y), 0.0) - r;
      }
      k = ease(0.0, 1.0, clamp(0.5 - far * P[w + 7] / max(P[w + 8], 1e-4), 0.0, 1.0));
    }
    if (P[w + 11] > 0.5) { k = 1.0 - k; }
    k *= P[w + 9];
    let how = i32(P[w + 12]);
    if (how == 0) { if (i == 0) { all = k; } else { all = max(all, k); } }
    else if (how == 1) { all = all * (1.0 - k); }
    else { all = min(all, k); }
  }
  if (P[3] > 0.5) {
    var q = here(A, p).a;
    if (P[1] > 0.5) { q = 1.0 - q; }
    all *= q;
  }
  if (P[2] > 0.5) { all = 1.0 - all; }
  return vec4(all);
}

// ---- transitions: P[0] kind, P[1] part of the way -----------------------------------------

fn smoother(t: f32) -> f32 { return t * t * (3.0 - 2.0 * t); }
fn wipe(kind: i32, q: vec2<f32>, aspect: f32) -> f32 {
  let c = vec2((q.x - 0.5) * aspect, q.y - 0.5);
  let far = sqrt(aspect * aspect + 1.0) / 2.0;
  switch (kind) {
    case 5: { return clamp((clouds(q.x * aspect * 5.0, q.y * 5.0, 0.0, 5.0) - 0.5) * 1.7 + 0.5, 0.0, 1.0); }
    case 7: { return 1.0 - q.x; }
    case 8: { return q.x; }
    case 9: { return 1.0 - q.y; }
    case 10: { return q.y; }
    case 11: { return (q.x + q.y) / 2.0; }
    case 12: { return wrap(atan2(c.x, -c.y) / TAU, 1.0); }
    case 13: { return abs(q.x - 0.5) * 2.0; }
    case 14: { return fract(q.y * 10.0); }
    case 15: {
      let x = q.x * 12.0 * aspect / 1.777;
      return (fract(x) + wrap(floor(x) + floor(q.y * 7.0), 2.0)) / 2.0;
    }
    case 16: { return length(c) / far; }
    case 17: { return (abs(c.x) + abs(c.y)) / (aspect / 2.0 + 0.5); }
    case 18: { return length(c) / (0.72 + 0.28 * cos(atan2(c.x, -c.y) * 5.0)) / (far / 0.44); }
    default: { return -1.0; }
  }
}
fn spun(t: texture_2d<f32>, p: vec2<f32>, a: f32, z: f32) -> vec4<f32> {
  let d = (p - S / 2.0) / z;
  return tap(t, S / 2.0 + vec2(d.x * cos(a) + d.y * sin(a), -d.x * sin(a) + d.y * cos(a)), MIRROR);
}
fn e_transition(p: vec2<f32>) -> vec4<f32> {
  let kind = i32(P[0]);
  let t = P[1];
  let a = here(A, p);
  let b = here(B, p);
  let w = wipe(kind, p / S, S.x / S.y);
  if (w >= 0.0) { return mix(a, b, clamp((t * 1.02 - w) / 0.02, 0.0, 1.0)); }
  let hump = sin(t * PI);
  switch (kind) {
    case 1: {
      return min(a * min(2.0 - 2.0 * t, 1.0) + b * min(2.0 * t, 1.0), max(max(a, b), vec4(1.0)));
    }
    case 3, 4: {
      let c = vec4(vec3(f32(kind - 3)), 1.0);
      var s = a;
      if (t >= 0.5) { s = b; }
      return mix(s, c, 1.0 - abs(2.0 * t - 1.0));
    }
    case 6: {
      let block = max(S.y / 9.0 * hump, 1.0);
      let r = (p - S / 2.0) / block;
      let q = sign(r) * floor(abs(r) + 0.5) * block + S / 2.0;
      return mix(tap(A, q, STRETCH), tap(B, q, STRETCH), ease(0.35, 0.65, t));
    }
    case 19: { return over(a, tap(B, p - vec2((1.0 - smoother(t)) * S.x, 0.0), CLEAR), 0); }
    case 20: { return over(a, tap(B, p - vec2(0.0, (1.0 - smoother(t)) * S.y), CLEAR), 0); }
    case 21: {
      let d = (1.0 - smoother(t)) * S.x;
      if (p.x < d) { return tap(A, p + vec2(S.x - d, 0.0), STRETCH); }
      return tap(B, p - vec2(d, 0.0), STRETCH);
    }
    case 22: {
      let d = (1.0 - smoother(t)) * S.y;
      if (p.y < d) { return tap(A, p + vec2(0.0, S.y - d), STRETCH); }
      return tap(B, p - vec2(0.0, d), STRETCH);
    }
    case 23: {
      let d = smoother(t) * S.x / 2.0;
      if (abs(p.x - S.x / 2.0) < d) { return b; }
      var x = p.x - d;
      if (p.x < S.x / 2.0) { x = p.x + d; }
      return over(b, tap(A, vec2(x, p.y), CLEAR), 0);
    }
    case 24: { return mix(tap(A, S / 2.0 + (p - S / 2.0) / (1.0 + 2.5 * t * t), STRETCH), b, smoother(t)); }
    case 25: {
      let k = ease(0.3, 0.7, t);
      let r = hash(i32(p.x), i32(p.y), 3);
      var s = vec4(0.0);
      for (var i = 0; i < 24; i++) {
        let q = S / 2.0 + (p - S / 2.0) * (1.0 - (f32(i) + r) / 24.0 * hump * 0.45);
        s += mix(tap(A, q, STRETCH), tap(B, q, STRETCH), k);
      }
      return s / 24.0;
    }
    case 26: {
      let e = smoother(t);
      let h = sin(e * PI);
      var s = vec4(0.0);
      for (var i = 0; i < 8; i++) {
        let d = (f32(i) / 8.0 - 0.5) * h * 0.22;
        s += mix(spun(A, p, e * PI + d, 1.0 + 0.6 * h), spun(B, p, (e - 1.0) * PI + d, 1.0 + 0.6 * h), ease(0.4, 0.6, t));
      }
      return s / 8.0;
    }
    case 27: {
      let e = t * t * t * (t * (t * 6.0 - 15.0) + 10.0);
      let speed = 30.0 * t * t * (1.0 - t) * (1.0 - t);
      var s = vec4(0.0);
      for (var i = 0; i < 24; i++) {
        let x = p.x / S.x + e * 3.0 + ((f32(i) + 0.5) / 24.0 - 0.5) * speed * 0.35;
        if (x < 1.5) { s += tap(A, vec2(x * S.x, p.y), MIRROR); } else { s += tap(B, vec2((x - 3.0) * S.x, p.y), MIRROR); }
      }
      return s / 24.0;
    }
    case 28: {
      let step = i32(t * 14.0);
      let line = i32(p.y / S.y * 26.0);
      var q = p;
      if (hash(line, step, 11) < hump) { q.x += (hash(line, step, 12) - 0.5) * S.x * 0.3 * hump; }
      let d = vec2(S.x * 0.02 * hump, 0.0);
      if (hash(line, step, 13) * 0.6 + 0.2 < t) {
        let g = tap(B, q, MIRROR);
        return vec4(tap(B, q + d, MIRROR).r, g.g, tap(B, q - d, MIRROR).b, g.a);
      }
      let g = tap(A, q, MIRROR);
      return vec4(tap(A, q + d, MIRROR).r, g.g, tap(A, q - d, MIRROR).b, g.a);
    }
    case 29: {
      let m = mix(a, b, ease(0.35, 0.65, t));
      let n = clouds(p.x / S.y * 1.1 - t * 1.6, p.y / S.y * 0.8, t * 1.3, 2.0);
      let glow = min(hump * 1.5 * ease(0.25, 0.85, n + hump * 0.35), 1.4);
      let warm = vec3(1.0, 0.55, 0.2);
      let g = glow * (warm + (1.0 - warm) * ease(0.7, 1.4, glow)) * m.a;
      return vec4(m.rgb + g * (1.0 - min(m.rgb, vec3(1.0))), m.a);
    }
    default: { return mix(a, b, t); }
  }
}

// ---- generators: P[2] kind ----------------------------------------------------------------

fn stripe(d: f32, r: f32) -> f32 { return clamp(1.0 - max(abs(d - r) * S.y - 2.0 * unit(), 0.0), 0.0, 1.0); }
fn e_generate(p: vec2<f32>) -> vec4<f32> {
  let i = floor(p);
  let c = p - S / 2.0;
  switch (i32(P[2])) {
    case 0: {
      let d = vec2(cos(radians(v(1))), sin(radians(v(1))));
      var t = length(c) / length(S) * 2.0;
      if (v(0) < 0.5) { t = dot(c, d) / (abs(S.x * d.x) / 2.0 + abs(S.y * d.y) / 2.0) / 2.0 + 0.5; }
      return vec4(mix(colour(2), colour(5), clamp(t + v(8), 0.0, 1.0)), 1.0);
    }
    case 2: {
      let q = floor(i / max(v(0) * unit(), 1.0));
      if (wrap(q.x + q.y, 2.0) < 0.5) { return vec4(colour(1), 1.0); }
      return vec4(colour(4), 1.0);
    }
    case 3: {
      let s = max(v(0) * unit(), 2.0);
      let u = vec2(wrap(c.x, s), wrap(c.y, s));
      let d = min(min(u.x, s - u.x), min(u.y, s - u.y));
      return vec4(mix(colour(5), colour(2), clamp(v(1) * unit() / 2.0 - d + 0.5, 0.0, 1.0)), 1.0);
    }
    case 4: {
      let s = max(v(0) * unit(), 1.0);
      let n = clouds(i.x / s, i.y / s, time() * v(3), v(1));
      return vec4(mix(colour(4), colour(7), clamp((n - 0.5) * v(2) * 2.0 + 0.5, 0.0, 1.0)), 1.0);
    }
    case 5: {
      let q = vec2<i32>(i / max(v(0) * unit(), 1.0));
      let r = hash(q.x, q.y, frame());
      if (v(1) > 0.5) { return vec4(r, hash(q.x, q.y, frame() + 5000), hash(q.x, q.y, frame() + 9000), 1.0); }
      return vec4(r, r, r, 1.0);
    }
    default: {
      let d = length(c) / S.y;
      let a = wrap(atan2(c.x, -c.y) / TAU, 1.0);
      let marks = max(max(stripe(d, 0.4), stripe(d, 0.36)), max(stripe(c.x / S.y, 0.0), stripe(c.y / S.y, 0.0)));
      let back = colour(4);
      return vec4(mix(mix(back, colour(1), select(1.0, 0.78, a < fract(time()))), back, marks), 1.0);
    }
  }
}

// ---- nodes of the Compositing page --------------------------------------------------------

// B where the mask C is, A elsewhere.
fn e_through(p: vec2<f32>) -> vec4<f32> { return mix(here(A, p), here(B, p), clamp(here(C, p).a, 0.0, 1.0)); }

// Operators of the Merge node: 1 in, 2 held out, 3 atop, 4 either one.
fn e_operate(p: vec2<f32>) -> vec4<f32> {
  let d = here(A, p);
  let s = here(B, p);
  let how = i32(P[0]);
  let ks = select(1.0 - d.a, d.a, how == 1 || how == 3);
  let kd = select(0.0, 1.0 - s.a, how >= 3);
  return s * ks + d * kd;
}

// A round (P[11] = 1) or cornered mask, joined to the one before it (P[10] < 0: there is none).
fn e_shape(p: vec2<f32>) -> vec4<f32> {
  let q = p - vec2(P[0], P[1]);
  let u = vec2(q.x * P[5] + q.y * P[4], -q.x * P[4] + q.y * P[5]);
  let h = vec2(P[2], P[3]);
  var d = 0.0;
  if (P[11] > 0.5) {
    let k0 = length(u / h);
    let k1 = length(u / (h * h));
    d = select(k0 * (k0 - 1.0) / max(k1, 1e-9), -min(h.x, h.y), k1 < 1e-9);
  } else {
    let r = P[7];
    let e = abs(u) - h + r;
    d = length(max(e, vec2(0.0))) + min(max(e.x, e.y), 0.0) - r;
  }
  var k = clamp(0.5 - d, 0.0, 1.0);
  if (P[6] > 1.0) { k = ease(0.0, 1.0, 0.5 - d / P[6]); }
  if (P[9] > 0.5) { k = 1.0 - k; }
  k *= P[8];
  let how = i32(P[10]);
  if (how < 0) { return vec4(k); }
  let b = clamp(here(A, p).a, 0.0, 1.0);
  if (how == 0) { return vec4(b + k - b * k); }
  if (how == 1) { return vec4(b * (1.0 - k)); }
  if (how == 2) { return vec4(b * k); }
  return vec4(k);
}

// The Color Corrector: gain, lift, gamma, contrast, saturation, a turn of the hue, a tint.
fn e_correct(p: vec2<f32>) -> vec4<f32> {
  let a = here(A, p);
  if (a.a <= 1e-5) { return a; }
  let i = straight(a);
  var c = max(i * P[0] + P[1] * (1.0 - i), vec3(0.0));
  c = (pow(c, vec3(P[2])) - 0.5) * P[3] + 0.5;
  c = vec3(dot(vec3(P[5], P[6], P[7]), c), dot(vec3(P[8], P[9], P[10]), c), dot(vec3(P[11], P[12], P[13]), c));
  let y = luma(c);
  c = (y + (c - y) * P[4]) * vec3(P[14], P[15], P[16]);
  return vec4(c * a.a, a.a);
}

// Brightness, contrast, gamma and alpha.
fn e_light(p: vec2<f32>) -> vec4<f32> {
  let a = here(A, p);
  let c = pow(max((straight(a) - 0.5) * P[1] + 0.5 + P[0], vec3(0.0)), vec3(P[2]));
  let k = a.a * P[3];
  return vec4(c * k, k);
}
