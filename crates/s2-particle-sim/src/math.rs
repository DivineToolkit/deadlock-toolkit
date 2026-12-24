//! Vector and quaternion arithmetic in the engine's order of operations.

pub type Vec3 = [f32; 3];

/// x, y, z, w.
pub type Quat = [f32; 4];

pub const IDENTITY: Quat = [0.0, 0.0, 0.0, 1.0];

pub fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// The box round two boxes.
pub fn around_both([a, b]: [Vec3; 2], [c, d]: [Vec3; 2]) -> [Vec3; 2] {
    [std::array::from_fn(|k| a[k].min(c[k])), std::array::from_fn(|k| b[k].max(d[k]))]
}

pub fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub fn mul(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] * b[0], a[1] * b[1], a[2] * b[2]]
}

pub fn scale(a: Vec3, s: f32) -> Vec3 {
    [a[0] * s, a[1] * s, a[2] * s]
}

pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub fn rotate(q: Quat, v: Vec3) -> Vec3 {
    let axis = [q[0], q[1], q[2]];
    let c = cross(axis, v);
    let t = add(c, c);
    add(cross(axis, t), add(v, scale(t, q[3])))
}

/// Where a rotation turns +X, +Y and +Z (`369110`).
pub fn to_axes(q: Quat) -> [Vec3; 3] {
    [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|axis| rotate(q, axis))
}

/// The rows of a rotation's matrix (`369280`).
pub fn to_rows(q: Quat) -> [Vec3; 3] {
    let [x, y, z, w] = q;
    let [x2, y2, z2, _] = q.map(|c| c + c);
    let (xx, yy, zz) = (x * x2, y * y2, z * z2);
    let (xy, yz, zx) = (y2 * x, z2 * y, z2 * x);
    let (zw, xw, yw) = (z2 * w, x2 * w, y2 * w);
    [[1.0 - yy - zz, xy - zw, yw + zx], [zw + xy, 1.0 - xx - zz, yz - xw], [zx - yw, xw + yz, 1.0 - xx - yy]]
}

/// A vector turned by the rows of a matrix (`367100`).
pub fn turn(rows: &[Vec3; 3], v: Vec3) -> Vec3 {
    rows.map(|r| v[2] * r[2] + (v[1] * r[1] + v[0] * r[0]))
}

/// The rotation `b` followed by `a` (`368FA0`).
pub fn product(a: Quat, b: Quat) -> Quat {
    let by_x = [b[3], -b[2], b[1], -b[0]];
    let by_y = [b[2], b[3], -b[0], -b[1]];
    let by_z = [-b[1], b[0], b[3], -b[2]];
    std::array::from_fn(|i| ((a[3] * b[i] + a[0] * by_x[i]) + a[1] * by_y[i]) + a[2] * by_z[i])
}

/// The rotation of pitch, yaw and roll in degrees (`35260`).
pub fn from_angles(angles: Vec3) -> Quat {
    let [(sp, cp), (sy, cy), (sr, cr)] = angles.map(|a| (a * 0.008_726_646).sin_cos());
    let (srcp, crsp, srsp, crcp) = (sr * cp, cr * sp, sr * sp, cr * cp);
    [cy * srcp - sy * crsp, cy * crsp + sy * srcp, sy * crcp - cy * srsp, sy * srsp + cy * crcp]
}

/// The rotation of three axes of any length and the greatest length, to the last bit (`365A40`, `368660`).
pub fn from_scaled_axes(x: Vec3, y: Vec3, z: Vec3) -> (Quat, f32) {
    let axes = [x, y, z];
    let lengths = axes.map(|a| ((a[0] * a[0] + a[1] * a[1]) + a[2] * a[2]).sqrt());
    let unit = |i: usize| scale(axes[i], if lengths[i] == 0.0 { 1.0 } else { 1.0 / lengths[i] });
    let q = from_axes([unit(0), unit(1), unit(2)]);
    if q.iter().all(|c| c.is_finite()) {
        (q, lengths[0].max(lengths[1]).max(lengths[2]))
    } else {
        (IDENTITY, 1.0)
    }
}

