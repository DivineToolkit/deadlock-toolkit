// Puts new particles on rings across a cone that opens along a transform's forward axis, and sends them outwards.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef =
    ClassDef { name: "C_INIT_CreateWithinCone", list: List::Initializers, engine: &[0x13_71C0, 0x13_6750, 0x5_2270, 0x36_9EC0], notes: &[], build };

/// Half of a degree in radians, as the engine multiplies it on.
const DEGREE: f32 = 0.017_453_292;

struct Cone {
    transform: TransformValue,
    inner: FloatValue,
    outer: FloatValue,
    speed: FloatValue,
    offset: FloatValue,
    collapse: bool,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    b.ignore(&["m_randomnessParameters"]);
    Ok(Built::initializer(Cone {
        transform: b.transform("m_TransformInput")?,
        inner: b.float_input("m_flInnerAngle")?,
        outer: b.float_input("m_flOuterAngle")?,
        speed: b.float_input("m_flSpeed")?,
        offset: b.float_input("m_flOffset")?,
        collapse: b.bool("m_bCollapseOffset")?,
    }))
}

/// How far down the axis the rings are measured: the offset, but at least 1.
fn reach(offset: f32) -> f32 {
    let sign = if offset >= 0.0 { 1.0 } else { -1.0 };
    offset.abs().max(1.0) * sign
}

/// Where the particle starts and which way it goes; `turn` is its place around the ring, from 0 to 1.
fn place(at: &Transform, angle: f32, turn: f32, offset: f32, collapse: bool) -> (Vec3, Vec3) {
    let length = reach(offset);
    let radius = length * (angle * DEGREE * 0.5).tan();
    let (sin, cos) = (turn * std::f32::consts::TAU).sin_cos();
    let local = [radius * 0.0, cos * radius, sin * radius];
    let point = math::add(at.position, math::scale(math::rotate(at.rotation, local), at.scale));
    let forward = math::rotate(at.rotation, [1.0, 0.0, 0.0]);
    let start = math::add(point, math::scale(forward, offset * if collapse { 0.0 } else { 1.0 }));
    let away = math::sub(math::add(math::scale(forward, length), point), at.position);
    (start, math::unit(away))
}

/// The tangent the engine takes for four angles at once (`369EC0`).
fn tangent(x: f32) -> f32 {
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, TAU};
    let a = x.abs();
    let a = a - (a / TAU).floor() * TAU;
    let part = (a / FRAC_PI_4).floor() as i32;
    let quarter = ((part + 1) >> 1) as f32 * FRAC_PI_2;
    let z = if part & 1 == 0 { a - quarter } else { quarter - a };
    let zz = z * z;
    let above = (zz * 0.001_137_48 + -0.112_218) * (zz * z) + z;
    let below = (zz * 0.016_319_3 + -0.445_551) * zz + 1.0;
    let ratio = above / below;
    let ratio = if (part - 1) & 2 == 0 { 1.0 / ratio } else { ratio };
    let negative = x.is_sign_negative() != (part & 2 != 0);
    f32::from_bits(ratio.abs().to_bits() | (u32::from(negative) << 31))
}

/// As [`place`], the way four are placed at once: `axes` are the transform's at the particle's birth, not scaled, and the
/// angle's tangent is the engine's own.
fn place_of_four(at: Vec3, axes: [Vec3; 3], angle: f32, turn: f32, offset: f32, collapse: bool) -> (Vec3, Vec3) {
    let length = reach(offset);
    let radius = length * tangent(angle * DEGREE * 0.5);
    let [sin, cos] = math::parabola(turn * std::f32::consts::TAU);
    let (sin, cos) = (sin * radius, cos * radius);
    let [forward, left, up] = axes;
    let point: Vec3 = std::array::from_fn(|k| (left[k] * cos + (forward[k] * 0.0 + up[k] * sin)) + at[k]);
    let start = math::add(math::scale(forward, offset * if collapse { 0.0 } else { 1.0 }), point);
    let away = math::sub(math::add(math::scale(forward, length), point), at);
    (start, away)
}

impl Initializer for Cone {
    type State = ();

