// Turns each new particle to the direction from a control point to it, seen from above.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef {
    name: "C_INIT_Orient2DRelToCP",
    list: List::Initializers,
    engine: &[0x1445B0, 0x144590],
    notes: &[Note::Rounding("the arctangent comes from another maths library than the game's")],
    build,
};

struct Orient {
    point: usize,
    field: Attribute,
    /// In radians.
    offset: f32,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let point = b.int("m_nCP")?.clamp(0, 63) as usize;
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Float {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    let offset = b.float("m_flRotOffset")? * f32::from_bits(0x3C8E_FA35);
    Ok(Built::initializer(Orient { point, field, offset }))
}

impl Orient {
    /// The angle for a particle `d` away from the point; none straight above or below it.
    fn angle(&self, [dx, dy]: [f32; 2], reciprocal: Reciprocal) -> Option<f32> {
        if dx == 0.0 && dy == 0.0 {
            return None;
        }
        let square = (dx * dx + f32::EPSILON) + dy * dy;
        let r = reciprocal.root(square);
        let per_length = (3.0 - (r * square) * r) * (r * 0.5);
        Some(((dy * per_length).atan2(dx * per_length) + std::f32::consts::PI) + self.offset)
    }
}

impl Initializer for Orient {
    type State = ();

    fn access(&self) -> Access {
        Access { reads: Attribute::POSITION.set(), writes: self.field.set(), ..Access::default() }
    }

    fn run(&self, _: &mut (), cx: &mut StepCx, new: Range<usize>) {
        let at = cx.points.get(self.point).position;
        for i in new {
            let p = cx.particles.vector(Attribute::POSITION, i);
            if let Some(angle) = self.angle([p[0] - at[0], p[1] - at[1]], cx.reciprocal) {
                cx.particles.set_float(self.field, i, angle);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::{FRAC_PI_2, PI};

    fn angle(d: [f32; 2], offset: f32) -> Option<f32> {
        Orient { point: 0, field: Attribute::ROTATION, offset }.angle(d, Reciprocal::Exact)
    }

    // 1446CA to 144721: half a turn past the direction from the point.
    #[test]
    fn the_angle_looks_back_at_the_point() {
        assert_eq!(angle([2.0, 0.0], 0.0), Some(PI));
        assert_eq!(angle([0.0, 3.0], 0.0), Some(FRAC_PI_2 + PI));
        assert_eq!(angle([0.0, -3.0], 0.0), Some(-FRAC_PI_2 + PI));
    }

    #[test]
    fn the_offset_adds_to_the_angle() {
        assert_eq!(angle([1.0, 0.0], 0.5), Some(PI + 0.5));
    }

    // 1446BC
    #[test]
    fn a_particle_over_the_point_keeps_its_value() {
        assert_eq!(angle([0.0, 0.0], 1.0), None);
    }
}
