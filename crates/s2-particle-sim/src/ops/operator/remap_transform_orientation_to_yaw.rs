// Turns every particle towards the heading of a transform.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_RemapTransformOrientationToYaw",
    list: List::Operators,
    engine: &[0x1E27A0, 0x1E2780],
    notes: &[Note::Rounding("the arctangent is the platform's")],
    build,
};

struct ToYaw {
    transform: TransformValue,
    field: Attribute,
    /// Degrees.
    offset: f32,
    strength: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    Ok(Built::operator(ToYaw { transform: b.transform("m_TransformInput")?, field, offset: b.float("m_flRotOffset")?, strength: b.float("m_flSpinStrength")? }))
}

/// The heading of where +X is turned to, half a turn further, in radians.
fn heading(forward: Vec3, offset: f32, reciprocal: Reciprocal) -> f32 {
    let [x, y, z] = forward;
    let square = ((x * x + f32::EPSILON) + y * y) + z * z;
    let r = reciprocal.root(square);
    let per_length = (3.0 - (r * square) * r) * (r * 0.5);
    ((y * per_length).atan2(x * per_length) + std::f32::consts::PI) + offset * f32::from_bits(0x3C8E_FA35)
}

impl Operator for ToYaw {
    type State = ();

    fn access(&self) -> Access {
        Access { writes: self.field.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, strength: f32) {
        let rotation = self.transform.at(&cx.points, &cx.time, cx.time.current).rotation;
        let to = heading(math::rotate(rotation, [1.0, 0.0, 0.0]), self.offset, cx.reciprocal);
        let part = strength * self.strength;
        for i in 0..cx.particles.len() {
            let from = cx.particles.float(self.field, i);
            cx.particles.set_float(self.field, i, (to - from) * part + from);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_PI_2, PI};

    fn of(forward: Vec3, offset: f32) -> f32 {
        heading(forward, offset, Reciprocal::Exact)
    }

    // 1E290F to 1E2928
    #[test]
    fn half_a_turn_past_the_heading() {
        assert_eq!(of([1.0, 0.0, 0.0], 0.0), PI);
        assert!((of([0.0, 1.0, 0.0], 0.0) - (PI + FRAC_PI_2)).abs() < 1e-6);
        assert!((of([1.0, 0.0, 0.0], 90.0) - (PI + FRAC_PI_2)).abs() < 1e-6);
    }

    #[test]
    fn the_rise_of_the_axis_does_not_count() {
        assert!((of([3.0, 3.0, 7.0], 0.0) - (PI + PI / 4.0)).abs() < 1e-6);
    }

    #[test]
    fn an_axis_straight_up_has_no_heading() {
        assert_eq!(of([0.0, 0.0, 1.0], 0.0), PI);
    }
}
