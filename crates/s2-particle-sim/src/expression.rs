//! What the classes that work out an expression share.

use crate::attribute::{Attribute, AttributeSet};
use crate::math::{self, truncate, Vec3};

/// The smaller as the engine's instruction picks it: the second of equals and of what is no number.
pub fn min(a: f32, b: f32) -> f32 {
    if a < b {
        a
    } else {
        b
    }
}

/// The larger, in the same way.
pub fn max(a: f32, b: f32) -> f32 {
    if a > b {
        a
    } else {
        b
    }
}

/// A `VectorExpressionType_t` of two vectors. Each class divides by its own rule. `None` for one that does nothing.
pub fn vector(expression: i64, a: Vec3, b: Vec3, t: f32, divide: impl Fn(f32, f32) -> f32) -> Option<Vec3> {
    let each = |f: &dyn Fn(f32, f32) -> f32| std::array::from_fn(|k| f(a[k], b[k]));
    Some(match expression {
        0 => math::add(a, b),
        1 => math::sub(a, b),
        2 => math::mul(a, b),
        3 => each(&divide),
        4 => a,
        5 => each(&min),
        6 => each(&max),
        7 => math::cross(a, b),
        8 => each(&|a, b| (b - a) * t + a),
        _ => return None,
    })
}

/// A `ScalarExpressionType_t` of two numbers. Each class takes the rest by its own rule. `None` for one that does
/// nothing. Divided by zero is 0.
pub fn scalar(expression: i64, a: f32, b: f32, rest: impl Fn(f32, f32) -> f32) -> Option<f32> {
    let truth = |yes: bool| if yes { 1.0 } else { 0.0 };
    Some(match expression {
        0 => a + b,
        1 => a - b,
        2 => a * b,
        3 if b == 0.0 => 0.0,
        3 => a / b,
        4 => a,
        5 => min(a, b),
        6 => max(a, b),
        7 => rest(a, b),
        8 => truth(a == b),
        9 => truth(a > b),
        10 => truth(a < b),
        _ => return None,
    })
}

/// Whether the expression answers yes or no, which the strength leaves alone.
pub fn is_comparison(expression: i64) -> bool {
    (8..=10).contains(&expression)
}

/// What is left of `a` after whole parts of `b`, counted in a whole number of 32 bits; `a` when `b` is 0.
pub fn rest(a: f32, b: f32) -> f32 {
    if b == 0.0 {
        a
    } else {
        a - truncate(a / b) as f32 * b
    }
}

/// A `VectorFloatExpressionType_t`: one number of two vectors. The squares are added up in the engine's order, which
/// differs from one to the next. `noise` is the class's form of the value noise. `None` for one that does nothing.
pub fn number(expression: i64, a: Vec3, b: Vec3, noise: fn(Vec3) -> f32) -> Option<f32> {
    let [x, y, z] = math::sub(a, b);
    Some(match expression {
        0 => (a[2] * b[2] + a[1] * b[1]) + a[0] * b[0],
        1 => ((z * z + y * y) + x * x).sqrt(),
        2 => (x * x + y * y) + z * z,
        3 => ((a[2] * a[2] + a[1] * a[1]) + a[0] * a[0]).sqrt(),
        4 => (a[0] * a[0] + a[1] * a[1]) + a[2] * a[2],
        5 => noise(a),
        _ => return None,
    })
}

/// A `ParticleSetMethod_t`: what `result` makes of a particle's value now and at its birth. An unknown one replaces.
pub fn set_method(method: i64, current: f32, initial: f32, result: f32, dt: f32) -> f32 {
    match method {
        1 => result * initial,
        2 => result + initial,
        3 => result * dt + current,
        4 => result * current,
        5 => result + current,
        _ => result,
    }
}

/// The limits the classes that write a number hold a field between (`207D50`): what is no number becomes the upper one.
pub fn limit(field: Attribute, v: f32) -> f32 {
    let (low, high) = match field {
        Attribute::ALPHA | Attribute::ALPHA2 => (0.0, 1.0),
        Attribute::RADIUS | Attribute::TRAIL_LENGTH => (0.0, f32::MAX),
        _ => (-f32::MAX, f32::MAX),
    };
    max(min(v, high), low)
}

/// The vectors that hold colours, or lie between 0 and 1 all the same.
const UNIT_FIELDS: AttributeSet = AttributeSet(0xC1_00C0);

/// Holds a vector of such a field between 0 and 1.
pub fn limit_vector(field: Attribute, v: Vec3) -> Vec3 {
    if UNIT_FIELDS.contains(field) {
        v.map(|c| max(min(c, 1.0), 0.0))
    } else {
        v
    }
}

/// Divides as the groups of four do, by the processor's approximate reciprocal and one step of refinement; a divisor of
/// nothing counts as the smallest step from 1.
pub fn quotient(a: f32, b: f32, r: math::Reciprocal) -> f32 {
    let b = if b.abs() < f32::MIN_POSITIVE { f32::from_bits(b.to_bits() | f32::EPSILON.to_bits()) } else { b };
    let x = r.of(b);
    a * ((x + x) - (x * x) * b)
}

/// Unit length as the groups of four take it, by the approximate root alone; no length stays none.
pub fn unit_in_group(v: Vec3, r: math::Reciprocal) -> Vec3 {
    let mut square = v[2] * v[2] + (v[1] * v[1] + v[0] * v[0]);
    if square.abs() < f32::MIN_POSITIVE {
        square = f32::from_bits(square.to_bits() | f32::EPSILON.to_bits());
    }
    math::scale(v, r.root(square))
}