/// The rotation of three axes taken as they are (`368660`).
pub fn from_axes([x, y, z]: [Vec3; 3]) -> Quat {
    let half = |square: f32| {
        let root = (square + 1.0).sqrt();
        (root * 0.5, 0.5 / root)
    };
    let trace = x[0] + y[1] + z[2];
    if trace >= 0.0 {
        let (w, k) = half(trace);
        [(y[2] - z[1]) * k, (z[0] - x[2]) * k, (x[1] - y[0]) * k, w]
    } else if z[2] > x[0] && z[2] > y[1] {
        let (c, k) = half(z[2] - (x[0] + y[1]));
        [(x[2] + z[0]) * k, (y[2] + z[1]) * k, c, (x[1] - y[0]) * k]
    } else if z[2] <= x[0] && x[0] >= y[1] {
        let (c, k) = half(x[0] - (z[2] + y[1]));
        [c, (x[1] + y[0]) * k, (x[2] + z[0]) * k, (y[2] - z[1]) * k]
    } else {
        let (c, k) = half(y[1] - (z[2] + x[0]));
        [(x[1] + y[0]) * k, c, (y[2] + z[1]) * k, (z[0] - x[2]) * k]
    }
}

/// Radians to degrees and back, as the engine rounds them.
const TO_DEGREES: f32 = f32::from_bits(0x4265_2EE0);
const TO_RADIANS: f32 = f32::from_bits(0x3C8E_FA35);