    fn access(&self) -> Access {
        let writes = Attribute::POSITION.set() | Attribute::PREVIOUS_POSITION.set();
        Access { reads: Attribute::CREATION_TIME.set(), writes, ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let inner = self.inner.reader(cx);
        let outer = self.outer.reader(cx);
        let speed = self.speed.reader(cx);
        let offset = self.offset.reader(cx);
        for i in new {
            let (inner, outer) = (inner.at(cx, i), outer.at(cx, i));
            let angle = (outer - inner) * cx.random.query() + inner;
            let born = cx.particles.float(Attribute::CREATION_TIME, i);
            let at = self.transform.at(&cx.points, &cx.time, born);
            let turn = cx.random.query();
            let (position, away) = place(&at, angle, turn, offset.at(cx, i), self.collapse);
            cx.particles.set_vector(Attribute::POSITION, i, position);
            if cx.is_pending(Attribute::PREVIOUS_POSITION) {
                let back = speed.at(cx, i) * cx.time.previous_dt;
                cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, math::sub(position, math::scale(away, back)));
            }
        }
    }

    // Unlike one by one, the transform goes straight from the last frame's to this one's and both places are written.
    fn run_groups(&self, _: &mut (), cx: &mut StepCx, groups: Range<usize>) {
        let now = self.transform.at(&cx.points, &cx.time, cx.time.current);
        let before = self.transform.previous(&cx.points);
        let [new_axes, old_axes] = [now, before].map(|t| [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|a| math::rotate(t.rotation, a)));
        let inner = self.inner.reader(cx);
        let outer = self.outer.reader(cx);
        let speed = self.speed.reader(cx);
        let offset = self.offset.reader(cx);
        let time = cx.time;
        let per_second = if time.dt > 0.0 { 1.0 / time.dt } else { 0.0 };
        for group in groups {
            let lanes: [usize; 4] = std::array::from_fn(|k| group * 4 + k);
            let drawn = cx.random.four();
            let angles: [f32; 4] = std::array::from_fn(|k| {
                let (inner, outer) = (inner.at(cx, lanes[k]), outer.at(cx, lanes[k]));
                (outer - inner) * drawn[k] + inner
            });
            let turns = cx.random.four();
            for (k, i) in lanes.into_iter().enumerate() {
                let moved = (cx.particles.float(Attribute::CREATION_TIME, i) - time.previous) * per_second;
                let between = |new: Vec3, old: Vec3| -> Vec3 { std::array::from_fn(|a| (new[a] - old[a]) * moved + old[a]) };
                let at = between(now.position, before.position);
                let axes = std::array::from_fn(|a| between(new_axes[a], old_axes[a]));
                let (position, away) = place_of_four(at, axes, angles[k], turns[k], offset.at(cx, i), self.collapse);
                let [x, y, z] = away;
                let per_length = cx.reciprocal.refined_root(z * z + (y * y + x * x));
                let back = speed.at(cx, i) * time.previous_dt;
                let previous = math::sub(position, math::scale(math::scale(away, per_length), back));
                cx.particles.set_vector(Attribute::POSITION, i, position);
                cx.particles.set_vector(Attribute::PREVIOUS_POSITION, i, previous);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: Vec3, b: Vec3) {
        assert!(a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5), "{a:?} {b:?}");
    }

    // 13749C to 1376DD: a right angle of cone makes the ring as wide as it is far.
    #[test]
    fn the_ring_is_as_wide_as_the_tangent_of_half_the_angle() {
        let (start, away) = place(&Transform::IDENTITY, 90.0, 0.0, 4.0, false);
        close(start, [4.0, 4.0, 0.0]);
        close(away, math::unit([1.0, 1.0, 0.0]));
    }

    #[test]
    fn a_collapsed_offset_keeps_the_ring_at_the_point() {
        let (start, away) = place(&Transform::IDENTITY, 90.0, 0.25, 4.0, true);
        close(start, [0.0, 0.0, 4.0]);
        close(away, math::unit([1.0, 0.0, 1.0]));
    }

    #[test]
    fn a_short_or_negative_offset_still_has_a_reach() {
        assert_eq!([reach(0.5), reach(-0.5), reach(-3.0), reach(0.0)], [1.0, -1.0, -3.0, 1.0]);
    }

    // 369EC0: within a few millionths of the tangent, in every part of the turn.
    #[test]
    fn the_engines_tangent_is_close_to_the_tangent() {
        for x in [0.1f32, 0.7, 1.0, 2.0, 2.9, 4.0, 5.5, -0.3, -2.0] {
            assert!((tangent(x) - x.tan()).abs() < 1e-5 * x.tan().abs().max(1.0), "{x}");
        }
    }
}
