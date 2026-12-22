//! Vector and quaternion arithmetic in the engine's order of operations.

pub type Vec3 = [f32; 3];

/// x, y, z, w.
pub type Quat = [f32; 4];

pub const IDENTITY: Quat = [0.0, 0.0, 0.0, 1.0];

pub fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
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

/// The rotation that turns +X, +Y and +Z into three perpendicular unit axes.
pub fn from_axes(x: Vec3, y: Vec3, z: Vec3) -> Quat {
    let trace = x[0] + y[1] + z[2];
    let q = if trace > 0.0 {
        [y[2] - z[1], z[0] - x[2], x[1] - y[0], trace + 1.0]
    } else if x[0] >= y[1] && x[0] >= z[2] {
        [x[0] - y[1] - z[2] + 1.0, y[0] + x[1], z[0] + x[2], y[2] - z[1]]
    } else if y[1] >= z[2] {
        [y[0] + x[1], y[1] - x[0] - z[2] + 1.0, z[1] + y[2], z[0] - x[2]]
    } else {
        [z[0] + x[2], z[1] + y[2], z[2] - x[0] - y[1] + 1.0, x[1] - y[0]]
    };
    normalize(q)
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

fn normalize(q: Quat) -> Quat {
    let length = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if length == 0.0 || !length.is_finite() {
        return IDENTITY;
    }
    q.map(|c| c / length)
}

/// The engine's polynomial blend between two rotations (`BBA20`).
pub fn blend(from: Quat, to: Quat, t: f32) -> Quat {
    let dot = (from[1] * to[1] + from[0] * to[0]) + (from[3] * to[3] + from[2] * to[2]);
    let d = dot.abs();
    let a = ((3.55645 - d * 1.43519) * d - 3.2452) * d + 1.0904;
    let b = (d * 0.215638 - 1.06021) * d + 0.848013;
    let k = a * ((t - 0.5) * (t - 0.5)) + b;
    let near = k * ((t - 0.5) * t * (t - 1.0)) + t;
    let far = 1.0 - near;
    let near = if dot <= 0.0 { -near } else { near };
    normalize(std::array::from_fn(|i| to[i] * near + from[i] * far))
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

/// How `1/x` is computed where the engine uses the processor's approximate reciprocal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Reciprocal {
    /// A true division: off by at most 1 part in 2,700 from what the game computes, on any processor.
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saturating() {
        assert_eq!([-1.0, 0.25, 7.0, f32::NAN].map(saturate), [0.0, 0.25, 1.0, 0.0]);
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
    fn approximate_stays_near_exact() {
        for k in 0..20_000_u32 {
            let x = f32::from_bits(0x3F80_0000 + k * 419);
            let (a, e) = (Reciprocal::Approximate.of(x), Reciprocal::Exact.of(x));
            assert!(((a - e) / e).abs() < 1.0 / 2700.0, "{x}");
        }
    }

    fn close(a: &[f32], b: &[f32]) {
        assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5), "{a:?} {b:?}");
    }

    #[test]
    fn rotations_match_their_axes() {
        let axes = [
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
            [[0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            [[-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, -1.0]],
            [[-1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0]],
            [[1.0, 0.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, -1.0]],
        ];
        for [x, y, z] in axes {
            let q = from_axes(x, y, z);
            close(&rotate(q, [1.0, 0.0, 0.0]), &x);
            close(&rotate(q, [0.0, 1.0, 0.0]), &y);
            close(&rotate(q, [0.0, 0.0, 1.0]), &z);
        }
        assert_eq!(from_axes([0.0; 3], [0.0; 3], [f32::NAN; 3]), IDENTITY);
    }

    #[test]
    fn blend_meets_both_ends_and_the_middle() {
        let quarter = from_axes([0.0, 1.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 0.0, 1.0]);
        close(&blend(IDENTITY, quarter, 0.0), &IDENTITY);
        close(&blend(IDENTITY, quarter, 1.0), &quarter);
        let half = std::f32::consts::FRAC_PI_8;
        close(&blend(IDENTITY, quarter, 0.5), &[0.0, 0.0, half.sin(), half.cos()]);
        close(&blend(IDENTITY, quarter.map(|c| -c), 1.0), &quarter);
    }

    #[test]
    fn truncation_follows_the_instruction() {
        assert_eq!([1.9, -1.9, 3e9, f32::NAN, -2_147_483_648.0].map(truncate), [1, -1, i32::MIN, i32::MIN, i32::MIN]);
        assert_eq!([1.9, -1.9, 2.5, 3.5, -0.5, f32::NAN].map(round), [2, -2, 2, 4, 0, i32::MIN]);
    }
}
