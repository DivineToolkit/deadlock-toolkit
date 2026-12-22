//! Every vertex attribute of a vertex buffer, decoded as typed values.
//!
//! The packed normal and tangent (`NORMAL` in R32_UINT) unpack as `meshsystem.dll` `sub_1800328D0` does, its 8-bit
//! form as `sub_18002CE90` does; plain formats read as DXGI defines them; blend elements as the mesh packer stores
//! them (see [`Model::vertices`]).

use std::f32::consts::TAU;

use crate::budget::Budget;
use crate::buffer::BufferInfo;
use crate::error::{Error, Result};
use crate::layout::{Format, VertexElement};
use crate::model::{BufferAt, BufferList, Model};
use crate::skin;

/// An element's values after the engine's unpacking.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum Values {
    /// Float, half, unorm and snorm formats read as DXGI defines them, `width` per vertex.
    Float { width: usize, data: Vec<f32> },
    /// Uint and sint formats, `width` per vertex.
    Int { width: usize, data: Vec<i64> },
    /// `NORMAL` in R32_UINT, or in R8G8B8A8_UNORM (8-bit octahedral): the normal and the tangent with its handedness sign (+1 or -1) in `w`.
    TangentFrame { normals: Vec<[f32; 3]>, tangents: Vec<[f32; 4]> },
    /// `BLENDINDICES` as the mesh packer stores them, `width` slots per vertex.
    Joints { width: usize, data: Vec<u16> },
    /// `BLENDWEIGHT` in 0..=1, `width` slots per vertex.
    Weights { width: usize, data: Vec<f32> },
    /// The stored bytes, `width` per vertex: a format the crate does not decode.
    Raw { width: usize, data: Vec<u8> },
}

/// One element of a vertex layout with its decoded values.
#[derive(Debug, Clone, PartialEq)]
pub struct Attribute {
    pub element: VertexElement,
    pub values: Values,
}

/// Every attribute of one vertex buffer.
#[derive(Debug, Clone, PartialEq, Default)]
#[non_exhaustive]
pub struct VertexData {
    /// Number of vertices.
    pub count: usize,
    pub attributes: Vec<Attribute>,
}

impl VertexData {
    /// The attribute with this semantic (any case) and semantic index.
    pub fn get(&self, semantic: &str, index: u32) -> Option<&Attribute> {
        self.attributes.iter().find(|a| a.element.semantic_index == index && a.element.semantic.eq_ignore_ascii_case(semantic))
    }

    fn floats<const N: usize>(&self, semantic: &str, index: u32) -> Option<Vec<[f32; N]>> {
        match &self.get(semantic, index)?.values {
            Values::Float { width, data } if *width >= N => Some(data.chunks_exact(*width).map(|c| std::array::from_fn(|k| c[k])).collect()),
            _ => None,
        }
    }

    /// `POSITION` in model space, as stored.
    pub fn positions(&self) -> Option<Vec<[f32; 3]>> {
        self.floats("POSITION", 0)
    }

    /// Unit normals: from the packed tangent frame or a float `NORMAL`.
    pub fn normals(&self) -> Option<Vec<[f32; 3]>> {
        match &self.get("NORMAL", 0)?.values {
            Values::TangentFrame { normals, .. } => Some(normals.clone()),
            _ => self.floats("NORMAL", 0),
        }
    }

    /// Tangents with the handedness sign in `w`: from the packed tangent frame, else a float `TANGENT` of 4.
    pub fn tangents(&self) -> Option<Vec<[f32; 4]>> {
        if let Some(Values::TangentFrame { tangents, .. }) = self.get("NORMAL", 0).map(|a| &a.values) {
            return Some(tangents.clone());
        }
        self.floats("TANGENT", 0)
    }

    /// Texture coordinates of set `set` (`TEXCOORD` with that semantic index), as stored.
    pub fn uv(&self, set: u32) -> Option<Vec<[f32; 2]>> {
        self.floats("TEXCOORD", set)
    }

