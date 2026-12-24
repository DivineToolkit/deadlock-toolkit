// Turns every particle by one angle of a control point.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_OP_RemapControlPointOrientationToRotation",
    list: List::Operators,
    engine: &[0x202DA0, 0x365510, 0x366980, 0x1C4030],
    notes: &[Note::Rounding("the arctangent is the platform's")],
    build,
};

struct ToRotation {
    point: usize,
    field: Attribute,
    /// Radians.
    offset: f32,
    /// Pitch, yaw or roll.
    component: usize,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    let component = b.int("m_nComponent")?;
    // The engine reads past the three angles for any other.
    let Some(component) = usize::try_from(component).ok().filter(|c| *c < 3) else {
        return Err(BuildError(Reason::Field { field: format!("m_nComponent = {component}") }));
    };
    Ok(Built::operator(ToRotation { point: b.int("m_nCP")?.clamp(0, 63) as usize, field, offset: b.float("m_flOffsetRot")?, component }))
}

impl ToRotation {
    fn value(&self, point: &ControlPoint) -> f32 {
        let rows = std::array::from_fn(|k| [point.forward[k], point.left[k], point.up[k]]);
        let angles = math::angles_of_rows(&rows);
        self.offset - angles.get(self.component).copied().unwrap_or(0.0) * f32::from_bits(0x3C8E_FA35)
    }
}

impl Operator for ToRotation {
    type State = ();

    fn access(&self) -> Access {
        Access { writes: self.field.set(), ..Access::default() }
    }

    // The strength is not asked.
    fn run(&self, _: &mut (), cx: &mut StepCx, _strength: f32) {
        let value = self.value(&cx.points.get(self.point));
        for i in 0..cx.particles.len() {
            cx.particles.set_float(self.field, i, value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::FRAC_PI_2;

    fn op(component: usize) -> ToRotation {
        ToRotation { point: 0, field: Attribute::ROTATION, offset: 1.0, component }
    }

    /// Forward is +Y and left is -X.
    fn turned() -> ControlPoint {
        ControlPoint { position: [5.0; 3], forward: [0.0, 1.0, 0.0], left: [-1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0] }
    }

    // 202E3A: the angle is taken from the offset.
    #[test]
    fn the_angle_is_taken_from_the_offset() {
        assert!((op(1).value(&turned()) - (1.0 - FRAC_PI_2)).abs() < 1e-6);
        assert_eq!(op(0).value(&turned()), 1.0);
        assert_eq!(op(2).value(&turned()), 1.0);
    }

    #[test]
    fn an_unturned_point_leaves_the_offset() {
        assert_eq!(op(1).value(&ControlPoint::at([1.0, 2.0, 3.0])), 1.0);
    }

    // Forward straight down is a pitch of a quarter turn.
    #[test]
    fn a_point_looking_down_has_pitch() {
        let down = ControlPoint { position: [0.0; 3], forward: [0.0, 0.0, -1.0], left: [0.0, 1.0, 0.0], up: [1.0, 0.0, 0.0] };
        assert!((op(0).value(&down) - (1.0 - FRAC_PI_2)).abs() < 1e-6);
    }
}
