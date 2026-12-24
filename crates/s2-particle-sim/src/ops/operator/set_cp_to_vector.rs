// Writes a control point's position into a vector of every particle.
use s2_particle_sim::op::prelude::*;

pub static CLASS: ClassDef = ClassDef { name: "C_OP_SetCPtoVector", list: List::Operators, engine: &[0x2006E0], notes: &[], build };

struct Set {
    point: usize,
    field: Attribute,
}

fn build(b: &mut Build<'_>) -> Result<Built, BuildError> {
    let number = b.int("m_nCPInput")?;
    let point = usize::try_from(number).map_err(|_| BuildError(Reason::Field { field: format!("m_nCPInput = {number}") }))?;
    let field = b.attribute("m_nFieldOutput")?;
    if field.kind() != AttributeKind::Vector {
        return Err(BuildError(Reason::Field { field: format!("m_nFieldOutput = {field}") }));
    }
    Ok(Built::operator(Set { point, field }))
}

/// The engine steps from the last position to the present one, all the way, and rounds in doing so.
fn value(now: Vec3, before: Vec3, dt: f32) -> Vec3 {
    if dt == 0.0 {
        return now;
    }
    math::add(math::sub(now, before), before)
}

impl Operator for Set {
    type State = ();

    fn access(&self) -> Access {
        Access { writes: self.field.set(), ..Access::default() }
    }

    // The strength is not used.
    fn run(&self, _: &mut (), cx: &mut StepCx, _: f32) {
        let value = value(cx.points.get(self.point).position, cx.points.previous(self.point).position, cx.time.dt);
        for i in 0..cx.particles.lanes() {
            cx.particles.set_vector(self.field, i, value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // 2006E4 to 2007A3
    #[test]
    fn the_step_rounds_as_the_engine_does() {
        assert_eq!(value([1.0, 2.0, 3.0], [0.0; 3], 0.1), [1.0, 2.0, 3.0]);
        assert_eq!(value([1.0, 0.0, 0.0], [1e8, 0.0, 0.0], 0.1), [0.0, 0.0, 0.0]);
        assert_eq!(value([1.0, 0.0, 0.0], [1e8, 0.0, 0.0], 0.0), [1.0, 0.0, 0.0]);
    }
}