    /// `COLOR` of set `set` as stored (unorm 0..=1, not converted from sRGB).
    pub fn color(&self, set: u32) -> Option<Vec<[f32; 4]>> {
        self.floats("COLOR", set)
    }
}

/// Unpacks a 32-bit tangent frame as `meshsystem.dll` `sub_1800328D0`: the normal from an octahedral pair
/// (bits 12..22 and 22..32), the tangent as an angle (bits 1..12) about it from the basis of `sub_180030EA0`, the sign in bit 0.
pub fn unpack_tangent_frame(p: u32) -> ([f32; 3], [f32; 4]) {
    let unit = |b: u32| {
        let f = b as f32 / 1023.0;
        f + f - 1.0
    };
    let sign = |v: f32| if v >= 0.0 { 1.0 } else { -1.0 };
    let (mut x, mut y) = (unit((p >> 12) & 0x3FF), unit(p >> 22));
    let (ax, ay) = (x.abs(), y.abs());
    let z = 1.0 - (ax + ay);
    if z < 0.0 {
        x = (1.0 - ay) * sign(x);
        y = (1.0 - ax) * sign(y);
    }
    // |x| + |y| + |z| >= 1 here, so the length is never near zero.
    let inv = 1.0 / (z * z + y * y + x * x).sqrt();
    let n = [x * inv, y * inv, z * inv];
    let r = basis(n);
    let (s, c) = ((((p >> 1) & 0x7FF) as f32 / 2047.0) * TAU).sin_cos();
    let t = [(n[1] * r[2] - r[1] * n[2]) * s + r[0] * c, (n[2] * r[0] - r[2] * n[0]) * s + r[1] * c, (n[0] * r[1] - n[1] * r[0]) * s + r[2] * c];
    (n, [t[0], t[1], t[2], if p & 1 != 0 { 1.0 } else { -1.0 }])
}

// The first vector of the engine's orthonormal basis about `n` (`sub_180030EA0`).
fn basis(n: [f32; 3]) -> [f32; 3] {
    let s = if n[2] < 0.0 { -1.0 } else { 1.0 };
    let a = -1.0 / (n[2] + s);
    let b = n[0] * n[1] * a;
    [n[0] * s * n[0] * a + 1.0, b * s, -s * n[0]]
}

// Unpacks the 8-bit frame as `meshsystem.dll` `sub_18002CE90` does: bytes 0 and 1 the normal, 2 and 3 the tangent.
// Each byte holds a magnitude and two signs: of its own axis, and of z (first of a pair) or the bitangent (last byte).
fn unpack_byte_frame(b: [u8; 4]) -> ([f32; 3], [f32; 4]) {
    let split = |v: f32, bias: f32| if v < 0.0 { (-1.0, -v - 1.0 - bias) } else { (1.0, v - bias) };
    let axis = |b: u8| {
        let (outer, v) = split(f32::from(b) - 128.0, 64.0);
        let (inner, v) = split(v, 0.0);
        (outer, inner, v / 63.0)
    };
    let pair = |a: u8, b: u8| {
        let ((z_sign, x_sign, x), (last, y_sign, y)) = (axis(a), axis(b));
        let z = 1.0 - x - y;
        let inv = 1.0 / (y * y + x * x + z * z).sqrt();
        ([inv * x_sign * x, inv * y_sign * y, inv * z_sign * z], last)
    };
    let ((n, _), (t, w)) = (pair(b[0], b[1]), pair(b[2], b[3]));
    (n, [t[0], t[1], t[2], w])
}

/// A half float as IEEE 754 binary16.
pub(crate) fn half(h: u16) -> f32 {
    let sign = if h & 0x8000 != 0 { -1.0 } else { 1.0 };
    let e = i32::from((h >> 10) & 0x1F);
    let m = f32::from(h & 0x3FF);
    match e {
        0 => sign * m * (2f32).powi(-24),
        31 if m == 0.0 => sign * f32::INFINITY,
        31 => f32::NAN,
        _ => sign * (1.0 + m / 1024.0) * (2f32).powi(e - 15),
    }
}