pub const IDENTITY_ROWS: [Vec3; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// The rows of the rotation by pitch, yaw and roll in degrees (`364800`).
pub fn rows_of_angles([pitch, yaw, roll]: Vec3) -> [Vec3; 3] {
    let [(sp, cp), (sy, cy), (sr, cr)] = [pitch, yaw, roll].map(|a| (a * TO_RADIANS).sin_cos());
    let (srsp, crsp) = (sr * sp, cr * sp);
    [[cp * cy, srsp * cy - cr * sy, crsp * cy + sr * sy], [cp * sy, srsp * sy + cr * cy, crsp * sy - sr * cy], [-sp, sr * cp, cr * cp]]
}

/// Pitch, yaw and roll in degrees of a matrix's rows (`366980`).
pub fn angles_of_rows(rows: &[Vec3; 3]) -> Vec3 {
    let [[m00, m01, _], [m10, m11, _], [m20, m21, m22]] = *rows;
    let flat = (m10 * m10 + m00 * m00).sqrt();
    if flat > 0.001 {
        [(-m20).atan2(flat) * TO_DEGREES, m10.atan2(m00) * TO_DEGREES, m21.atan2(m22) * TO_DEGREES]
    } else {
        [(-m20).atan2(flat) * TO_DEGREES, (-m01).atan2(m11) * TO_DEGREES, 0.0]
    }
}

/// Pitch, yaw and roll in degrees of a forward and an up axis (`365C90`).
pub fn angles_of_axes(forward: Vec3, up: Vec3, reciprocal: Reciprocal) -> Vec3 {
    let f = forward;
    let side = cross(up, f);
    let square = ((side[0] * side[0] + f32::EPSILON) + side[1] * side[1]) + side[2] * side[2];
    let r = reciprocal.root(square);
    let per_length = (3.0 - (r * square) * r) * (r * 0.5);
    let left = scale(side, per_length);
    let flat = (f[1] * f[1] + f[0] * f[0]).sqrt();
    let pitch = (-f[2]).atan2(flat) * TO_DEGREES;
    if flat > 0.001 {
        [pitch, f[1].atan2(f[0]) * TO_DEGREES, left[2].atan2(left[1] * f[0] - left[0] * f[1]) * TO_DEGREES]
    } else {
        [pitch, (-left[0]).atan2(left[1]) * TO_DEGREES, 0.0]
    }
}

/// What the classes that copy a transform's orientation write (`202690`): the normal, or pitch, yaw and roll in
/// radians. `offset` is in degrees; with a quaternion it turns first and its parts are taken as y, z, x.
pub fn remapped_orientation(q: Quat, offset: Vec3, use_quat: bool, normal: bool, reciprocal: Reciprocal) -> Vec3 {
    let [forward, left, up] = to_axes(q);
    let angles = if use_quat {
        let turned = product(from_axes([forward, left, up]), from_angles([offset[1], offset[2], offset[0]]));
        if normal {
            return rotate(turned, [1.0, 0.0, 0.0]);
        }
        angles_of_rows(&to_rows(turned))
    } else {
        let angles = add(angles_of_axes(forward, up, reciprocal), offset);
        if normal {
            let [(sp, cp), (sy, cy)] = [angles[0], angles[1]].map(|a| (a * TO_RADIANS).sin_cos());
            return [cy * cp, sy * cp, -sp];
        }
        angles
    };
    scale(angles, TO_RADIANS)
}

/// Between 0 and 1; what is no number is 0.
pub fn saturate(v: f32) -> f32 {
    if v > 0.0 {
        v.min(1.0)
    } else {
        0.0
    }
}

/// The direction of `v` with length 1; no direction stays none (`52270`, `366F50`).
pub fn unit(v: Vec3) -> Vec3 {
    let length = (v[1] * v[1] + v[2] * v[2] + v[0] * v[0]).sqrt();
    if length == 0.0 {
        return [0.0; 3];
    }
    if !(f32::from_bits(0x2338_77AA)..=f32::from_bits(0x5BB1_A2BC)).contains(&length) && !length.is_nan() {
        let d = v.map(f64::from);
        let per = 1.0 / (d[1] * d[1] + d[0] * d[0] + d[2] * d[2]).sqrt();
        return d.map(|c| (per * c) as f32);
    }
    scale(v, 1.0 / length)
}

/// Left and up of a forward direction (`367190`).
pub fn basis(forward: Vec3) -> (Vec3, Vec3) {
    let [x, y, z] = forward;
    let length = ((z * z + y * y) + x * x).sqrt();
    let n = if length > 1e-5 { scale(forward, 1.0 / length) } else { forward };
    if n[0].abs() < 0.001 && n[1].abs() < 0.001 {
        return ([0.0, 1.0, 0.0], [-n[2], 0.0, 0.0]);
    }
    let nought = n[2] * 0.0;
    let left = unit([nought - n[1], n[0] - nought, n[1] * 0.0 - n[0] * 0.0]);
    (left, unit(cross(n, left)))
}

/// A rotation with length 1, the squares added in pairs as the engine does; none is no turn.
pub fn unit_rotation(q: Quat) -> Quat {
    let length = ((q[0] * q[0] + q[1] * q[1]) + (q[2] * q[2] + q[3] * q[3])).sqrt();
    if length == 0.0 || !length.is_finite() {
        return IDENTITY;
    }
    q.map(|c| c / length)
}

/// The engine's polynomial blend between two rotations (`BBA20`, `285170`).
pub fn blend(from: Quat, to: Quat, t: f32) -> Quat {
    let dot = (from[1] * to[1] + from[0] * to[0]) + (from[3] * to[3] + from[2] * to[2]);
    let d = dot.abs();
    let a = ((3.55645 - d * 1.43519) * d - 3.2452) * d + 1.0904;
    let b = (d * 0.215638 - 1.06021) * d + 0.848013;
    let k = a * ((t - 0.5) * (t - 0.5)) + b;
    let near = k * ((t - 0.5) * t * (t - 1.0)) + t;
    let far = 1.0 - near;
    let near = if dot <= 0.0 { -near } else { near };
    unit_rotation(std::array::from_fn(|i| to[i] * near + from[i] * far))
}

/// Seconds, factors and distances from a file: always finite.
pub fn finite(v: f64) -> f32 {
    let v = v as f32;
    if v.is_nan() {
        0.0
    } else {
        v.clamp(f32::MIN, f32::MAX)
    }
}

/// The engine's natural logarithm (`369700`); nothing below or at 0 has one.
pub fn ln(x: f32) -> f32 {
    let m = f32::from_bits(x.to_bits() & 0x007F_FFFF | 0x3F80_0000);
    let [a, b, c, d, e] = [0x3CFE_CDDA, 0xBE93_D5B9, 0x3F90_B85C, 0xC01D_84AA, 0x4061_E022].map(f32::from_bits);
    let base = if x > 0.0 { f32::from_bits(0xC2B3_F107) } else { f32::INFINITY };
    let whole = f32::from_bits(0x3F31_7218) * (x.to_bits() as i32 >> 23) as f32 + base;
    ((((a * m + b) * m + c) * m + d) * m + e) * m + whole
}

/// The engine's exponential (`369490`).
pub fn exp(x: f32) -> f32 {
    let x = f32::from_bits(0x3FB8_AA3B) * x;
    let whole = truncate(x);
    let part = x - whole as f32;
    let [a, b, c] = [0x3B58_9CE5, 0x3D56_5DA5, 0x3EB7_96E1].map(f32::from_bits);
    let [d, e, f] = [0xBB19_2B35, 0x3D34_4C6E, 0xBEAB_4D49].map(f32::from_bits);
    let over = ((a * part + b) * part + c) * part + 1.0;
    let under = ((d * part + e) * part + f) * part + 1.0;
    (over / under) * f32::from_bits((whole.max(-127).wrapping_add(127) as u32) << 23)
}

/// `x` to the power `k` as the engine puts it together from [`ln`] and [`exp`], good to about 1 in 4,000.
pub fn pow(x: f32, k: f32) -> f32 {
    exp(ln(x) * k)
}

/// `v` to the power of a whole number of quarters (`374410`).
pub fn quarter_power(v: f32, quarters: i32, reciprocal: Reciprocal) -> f32 {
    let n = quarters.unsigned_abs();
    let root = v.sqrt();
    let mut out = if n & 1 != 0 { root.sqrt() } else { 1.0 };
    if n & 2 != 0 {
        out *= root;
    }
    let (mut left, mut square) = (n >> 2, v);
    while left != 0 {
        if left & 1 != 0 {
            out *= square;
        }
        left >>= 1;
        square *= square;
    }
    if quarters >= 0 {
        return out;
    }
    reciprocal.of(if out < f32::MIN_POSITIVE { f32::EPSILON } else { out })
}

/// Rows of three rotation terms and a translation.
pub type Matrix = [[f32; 4]; 3];

/// What takes a point from where `before` had it to where `now` has it (`3656C0`, `364E20`).
pub fn between(now: &Matrix, before: &Matrix) -> Matrix {
    let square = (before[1][0] * before[1][0] + before[0][0] * before[0][0]) + before[2][0] * before[2][0];
    // The square of the scale is taken back out, unless it is near 1.
    let part = if (square - 1.0).abs() < 0.001 || square == 0.0 { 1.0 } else { 1.0 / square };
    let back: Matrix = std::array::from_fn(|r| {
        let row = [before[0][r], before[1][r], before[2][r]];
        let moved = -((before[2][3] * row[2] + before[1][3] * row[1]) + before[0][3] * row[0]);
        [row[0] * part, row[1] * part, row[2] * part, moved * part]
    });
    after(now, &back)
}

/// `first` and then `then` (`364E20`).
pub fn after(then: &Matrix, first: &Matrix) -> Matrix {
    then.map(|m| {
        let mut row: [f32; 4] = std::array::from_fn(|k| (m[2] * first[2][k] + m[1] * first[1][k]) + m[0] * first[0][k]);
        row[3] += m[3];
        row
    })
}

/// How a path bends between its two ends.
#[derive(Debug, Clone, Copy)]
pub struct PathShape {
    /// Of the start, the middle and the end.
    pub offsets: [Vec3; 3],
    /// 0 throws the middle off at random; otherwise it is pushed along a point's forward axis, the more the bulge.
    pub bulge_control: i32,
    pub bulge: f32,
    pub mid_point: f32,
}

impl PathShape {
    /// The start, middle and end of the curve between two points (`4D1A0`). `through` is a middle point the curve passes,
    /// `forward` the axis of the point the bulge follows, `random` the three draws of a random bulge.
    pub fn curve(&self, [from, to]: [Vec3; 2], through: Option<Vec3>, forward: Vec3, random: [f32; 3]) -> [Vec3; 3] {
        let [from_offset, mid_offset, to_offset] = self.offsets;
        let (start, end) = (add(from, from_offset), add(to, to_offset));
        let mid: Vec3 = if let Some(through) = through {
            std::array::from_fn(|k| {
                let half = (through[k] - start[k] * 0.25) - end[k] * 0.25;
                half + half
            })
        } else {
            let d = sub(end, start);
            let mid: Vec3 = std::array::from_fn(|k| d[k] * self.mid_point + start[k]);
            if self.bulge_control == 0 {
                let low = -self.bulge;
                std::array::from_fn(|k| ((self.bulge - low) * random[k] + low) + mid[k])
            } else {
                self.bent(forward, d, mid)
            }
        };
        [start, add(mid, mid_offset), end]
    }

    /// The middle pushed along an axis, the more the less the curve already heads that way.
    fn bent(&self, f: Vec3, d: Vec3, mid: Vec3) -> Vec3 {
        let far = ((d[2] * d[2] + d[1] * d[1]) + d[0] * d[0]).sqrt();
        let mut across = 0.0;
        if far > 0.000001 {
            let per = 1.0 / far;
            across = 1.0 - (((d[2] * per) * f[2] + (d[1] * per) * f[1]) + (d[0] * per) * f[0]).abs();
        }
        let long = ((f[1] * f[1] + f[2] * f[2]) + f[0] * f[0]).sqrt();
        if long <= 0.000001 {
            return mid;
        }
        let by = (far * self.bulge * across) / long;
        std::array::from_fn(|k| f[k] * by + mid[k])
    }
}

/// The oscillators' wave, two parabolas: 0, 1, 0, -1 every half (`1CA213`).
pub fn wave(x: f32) -> f32 {
    let a = x.abs();
    let mut even = f32::from_bits((a + 8_388_608.0).to_bits() & !1) - 8_388_608.0;
    if a < even {
        even -= 2.0;
    }
    let f = a - even;
    let second = f >= 1.0;
    let g = f - if second { 1.0 } else { 0.0 };
    let v = g * (4.0 - g * 4.0);
    if second != x.is_sign_negative() {
        -v
    } else {
        v
    }
}

/// The engine's parabola for a sine and cosine (`131728`).
pub fn parabola(angle: f32) -> [f32; 2] {
    let x = angle * 0.31830987;
    let a = x.abs();
    let mut even = f32::from_bits((a + 8_388_608.0).to_bits() & !1) - 8_388_608.0;
    if a < even {
        even -= 2.0;
    }
    let f = a - even;
    let second = f >= 1.0;
    let g = f - if second { 1.0 } else { 0.0 };
    let v = g * (4.0 - g * 4.0);
    let sin = (v * v - v) * 0.225 + v;
    let cos = (1.0 - sin * sin).sqrt();
    let sin = if second != (x < 0.0) { -sin } else { sin };
    [sin, if (0.5..=1.5).contains(&f) { -cos } else { cos }]
}

/// A point in the unit ball from three draws, and the cube root the last one gave (`131728`).
pub fn ball(r: [f32; 3]) -> (Vec3, f32) {
    let [u1, u2, u3] = r.map(|r| r * 0.9999 + 0.0001);
    let z = (u1 + u1) - 1.0;
    let p = u3.powf(0.33333334);
    let [sin, cos] = parabola(u2 * 6.2831855);
    let xy = (1.0 - z * z).sqrt() * p;
    ([xy * cos, xy * sin, p * z], p)
}

/// The digits of `n` mirrored behind the point, `step` being one part of `base`.
fn mirrored(mut n: i32, base: i32, step: f32) -> f32 {
    let (mut part, mut out) = (1.0, 0.0);
    loop {
        part *= step;
        out += (n % base) as f32 * part;
        n /= base;
        if n <= 0 {
            return out;
        }
    }
}

/// Point `n` of the evenly spread sequence in the unit box.
pub fn spread(n: i32) -> Vec3 {
    let n = n & i32::MAX;
    [mirrored(n, 2, 0.5), mirrored(n, 3, 0.33333334), mirrored(n, 5, 0.2)]
}

/// A float to an int as the engine's instruction does it: out of range is the smallest int.
pub fn truncate(v: f32) -> i32 {
    if (-2_147_483_648.0..2_147_483_648.0).contains(&v) {
        v as i32
    } else {
        i32::MIN
    }
}

/// A float to the nearest int, halves to the even one; out of range is the smallest int.
pub fn round(v: f32) -> i32 {
    truncate(v.round_ties_even())
}

/// How `1/x` and `1/sqrt(x)` are computed where the engine uses the processor's approximate instructions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[non_exhaustive]
pub enum Reciprocal {
    /// The true value: off by at most 1 part in 2,700 from what the game computes, on any processor.
    #[default]
    Exact,
    /// The 12-bit result one maker's processors give; others differ in the last bits.
    Approximate,
}

impl Reciprocal {
    pub fn of(self, x: f32) -> f32 {
        match self {
            Reciprocal::Exact => 1.0 / x,
            Reciprocal::Approximate => approximate(x),
        }
    }

    /// `1/x` with one step of refinement, which moves the last bit of the true value too.
    pub fn refined(self, x: f32) -> f32 {
        let r = self.of(x);
        (r + r) - (r * r) * x
    }

    /// `1/sqrt(x)`.
    pub fn root(self, x: f32) -> f32 {
        match self {
            Reciprocal::Exact => 1.0 / x.sqrt(),
            Reciprocal::Approximate => approximate_root(x),
        }
    }

    /// `1/sqrt(x)` with one step of refinement; 0 gives no number.
    pub fn refined_root(self, x: f32) -> f32 {
        let r = self.root(x);
        (r * (3.0 - (r * r) * x)) * 0.5
    }
}

// The instruction rounds 1/x to 13 bits, x taken at the middle of its 1/2048 step; tiny inputs and results count as 0.
fn approximate(x: f32) -> f32 {
    if x.is_nan() {
        return x;
    }
    let bits = x.to_bits();
    let exponent = (bits >> 23 & 0xFF) as i32;
    let sign = 1.0_f32.copysign(x);
    match exponent {
        0 => return f32::INFINITY * sign,
        253.. => return 0.0 * sign,
        _ => {}
    }
    let middle = 1.0 + (f64::from(bits >> 12 & 0x7FF) + 0.5) / 2048.0;
    ((8192.0 / middle).round() / 8192.0 * 2.0_f64.powi(127 - exponent)) as f32 * sign
}

// As above, x taken at the middle of its 1/1024 step.
fn approximate_root(x: f32) -> f32 {
    let bits = x.to_bits();
    let exponent = (bits >> 23 & 0xFF) as i32;
    if x.is_nan() {
        return x;
    }
    if exponent == 0 {
        return f32::INFINITY.copysign(x);
    }
    if x < 0.0 {
        return f32::NAN;
    }
    if exponent == 255 {
        return 0.0;
    }
    let odd = (exponent - 127) & 1;
    let middle = (1.0 + (f64::from(bits >> 13 & 0x3FF) + 0.5) / 1024.0) * f64::from(1 + odd);
    ((8192.0 / middle.sqrt()).round() / 8192.0 * 2.0_f64.powi((127 + odd - exponent) / 2)) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    // 366980, 365C90: pitch looks down, yaw turns left, roll comes last.
    #[test]
    fn angles_come_back_from_axes_and_rows() {
        let want = [20.0, 30.0, 40.0];
        let q = from_angles(want);
        let [forward, _, up] = to_axes(q);
        for got in [angles_of_rows(&to_rows(q)), angles_of_axes(forward, up, Reciprocal::Exact)] {
            assert!(got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1e-3), "{got:?}");
        }
        // Straight down there is no roll to tell from the yaw.
        let down = from_angles([90.0, 50.0, 0.0]);
        let [forward, _, up] = to_axes(down);
        for got in [angles_of_rows(&to_rows(down)), angles_of_axes(forward, up, Reciprocal::Exact)] {
            assert!((got[0] - 90.0).abs() < 0.1 && (got[1] - 50.0).abs() < 0.1 && got[2] == 0.0, "{got:?}");
        }
    }

    // 2026AB to 202A4D
    #[test]
    fn an_orientation_is_copied_four_ways() {
        let q = from_angles([0.0, 90.0, 0.0]);
        let of = |offset, quat, normal| remapped_orientation(q, offset, quat, normal, Reciprocal::Exact);
        let quarter = std::f32::consts::FRAC_PI_2;
        close(&of([10.0, 0.0, 0.0], false, false), &[10.0 * TO_RADIANS, quarter, 0.0]);
        // With a quaternion the first number is the roll.
        close(&of([10.0, 0.0, 0.0], true, false), &[0.0, quarter, 10.0 * TO_RADIANS]);
        close(&of([90.0, 0.0, 0.0], false, true), &[0.0, 0.0, -1.0]);
        close(&of([0.0, 90.0, 0.0], true, true), &[0.0, 0.0, -1.0]);
    }

    #[test]
    fn saturating() {
        assert_eq!([-1.0, 0.25, 7.0, f32::NAN].map(saturate), [0.0, 0.25, 1.0, 0.0]);
    }

    // Results of the game's own code, bit by bit.
    #[test]
    fn logarithm_and_exponential() {
        assert_eq!([0.25, 0.5, 0.75, 3.0, 1e-20].map(|x| ln(x).to_bits()), [0xBFB1_71EB, 0xBF31_7156, 0xBE93_4BD0, 0x3F8C_9F0C, 0xC238_34F4]);
        assert_eq!([-0.5, 1.0, -20.0, 7.25, -100.0].map(|x| exp(x).to_bits()), [0x3F1B_4582, 0x402D_F853, 0x310D_A404, 0x44B0_0355, 0]);
        assert_eq!([0.0, -2.0].map(ln), [f32::INFINITY; 2]);
        for x in [f32::NAN, f32::INFINITY, f32::MIN, 1e30] {
            let _ = (ln(x), exp(x), pow(x, x));
        }
    }

    // 52270
    #[test]
    fn unit_vectors() {
        assert_eq!(unit([0.0, 3.0, 4.0]), [0.0, 0.6, 0.8]);
        assert_eq!([unit([0.0; 3]), unit([1e-30, 0.0, 0.0])], [[0.0; 3]; 2]);
        assert_eq!([unit([1e-20, 0.0, 0.0]), unit([0.0, -1e18, 0.0])], [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0]]);
    }

    // Values the instruction gave on such a processor.
    #[test]
    fn approximate_reciprocal_gives_the_instruction_s_bits() {
        let r = |x| Reciprocal::Approximate.of(x);
        assert_eq!([r(1.0), r(0.5), r(0.13339841), r(2.4e-38), r(-0.5)], [0.99975586, 1.9995117, 7.4970703, 4.1668182e37, -1.9995117]);
        assert_eq!(
            [r(0.0), r(-0.0), r(1e-39), r(f32::INFINITY), r(f32::MAX), r(8.507059e37)],
            [f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, 0.0, 0.0, 0.0]
        );
        assert!(r(f32::NAN).is_nan());
    }

    #[test]
    fn approximate_root_gives_the_instruction_s_bits() {
        let r = |x| Reciprocal::Approximate.root(x);
        assert_eq!([1.0, 2.0, 3.0, 4.0, 0.25].map(r), [0.99975586, 0.7069092, 0.5772705, 0.49987793, 1.9995117]);
        assert_eq!([123.456, 7e-20, 1e30].map(r), [0.08999634, 3.779068e9, 1.0000681e-15]);
        assert_eq!([0.0, -0.0, 1e-39, f32::INFINITY].map(r), [f32::INFINITY, f32::NEG_INFINITY, f32::INFINITY, 0.0]);
        assert!(r(-1.0).is_nan() && r(f32::NAN).is_nan() && Reciprocal::Exact.refined_root(0.0).is_nan());
        assert_eq!(Reciprocal::Exact.refined_root(4.0), 0.5);
    }

    #[test]
    fn approximate_stays_near_exact() {
        for k in 0..20_000_u32 {
            let x = f32::from_bits(0x3F80_0000 + k * 419);
            let (a, e) = (Reciprocal::Approximate.of(x), Reciprocal::Exact.of(x));
            assert!(((a - e) / e).abs() < 1.0 / 2700.0, "{x}");
            let (a, e) = (Reciprocal::Approximate.root(x), Reciprocal::Exact.root(x));
            assert!(((a - e) / e).abs() < 1.0 / 2700.0, "{x}");
        }
    }

    fn close(a: &[f32], b: &[f32]) {
        assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5), "{a:?} {b:?}");
    }

    // 369280, 367100
    #[test]
    fn rows_turn_as_the_rotation_does() {
        let q = from_angles([20.0, 30.0, 40.0]);
        for v in [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, -2.0, 3.0]] {
            close(&turn(&to_rows(q), v), &rotate(q, v));
        }
        assert_eq!(to_rows([0.0, 0.0, 1.0, 0.0]), [[-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]]);
    }

    const H: f32 = std::f32::consts::FRAC_1_SQRT_2;

    // 368660: each of the four ways, worked out by hand.
    #[test]
    fn scaled_axes_give_their_rotation_and_greatest_length() {
        let of = |x, y, z| from_scaled_axes(x, y, z);
        assert_eq!(of([1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]), (IDENTITY, 1.0));
        assert_eq!(of([3.0, 0.0, 0.0], [0.0, 0.5, 0.0], [0.0, 0.0, 2.0]), (IDENTITY, 3.0));
        // Half turns about x, y and z.
        assert_eq!(of([1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]).0, [1.0, 0.0, 0.0, 0.0]);
        assert_eq!(of([-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]).0, [0.0, 1.0, 0.0, 0.0]);
        assert_eq!(of([-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]).0, [0.0, 0.0, 1.0, 0.0]);
        // A quarter about z, and a third of a turn, whose sum of 0 still takes the first way.
        close(&of([0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]).0, &[0.0, 0.0, H, H]);
        assert_eq!(of([0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [1.0, 0.0, 0.0]).0, [0.5; 4]);
        assert_eq!(of([f32::NAN; 3], [0.0; 3], [0.0; 3]), (IDENTITY, 1.0));
        for a in [[20.0, 30.0, 40.0], [10.0, 170.0, 5.0], [175.0, 3.0, 8.0], [5.0, 8.0, 176.0]] {
            let q = from_angles(a);
            let [x, y, z] = to_axes(q);
            let (back, _) = from_scaled_axes(x, y, z);
            let dot: f32 = back.iter().zip(q).map(|(a, b)| a * b).sum();
            assert!((dot.abs() - 1.0).abs() < 1e-5, "{a:?} {back:?} {q:?}");
        }
    }

    // 35260
    #[test]
    fn angles_are_pitch_yaw_and_roll() {
        close(&from_angles([90.0, 0.0, 0.0]), &[0.0, H, 0.0, H]);
        close(&from_angles([0.0, 90.0, 0.0]), &[0.0, 0.0, H, H]);
        close(&from_angles([0.0, 0.0, 90.0]), &[H, 0.0, 0.0, H]);
        // Positive pitch looks down, and yaw comes after it.
        close(&to_axes(from_angles([90.0, 0.0, 0.0]))[0], &[0.0, 0.0, -1.0]);
        close(&to_axes(from_angles([30.0, 90.0, 0.0]))[0], &[0.0, 0.75_f32.sqrt(), -0.5]);
    }

    #[test]
    fn a_product_turns_by_the_second_first() {
        let (pitch, yaw) = (from_angles([90.0, 0.0, 0.0]), from_angles([0.0, 90.0, 0.0]));
        close(&product(yaw, pitch), &from_angles([90.0, 90.0, 0.0]));
        close(&rotate(product(yaw, pitch), [0.0, 0.0, 1.0]), &[0.0, 1.0, 0.0]);
        close(&rotate(product(pitch, yaw), [0.0, 0.0, 1.0]), &[1.0, 0.0, 0.0]);
        assert_eq!([product(IDENTITY, yaw), product(yaw, IDENTITY)], [yaw; 2]);
    }

    #[test]
    fn blend_meets_both_ends_and_the_middle() {
        let quarter = from_angles([0.0, 90.0, 0.0]);
        close(&blend(IDENTITY, quarter, 0.0), &IDENTITY);
        close(&blend(IDENTITY, quarter, 1.0), &quarter);
        let half = std::f32::consts::FRAC_PI_8;
        close(&blend(IDENTITY, quarter, 0.5), &[0.0, 0.0, half.sin(), half.cos()]);
        close(&blend(IDENTITY, quarter.map(|c| -c), 1.0), &quarter);
    }

    // 131728
    #[test]
    fn the_parabola_stays_near_sine_and_cosine() {
        for k in -40..=40 {
            let a = k as f32 * 0.2;
            let [s, c] = parabola(a);
            assert!((s - a.sin()).abs() < 0.0012 && (c - a.cos()).abs() < 0.03, "{a}: {s} {c}");
        }
    }

    // 374410
    #[test]
    fn powers_go_by_quarters() {
        let p = |v, quarters| quarter_power(v, quarters, Reciprocal::Exact);
        assert_eq!([0, 1, 2, 3, 4, 8, 20].map(|q| p(0.0625, q)), [1.0, 0.5, 0.25, 0.125, 0.0625, 0.00390625, 9.536_743e-7]);
        assert_eq!([p(0.0625, -2), p(0.0, 4), p(0.0, -4)], [4.0, 0.0, 8_388_608.0]);
    }

    // The worked example, effect 1: u1 0.5769463, u2 * 2 pi 4.4579334, u3 0.5188471.
    #[test]
    fn a_point_in_the_ball_of_the_worked_example() {
        let [s, c] = parabola(4.4579334);
        assert_eq!([s, c], [-0.96800935, -0.2509141]);
        let back = |u: f32| (u - 0.0001) / 0.9999;
        let (d, p) = ball([back(0.5769463), back(4.4579334 / 6.2831855), back(0.5188471)]);
        assert!((p - 0.8035504).abs() < 1e-6 && (d[2] / p - 0.15389264).abs() < 1e-5, "{d:?} {p}");
    }

    #[test]
    fn the_even_sequence_mirrors_digits() {
        let mirror = |n, base, step| [0, n].map(|n| mirrored(n, base, step));
        assert_eq!([1, 2, 5].map(|n| mirror(n, 2, 0.5)), [[0.0, 0.5], [0.0, 0.25], [0.0, 0.625]]);
        close(&spread(5), &[0.625, 2.0 / 3.0 + 1.0 / 9.0, 0.04]);
        // The sign does not count.
        assert_eq!(spread(i32::MIN + 5), spread(5));
    }

    #[test]
    fn truncation_follows_the_instruction() {
        assert_eq!([1.9, -1.9, 3e9, f32::NAN, -2_147_483_648.0].map(truncate), [1, -1, i32::MIN, i32::MIN, i32::MIN]);
        assert_eq!([1.9, -1.9, 2.5, 3.5, -0.5, f32::NAN].map(round), [2, -2, 2, 4, 0, i32::MIN]);
    }
}