/// How a plain DXGI format stores its components.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    F32,
    F16,
    Unorm,
    Snorm,
    Uint,
    Sint,
}

// (components, bytes per component, kind) for the plain formats.
fn plain(f: Format) -> Option<(usize, usize, Kind)> {
    use Kind::*;
    Some(match f.0 {
        2 => (4, 4, F32),
        3 => (4, 4, Uint),
        4 => (4, 4, Sint),
        6 => (3, 4, F32),
        7 => (3, 4, Uint),
        8 => (3, 4, Sint),
        10 => (4, 2, F16),
        11 => (4, 2, Unorm),
        12 => (4, 2, Uint),
        13 => (4, 2, Snorm),
        14 => (4, 2, Sint),
        16 => (2, 4, F32),
        17 => (2, 4, Uint),
        18 => (2, 4, Sint),
        28 => (4, 1, Unorm),
        30 => (4, 1, Uint),
        31 => (4, 1, Snorm),
        32 => (4, 1, Sint),
        34 => (2, 2, F16),
        35 => (2, 2, Unorm),
        36 => (2, 2, Uint),
        37 => (2, 2, Snorm),
        38 => (2, 2, Sint),
        41 => (1, 4, F32),
        42 => (1, 4, Uint),
        43 => (1, 4, Sint),
        49 => (2, 1, Unorm),
        50 => (2, 1, Uint),
        51 => (2, 1, Snorm),
        52 => (2, 1, Sint),
        54 => (1, 2, F16),
        56 => (1, 2, Unorm),
        57 => (1, 2, Uint),
        58 => (1, 2, Snorm),
        59 => (1, 2, Sint),
        61 => (1, 1, Unorm),
        62 => (1, 1, Uint),
        63 => (1, 1, Snorm),
        64 => (1, 1, Sint),
        _ => return None,
    })
}

// One component: little-endian, `size` bytes.
fn component(b: &[u8], size: usize, kind: Kind) -> (f32, i64) {
    let u = b.iter().take(size).rev().fold(0u64, |a, &x| (a << 8) | u64::from(x));
    let bits = (size * 8) as u32;
    let s = if bits < 64 && u >> (bits - 1) & 1 == 1 { u as i64 - (1i64 << bits) } else { u as i64 };
    let max = ((1u64 << bits) - 1) as f32;
    let smax = ((1u64 << (bits - 1)) - 1) as f32;
    match kind {
        Kind::F32 => (f32::from_bits(u as u32), 0),
        Kind::F16 => (half(u as u16), 0),
        Kind::Unorm => (u as f32 / max, 0),
        // DXGI maps the most negative value to -1 too.
        Kind::Snorm => ((s as f32 / smax).max(-1.0), 0),
        Kind::Uint => (0.0, u as i64),
        Kind::Sint => (0.0, s),
    }
}

/// What one element decodes to, before reading the vertices.
enum Plan {
    Plain(usize, usize, Kind),
    Frame { bytes: bool },
    Joints(skin::Indices),
    Weights { slots: usize, wide: bool },
    Bgra,
    Rgb10a2,
    Raw(usize),
}

impl Plan {
    // Output bytes per vertex.
    fn cost(&self) -> u64 {
        (match self {
            Plan::Plain(n, _, Kind::Uint | Kind::Sint) => 8 * n,
            Plan::Plain(n, ..) => 4 * n,
            Plan::Frame { .. } => 28,
            Plan::Joints(p) => 2 * p.slots,
            Plan::Weights { slots, .. } => 4 * slots,
            Plan::Bgra | Plan::Rgb10a2 => 16,
            Plan::Raw(w) => *w,
        }) as u64
    }
}

fn is(e: &VertexElement, names: &[&str]) -> bool {
    names.iter().any(|n| e.semantic.eq_ignore_ascii_case(n))
}

impl Model<'_> {
    /// Decodes every element of a vertex buffer's layout. Elements whose format the crate does not decode are
    /// returned as [`Values::Raw`]. The output counts against the buffer limit.
    pub fn attributes(&self, at: BufferAt) -> Result<VertexData> {
        let mesh = match at {
            BufferAt::List { mesh, list: BufferList::Vertex, .. } | BufferAt::Vbib { mesh, index: false, .. } => mesh,
            _ => return Err(Error::Vertex { at, semantic: "POSITION", reason: "is in no render vertex buffer" }),
        };
        let info = self.mesh_infos(mesh)?.into_iter().find(|b| b.at == at).ok_or(Error::NoBuffer(at))?;
        self.attributes_of(&info, &mut Budget::new(self.limits.buffer_limit()))
    }

    // The attributes of a render vertex buffer, their decoded size counted first.
    pub(crate) fn attributes_of(&self, info: &BufferInfo, budget: &mut Budget) -> Result<VertexData> {
        let bad = |semantic: &'static str, reason: &'static str| Error::Vertex { at: info.at, semantic, reason };
        let layout = info.layout.as_ref().ok_or(bad("POSITION", "missing: the buffer has no layout"))?;
        if !layout.fits() {
            return Err(bad("POSITION", "an element lies outside the vertex"));
        }
        let blend = layout.elements.iter().find(|e| e.semantic_index == 0 && is(e, &["BLENDINDICES"])).and_then(|e| skin::indices(e.format.0));
        let plans: Vec<Plan> = layout
            .elements
            .iter()
            .map(|e| {
                let size = e.format.size().unwrap_or(0) as usize;
                if is(e, &["BLENDINDICES"]) && e.semantic_index == 0 {
                    if let Some(p) = skin::indices(e.format.0) {
                        return Plan::Joints(p);
                    }
                } else if is(e, &["BLENDWEIGHT", "BLENDWEIGHTS"]) && e.semantic_index == 0 {
                    if let Some(wide) = blend.and_then(|p| skin::wide_weights(e.format.0, p.group)) {
                        return Plan::Weights { slots: blend.map_or(0, |p| p.slots), wide };
                    }
                } else if is(e, &["NORMAL"]) && matches!(e.format.0, 28 | 42) {
                    // The 8-bit form (28) is in no game file.
                    return Plan::Frame { bytes: e.format.0 == 28 };
                } else if e.format.0 == 87 {
                    return Plan::Bgra;
                } else if e.format.0 == 24 {
                    return Plan::Rgb10a2;
                } else if let Some((n, s, k)) = plain(e.format) {
                    return Plan::Plain(n, s, k);
                }
                Plan::Raw(size)
            })
            .collect();
        let per_vertex = plans.iter().map(Plan::cost).fold(0u64, u64::saturating_add);
        budget.charge(u64::from(info.count).saturating_mul(per_vertex))?;
        let limit = budget.limit();
        let raw = self.decode_info(info)?;
        let stride = info.stride as usize;
        let count = raw.len().checked_div(stride).unwrap_or(0);
        let short = || bad("POSITION", "an element lies outside the vertex");
        let reserve = |n: usize| Error::TooLarge { need: n as u64, limit };
        let mut out = VertexData { count, attributes: Vec::with_capacity(plans.len()) };
        for (e, plan) in layout.elements.iter().zip(&plans) {
            let o = e.offset as usize;
            let field = |v: &'_ [u8], len: usize| v.get(o..o + len).map(<[u8]>::to_vec);
            let rows = raw.chunks_exact(stride.max(1)).take(count);
            let values = match *plan {
                Plan::Plain(n, size, kind) => {
                    let mut f = Vec::new();
                    let mut i = Vec::new();
                    let int = matches!(kind, Kind::Uint | Kind::Sint);
                    if int { i.try_reserve_exact(count * n) } else { f.try_reserve_exact(count * n) }.map_err(|_| reserve(count * n))?;
                    for row in rows {
                        let b = field(row, n * size).ok_or_else(short)?;
                        for c in b.chunks_exact(size) {
                            let (x, k) = component(c, size, kind);
                            if int {
                                i.push(k)
                            } else {
                                f.push(x)
                            }
                        }
                    }
                    if int {
                        Values::Int { width: n, data: i }
                    } else {
                        Values::Float { width: n, data: f }
                    }
                }
                Plan::Frame { bytes } => {
                    let (mut normals, mut tangents) = (Vec::new(), Vec::new());
                    normals.try_reserve_exact(count).map_err(|_| reserve(count))?;
                    tangents.try_reserve_exact(count).map_err(|_| reserve(count))?;
                    for row in rows {
                        let b: [u8; 4] = field(row, 4).and_then(|b| b.try_into().ok()).ok_or_else(short)?;
                        let (n, t) = if bytes { unpack_byte_frame(b) } else { unpack_tangent_frame(u32::from_le_bytes(b)) };
                        normals.push(n);
                        tangents.push(t);
                    }
                    Values::TangentFrame { normals, tangents }
                }
                Plan::Joints(p) => {
                    let mut data = Vec::new();
                    data.try_reserve_exact(count * p.slots).map_err(|_| reserve(count * p.slots))?;
                    let size = if p.wide { 2 } else { 1 };
                    for row in rows {
                        let b = field(row, p.slots * size).ok_or_else(short)?;
                        data.extend(b.chunks_exact(size).map(|c| if p.wide { u16::from_le_bytes([c[0], c[1]]) } else { u16::from(c[0]) }));
                    }
                    Values::Joints { width: p.slots, data }
                }
                Plan::Weights { slots, wide } => {
                    let mut data = Vec::new();
                    data.try_reserve_exact(count * slots).map_err(|_| reserve(count * slots))?;
                    let size = if wide { 2 } else { 1 };
                    for row in rows {
                        let b = field(row, slots * size).ok_or_else(short)?;
                        data.extend(b.chunks_exact(size).map(|c| {
                            if wide {
                                f32::from(u16::from_le_bytes([c[0], c[1]])) / 65535.0
                            } else {
                                f32::from(c[0]) / 255.0
                            }
                        }));
                    }
                    Values::Weights { width: slots, data }
                }
                Plan::Bgra => {
                    let mut data = Vec::new();
                    data.try_reserve_exact(count * 4).map_err(|_| reserve(count * 4))?;
                    for row in rows {
                        let b = field(row, 4).ok_or_else(short)?;
                        data.extend([b[2], b[1], b[0], b[3]].map(|x| f32::from(x) / 255.0));
                    }
                    Values::Float { width: 4, data }
                }
                Plan::Rgb10a2 => {
                    let mut data = Vec::new();
                    data.try_reserve_exact(count * 4).map_err(|_| reserve(count * 4))?;
                    for row in rows {
                        let b: [u8; 4] = field(row, 4).and_then(|b| b.try_into().ok()).ok_or_else(short)?;
                        let u = u32::from_le_bytes(b);
                        data.extend([
                            (u & 0x3FF) as f32 / 1023.0,
                            ((u >> 10) & 0x3FF) as f32 / 1023.0,
                            ((u >> 20) & 0x3FF) as f32 / 1023.0,
                            (u >> 30) as f32 / 3.0,
                        ]);
                    }
                    Values::Float { width: 4, data }
                }
                Plan::Raw(width) => {
                    let mut data = Vec::new();
                    data.try_reserve_exact(count * width).map_err(|_| reserve(count * width))?;
                    for row in rows {
                        data.extend(field(row, width).ok_or_else(short)?);
                    }
                    Values::Raw { width, data }
                }
            };
            out.attributes.push(Attribute { element: e.clone(), values });
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{field, field_at, skinned};

    fn near(a: &[f32], b: &[f32], tol: f32) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(x, y)| (x - y).abs() <= tol)
    }

    #[test]
    fn tangent_frame_unpacks_as_the_engine() {
        // x = y = 512: the normal is +Z within a step; angle 0 gives the basis vector, bit 0 a positive sign.
        let (n, t) = unpack_tangent_frame((512 << 22) | (512 << 12) | 1);
        assert!(near(&n, &[0.000977, 0.000977, 1.0], 1e-5), "{n:?}");
        assert!(near(&t, &[1.0, 0.0, -0.000977, 1.0], 1e-5), "{t:?}");
        // x = -1, y = +1 folds onto -Z; 512/2047 of a turn about it from (1, 0, 0) is just past (0, -1, 0); bit 0 clear is -1.
        let (n, t) = unpack_tangent_frame((1023 << 22) | (512 << 1));
        assert!(near(&n, &[0.0, 0.0, -1.0], 1e-6), "{n:?}");
        assert!(near(&t, &[-0.00077, -1.0, 0.0, -1.0], 1e-4), "{t:?}");
    }

    #[test]
    fn tangent_frames_off_the_diagonal() {
        // (x, y, angle, sign bit), normal, tangent: worked out in f64 from `sub_1800328D0` and `sub_180030EA0`.
        // The first two lie in the upper hemisphere, the others fold into the lower one with every pair of signs.
        let frames = [
            ((800, 600, 300, 1), [0.873222, 0.267869, 0.407100], [0.144876, 0.654915, -0.741686, 1.0]),
            ((300, 700, 1500, 0), [-0.694669, 0.619126, 0.366220], [-0.382805, -0.749220, 0.540490, -1.0]),
            ((100, 200, 700, 1), [-0.649802, -0.324901, -0.687166], [-0.304688, -0.716894, 0.627079, 1.0]),
            ((950, 150, 1200, 0), [0.450101, -0.219049, -0.865694], [-0.736515, 0.457105, -0.498599, -1.0]),
            ((60, 900, 250, 1), [-0.345635, 0.168602, -0.923098], [0.653994, -0.662169, -0.365819, 1.0]),
        ];
        for ((x, y, angle, sign), normal, tangent) in frames {
            let (n, t) = unpack_tangent_frame(y << 22 | x << 12 | angle << 1 | sign);
            assert!(near(&n, &normal, 2e-6) && near(&t, &tangent, 3e-6), "({x}, {y}, {angle}, {sign}): {n:?} {t:?}");
        }
    }

    #[test]
    fn every_tangent_frame_is_orthonormal() {
        for p in (0..=u32::MAX).step_by(65_521) {
            let (n, t) = unpack_tangent_frame(p);
            let len = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>().sqrt();
            let dot: f32 = n.iter().zip(&t).map(|(a, b)| a * b).sum();
            assert!((len(&n) - 1.0).abs() < 1e-5 && (len(&t[..3]) - 1.0).abs() < 1e-5 && dot.abs() < 1e-5, "{p:#x}: {n:?} {t:?}");
        }
    }

    #[test]
    fn halves_read_as_binary16() {
        assert_eq!([half(0x3C00), half(0x3800), half(0xC000), half(0x0001), half(0)], [1.0, 0.5, -2.0, 2f32.powi(-24), 0.0]);
        assert!(half(0x7C00).is_infinite() && half(0x7E00).is_nan());
    }

    fn at() -> BufferAt {
        BufferAt::List { mesh: 0, list: BufferList::Vertex, buffer: 0 }
    }

    #[test]
    fn every_element_decodes_to_its_type() {
        let fields = vec![
            field("POSITION", 6, 0),
            field("TEXCOORD", 34, 12),
            field("NORMAL", 42, 16),
            field_at("TEXCOORD", 1, 37, 20),
            field("COLOR", 28, 24),
            field("BLENDINDICES", 30, 28),
            field("BLENDWEIGHT", 28, 32),
            field("SHAPEOFFSET", 26, 36),
            field("VertexGenericIntegerData", 42, 40),
        ];
        let frame: u32 = (512 << 22) | (512 << 12) | 1;
        let vertex = |p: f32, extra: u8| {
            let mut v: Vec<u8> = [p, 2.0, 3.0].iter().flat_map(|x| x.to_le_bytes()).collect();
            v.extend([0x00, 0x3C, 0x00, 0x38]);
            v.extend(frame.to_le_bytes());
            v.extend([0xFF, 0x7F, 0x00, 0x80]);
            v.extend([255, 0, 51, extra]);
            v.extend([3, 1, 0, 0, 204, 51, 0, 0]);
            v.extend([1, 2, 3, 4]);
            v.extend(7u32.to_le_bytes());
            v
        };
        let f = skinned(44, fields, [vertex(1.0, 0), vertex(4.0, 255)].concat());
        let d = Model::parse(&f).unwrap().attributes(at()).unwrap();
        assert_eq!(d.count, 2);
        assert_eq!(d.positions().unwrap(), [[1.0, 2.0, 3.0], [4.0, 2.0, 3.0]]);
        assert_eq!(d.uv(0).unwrap(), [[1.0, 0.5]; 2]);
        assert_eq!(d.uv(1).unwrap(), [[1.0, -1.0]; 2]);
        assert_eq!(d.normals().unwrap()[0], unpack_tangent_frame(frame).0);
        assert_eq!(d.tangents().unwrap()[1], unpack_tangent_frame(frame).1);
        assert_eq!(d.color(0).unwrap()[1], [1.0, 0.0, 0.2, 1.0]);
        assert_eq!(d.get("blendindices", 0).unwrap().values, Values::Joints { width: 4, data: vec![3, 1, 0, 0, 3, 1, 0, 0] });
        assert!(matches!(&d.get("BLENDWEIGHT", 0).unwrap().values, Values::Weights { width: 4, data } if data[..2] == [0.8, 0.2]));
        assert_eq!(d.get("ShapeOffset", 0).unwrap().values, Values::Raw { width: 4, data: vec![1, 2, 3, 4, 1, 2, 3, 4] });
        assert_eq!(d.get("VertexGenericIntegerData", 0).unwrap().values, Values::Int { width: 1, data: vec![7, 7] });
        assert!(d.get("TEXCOORD", 2).is_none() && d.uv(2).is_none());
    }

    #[test]
    fn float_normals_take_a_float_tangent() {
        let fields = vec![field("POSITION", 6, 0), field("NORMAL", 6, 12), field("TANGENT", 2, 24)];
        let one: Vec<u8> = [0.0f32, 0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 0.0, 0.0, -1.0].iter().flat_map(|x| x.to_le_bytes()).collect();
        let f = skinned(40, fields, [one.clone(), one].concat());
        let d = Model::parse(&f).unwrap().attributes(at()).unwrap();
        assert_eq!(d.normals().unwrap(), [[0.0, 0.0, 1.0]; 2]);
        assert_eq!(d.tangents().unwrap(), [[1.0, 0.0, 0.0, -1.0]; 2]);
    }

    #[test]
    fn an_eight_bit_frame_unpacks_as_the_engine() {
        // Worked out in f64 from `sub_18002CE90`: normal in bytes 0 and 1, tangent in 2 and 3.
        let frames = [
            ([200u8, 240, 150, 100], [0.162724, 0.976344, 0.142384], [-0.727862, -0.639098, -0.248538, -1.0]),
            ([20, 90, 220, 30], [0.849696, -0.513770, 0.118562], [0.646288, 0.761696, 0.046163, -1.0]),
            ([191, 192, 64, 191], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0, 1.0]),
        ];
        let raw = |b: [u8; 4]| [vec![0; 12], b.to_vec()].concat();
        for (bytes, normal, tangent) in frames {
            let f = skinned(16, vec![field("POSITION", 6, 0), field("NORMAL", 28, 12)], [raw(bytes), raw(bytes)].concat());
            let d = Model::parse(&f).unwrap().attributes(at()).unwrap();
            let (n, t) = (d.normals().unwrap()[1], d.tangents().unwrap()[1]);
            assert!(near(&n, &normal, 2e-6) && near(&t, &tangent, 2e-6), "{bytes:?}: {n:?} {t:?}");
        }
    }

    #[test]
    fn plain_formats_read_as_dxgi_defines_them() {
        assert_eq!(component(&[0x00, 0x80], 2, Kind::Snorm).0, -1.0);
        assert_eq!(component(&[0x01, 0x80], 2, Kind::Snorm).0, -1.0);
        assert_eq!(component(&[0x00, 0xC0], 2, Kind::Snorm).0, -16384.0 / 32767.0);
        assert_eq!(component(&[0xFF, 0xFF], 2, Kind::Unorm).0, 1.0);
        assert_eq!(component(&[0xFE, 0xFF, 0xFF, 0xFF], 4, Kind::Sint).1, -2);
        assert_eq!(component(&[0xFE, 0xFF, 0xFF, 0xFF], 4, Kind::Uint).1, 0xFFFF_FFFE);
        assert_eq!(component(&1.5f32.to_le_bytes(), 4, Kind::F32).0, 1.5);
    }

    #[test]
    fn decoded_attributes_count_against_the_buffer_limit() {
        // Two vertices: 2 * (12 + 8) output bytes for POSITION and a half UV.
        let fields = vec![field("POSITION", 6, 0), field("TEXCOORD", 34, 12)];
        let f = skinned(16, fields, vec![0; 32]);
        let small = crate::Limits::new(None).with_max_buffer_bytes(39);
        assert!(matches!(Model::parse_with(&f, small).unwrap().attributes(at()), Err(Error::TooLarge { need: 40, limit: 39 })));
        let fits = crate::Limits::new(None).with_max_buffer_bytes(40);
        assert!(Model::parse_with(&f, fits).unwrap().attributes(at()).is_ok());
    }

    #[test]
    fn integers_count_at_their_decoded_size() {
        // Two vertices of POSITION and four 32-bit integers, each kept in 8 bytes.
        let f = skinned(28, vec![field("POSITION", 6, 0), field("X", 3, 12)], vec![0; 56]);
        let limited = |n| Model::parse_with(&f, crate::Limits::new(None).with_max_buffer_bytes(n)).unwrap().attributes(at()).map(|d| d.count);
        assert!(matches!(limited(87), Err(Error::TooLarge { need: 88, limit: 87 })));
        assert_eq!(limited(88).unwrap(), 2);
    }

    #[test]
    fn bad_layouts_and_buffers_are_errors() {
        let f = skinned(12, vec![field("POSITION", 6, 4)], vec![0; 24]);
        assert!(matches!(Model::parse(&f).unwrap().attributes(at()), Err(Error::Vertex { .. })));
        let index = BufferAt::List { mesh: 0, list: BufferList::Index, buffer: 0 };
        let f = skinned(12, vec![field("POSITION", 6, 0)], vec![0; 24]);
        assert!(matches!(Model::parse(&f).unwrap().attributes(index), Err(Error::Vertex { .. })));
        let none = BufferAt::List { mesh: 0, list: BufferList::Vertex, buffer: 3 };
        assert!(matches!(Model::parse(&f).unwrap().attributes(none), Err(Error::NoBuffer(_))));
        // An unknown format is kept raw at the width its layout gives; an unknown size is refused by the layout check.
        let f = skinned(16, vec![field("POSITION", 6, 0), field("X", 999, 12)], vec![0; 32]);
        assert!(Model::parse(&f).unwrap().attributes(at()).is_err());
    }
}
